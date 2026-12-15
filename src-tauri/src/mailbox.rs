//! The mailbox as the app sees it: everything is read from the copy on this computer, and a
//! background worker keeps that copy in step with Gmail on its own connection. Changes made here
//! (read, starred, filed, binned) land locally at once and reach Gmail in order, even if they
//! were made offline.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_imap::types::Flag;
use futures::TryStreamExt;
use serde::Serialize;
use tokio::sync::{watch, Notify};

use crate::gmail::{self, Gmail, Session, BULK, FOLDERS, HEADER_QUERY, QUICK};
use crate::local::{HeaderRow, LocalStore};
use crate::model::{self, Folder, Letter, ListPage, PAGE_SIZE};
use crate::store::Account;

/// Folders in the order they're copied: what you look at most comes first.
const SYNC_ORDER: &[&str] = &["inbox", "sent", "drafts", "starred", "spam", "trash", "all"];
/// A full check of every folder this often, besides the instant one for new mail.
const FULL_SYNC_EVERY: Duration = Duration::from_secs(10 * 60);
const HEADER_CHUNK: usize = 400;
const BODY_BATCH_BYTES: u64 = 3 * 1024 * 1024;
const BODY_BATCH_MAX: usize = 40;

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// "listing" (fetching summaries), "copying" (whole letters), "done" or "offline".
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub letters: u64,
    pub kept: u64,
    pub bytes: u64,
}

/// "Keep whole copies of letters from the last N days" (0 = forever) as a unix-time cutoff.
pub fn cutoff(keep_days: u32) -> i64 {
    if keep_days == 0 {
        i64::MIN
    } else {
        chrono::Utc::now().timestamp() - keep_days as i64 * 86_400
    }
}

pub struct Mailbox {
    pub gmail: Arc<Gmail>,
    pub store: Arc<LocalStore>,
    pub keep_days: Arc<AtomicU32>,
    wake: Arc<Notify>,
    wanted: Arc<Mutex<HashSet<String>>>,
    progress: Arc<Mutex<Progress>>,
}

impl Mailbox {
    /// Asks the worker to check these folders with Gmail soon ("*" for all), and to send
    /// any waiting changes.
    pub fn request_sync(&self, folders: &[&str]) {
        self.wanted.lock().unwrap().extend(folders.iter().map(|f| f.to_string()));
        self.wake.notify_one();
    }

    pub fn progress(&self) -> Progress {
        let mut p = self.progress.lock().unwrap().clone();
        let stats = self.store.stats();
        (p.letters, p.kept, p.bytes) = (stats.letters, stats.kept, stats.bytes);
        p
    }

    pub async fn folders(&self) -> Result<Vec<Folder>> {
        let mut paths = self.store.folder_paths();
        if paths.is_empty() {
            // Very first start: the copy hasn't begun yet, so ask Gmail which folders exist.
            paths = self.gmail.paths().await?;
            let _ = self.store.remember_paths(&paths);
        }
        Ok(FOLDERS
            .iter()
            .filter(|(id, _)| paths.contains_key(*id))
            .map(|(id, name)| Folder {
                id: id.to_string(),
                name: name.to_string(),
                unread: if *id == "inbox" || *id == "spam" { self.store.unread(id) } else { 0 },
            })
            .collect())
    }

    pub async fn list(&self, folder: &str, page: u32, query: &str) -> Result<ListPage> {
        let query = query.trim();
        let copying = !self.store.has_folder(folder);
        if query.is_empty() {
            let (messages, total) = self.store.list(folder, page, PAGE_SIZE)?;
            return Ok(ListPage { messages, total, page, page_size: PAGE_SIZE, copying });
        }
        // Gmail's search understands far more than ours, so use it when it can be reached.
        match self.gmail.search(folder, query).await {
            Ok(uids) => {
                let slice: Vec<u32> = uids.iter().skip((page * PAGE_SIZE) as usize).take(PAGE_SIZE as usize).copied().collect();
                let mut messages = self.store.by_uids(folder, &slice)?;
                if messages.len() < slice.len() {
                    // Some results aren't in the copy yet (it's still being made): fetch those.
                    let have: HashSet<u32> = messages.iter().map(|m| m.uid).collect();
                    let missing: Vec<u32> = slice.iter().filter(|u| !have.contains(u)).copied().collect();
                    if let Ok(rows) = self.gmail.fetch_headers(folder, &missing).await {
                        self.store.insert_headers(folder, &rows)?;
                        messages = self.store.by_uids(folder, &slice)?;
                    }
                }
                Ok(ListPage { messages, total: uids.len() as u32, page, page_size: PAGE_SIZE, copying: false })
            }
            Err(e) if gmail::is_refusal(&e) => Err(e),
            Err(_) => {
                let (messages, total) = self.store.search(folder, query, page, PAGE_SIZE)?;
                Ok(ListPage { messages, total, page, page_size: PAGE_SIZE, copying: false })
            }
        }
    }

    /// The whole letter: from disk when it's kept here, otherwise from Gmail (and then kept,
    /// if it's recent enough to fall within the keep setting).
    async fn raw(&self, folder: &str, uid: u32) -> Result<(Arc<Vec<u8>>, Option<crate::local::Placement>)> {
        let placement = self.store.lookup(folder, uid);
        if let Some(p) = &placement {
            if p.has_body {
                if let Some(bytes) = self.store.read_body(p.msgid) {
                    return Ok((Arc::new(bytes), placement));
                }
            }
        }
        let (raw, msgid) = self.gmail.fetch_raw(folder, uid).await?;
        if let Some(p) = &placement {
            if p.msgid == msgid && p.date >= cutoff(self.keep_days.load(Ordering::Relaxed)) {
                let _ = self.store.write_body(msgid, &raw);
            }
        }
        Ok((raw, placement))
    }

    pub async fn open(&self, folder: &str, uid: u32) -> Result<Letter> {
        let (raw, placement) = self.raw(folder, uid).await?;
        let flagged = placement.as_ref().is_some_and(|p| p.flagged);
        if let Some(p) = &placement {
            if !p.seen {
                self.set_flag(folder, uid, "seen", true)?;
            }
        }
        model::letter_from_raw(folder, uid, &raw, flagged)
    }

    /// Keep this letter whole on this computer whatever its age (fetching it if need be), or
    /// hand it back to the keep setting, which clears it now if it's older than that.
    pub async fn keep(&self, folder: &str, uid: u32, on: bool) -> Result<()> {
        let p = self.store.lookup(folder, uid).ok_or_else(|| anyhow!("That letter isn't in the list on this computer yet."))?;
        let cut = cutoff(self.keep_days.load(Ordering::Relaxed));
        if on {
            let mut msgid = p.msgid;
            if !p.has_body || self.store.read_body(p.msgid).is_none() {
                let (raw, fetched) = self.gmail.fetch_raw(folder, uid).await?;
                self.store.write_body(fetched, &raw)?;
                msgid = fetched;
            }
            self.store.set_pinned(msgid, true)?;
        } else {
            self.store.set_pinned(p.msgid, false)?;
            if p.date < cut {
                self.store.prune_bodies(cut)?;
            }
        }
        Ok(())
    }

    pub async fn attachment(&self, folder: &str, uid: u32, index: usize) -> Result<(String, Vec<u8>)> {
        let (raw, _) = self.raw(folder, uid).await?;
        model::attachment_from_raw(&raw, index)
    }

    pub fn set_flag(&self, folder: &str, uid: u32, flag: &str, on: bool) -> Result<()> {
        let imap_flag = match flag {
            "seen" => "\\Seen",
            "starred" => "\\Flagged",
            _ => return Err(anyhow!("Unknown flag {flag}")),
        };
        let p = self.store.lookup(folder, uid).ok_or_else(|| anyhow!("That letter is still on its way to this computer."))?;
        self.store.set_flag(p.msgid, flag, on)?;
        let arg = format!("{}FLAGS.SILENT ({imap_flag})", if on { "+" } else { "-" });
        self.store.push_op("flag", folder, uid, p.msgid, &arg)?;
        self.request_sync(if flag == "starred" { &["starred"] } else { &[] });
        Ok(())
    }

    pub fn move_to(&self, folder: &str, uid: u32, target: &str) -> Result<()> {
        let p = self.store.lookup(folder, uid).ok_or_else(|| anyhow!("That letter is still on its way to this computer."))?;
        self.store.remove_placement(folder, uid)?;
        self.store.push_op("move", folder, uid, p.msgid, target)?;
        self.request_sync(&[folder, target]);
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------
// The copy worker
// ------------------------------------------------------------------------------------------

struct Worker {
    account: Account,
    store: Arc<LocalStore>,
    keep_days: Arc<AtomicU32>,
    wake: Arc<Notify>,
    wanted: Arc<Mutex<HashSet<String>>>,
    progress: Arc<Mutex<Progress>>,
    stop: watch::Receiver<bool>,
    on_changed: Box<dyn Fn() + Send + Sync>,
    on_progress: Box<dyn Fn(Progress) + Send + Sync>,
    /// Throttle for "the list changed" notices while copying.
    last_changed: Mutex<Option<Instant>>,
    changed_pending: std::sync::atomic::AtomicBool,
    last_progress: Mutex<Option<Instant>>,
    /// Letters that couldn't be downloaded this session (gone from Gmail, say).
    failed: Mutex<HashSet<u64>>,
}

/// Starts the mailbox: opens the local copy and starts the worker that keeps it in step.
pub fn start(
    account: Account,
    store: Arc<LocalStore>,
    keep_days: u32,
    stop: watch::Receiver<bool>,
    on_changed: impl Fn() + Send + Sync + 'static,
    on_progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Arc<Mailbox> {
    let mailbox = Arc::new(Mailbox {
        gmail: Arc::new(Gmail::new(account.clone())),
        store: store.clone(),
        keep_days: Arc::new(AtomicU32::new(keep_days)),
        wake: Arc::new(Notify::new()),
        wanted: Arc::new(Mutex::new(HashSet::new())),
        progress: Arc::new(Mutex::new(Progress { stage: "listing".into(), ..Default::default() })),
    });
    let worker = Arc::new(Worker {
        account,
        store,
        keep_days: mailbox.keep_days.clone(),
        wake: mailbox.wake.clone(),
        wanted: mailbox.wanted.clone(),
        progress: mailbox.progress.clone(),
        stop,
        on_changed: Box::new(on_changed),
        on_progress: Box::new(on_progress),
        last_changed: Mutex::new(None),
        changed_pending: false.into(),
        last_progress: Mutex::new(None),
        failed: Mutex::new(HashSet::new()),
    });
    tauri::async_runtime::spawn(async move {
        let mut backoff = 3u64;
        loop {
            if *worker.stop.borrow() {
                return;
            }
            let result = worker.run().await;
            if *worker.stop.borrow() {
                return;
            }
            match result {
                Ok(()) => return,
                Err(e) => crate::diag!(
                    "copy: {} (trying again in {backoff}s)",
                    if gmail::is_refusal(&e) { format!("Gmail refused: {e:#}") } else { "connection lost".to_string() }
                ),
            }
            worker.report("offline", 0, 0, true);
            let mut stop = worker.stop.clone();
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                _ = worker.wake.notified() => {}
                _ = stop.changed() => return,
            }
            backoff = (backoff * 2).min(120);
        }
    });
    mailbox
}

/// Runs one IMAP step with a time limit; a step that overruns counts as a dead connection.
async fn timed<T>(limit: Duration, what: &str, fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(limit, fut).await.map_err(|_| anyhow!("Gmail stopped answering ({what} timed out)"))?
}

impl Worker {
    fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// Tells the window the list changed, at most every 1.5 s while copying (`force` to flush).
    fn changed(&self, force: bool) {
        self.changed_pending.store(true, Ordering::Relaxed);
        let mut last = self.last_changed.lock().unwrap();
        if force || last.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
            if self.changed_pending.swap(false, Ordering::Relaxed) {
                *last = Some(Instant::now());
                (self.on_changed)();
            }
        }
    }

    fn report(&self, stage: &str, done: u64, total: u64, force: bool) {
        let p = {
            let mut p = self.progress.lock().unwrap();
            p.stage = stage.to_string();
            p.done = done;
            p.total = total;
            p.clone()
        };
        let mut last = self.last_progress.lock().unwrap();
        if force || last.is_none_or(|t| t.elapsed() > Duration::from_millis(400)) {
            *last = Some(Instant::now());
            let stats = self.store.stats();
            (self.on_progress)(Progress { letters: stats.letters, kept: stats.kept, bytes: stats.bytes, ..p });
        }
    }

    fn take_wanted(&self) -> HashSet<String> {
        std::mem::take(&mut *self.wanted.lock().unwrap())
    }

    async fn run(&self) -> Result<()> {
        let started = Instant::now();
        let mut s = gmail::connect(&self.account).await?;
        let paths = timed(QUICK, "listing folders", gmail::resolve_folders(&mut s)).await?;
        self.store.remember_paths(&paths)?;
        self.changed(true);
        let mut full = true;
        let mut last_full = Instant::now();
        loop {
            self.flush_ops(&mut s, &paths).await?;
            let requested = self.take_wanted();
            if requested.contains("*") {
                full = true;
            }
            let folders: Vec<&str> = if full {
                SYNC_ORDER.to_vec()
            } else {
                SYNC_ORDER.iter().copied().filter(|f| requested.contains(*f)).collect()
            };
            for folder in &folders {
                let Some(path) = paths.get(*folder) else { continue };
                self.sync_folder(&mut s, folder, path).await?;
                self.flush_ops(&mut s, &paths).await?;
                self.store.persist_soon();
                if self.stopped() {
                    return Ok(());
                }
            }
            if full {
                let gone = self.store.collect_garbage()?;
                if gone > 0 {
                    crate::diag!("copy: forgot {gone} letters deleted in Gmail");
                }
                full = false;
                last_full = Instant::now();
                crate::diag!("copy: all folders checked ({}s since connecting)", started.elapsed().as_secs());
            }
            let pruned = self.store.prune_bodies(cutoff(self.keep_days.load(Ordering::Relaxed)))?;
            if pruned > 0 {
                crate::diag!("copy: removed {pruned} whole letters older than the keep setting");
            }
            self.changed(true);
            self.download_bodies(&mut s, &paths).await?;
            if self.stopped() {
                return Ok(());
            }

            let cut = cutoff(self.keep_days.load(Ordering::Relaxed));
            let (kept, total) = self.store.body_progress(cut);
            if self.wanted.lock().unwrap().is_empty() {
                self.report("done", kept, total, true);
            }
            if let Err(e) = self.store.persist() {
                crate::diag!("could not save the sealed index: {e:#}");
            }
            let wait = FULL_SYNC_EVERY.saturating_sub(last_full.elapsed());
            let mut stop = self.stop.clone();
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(wait) => full = true,
                _ = stop.changed() => return Ok(()),
            }
            // Gmail closes connections idle for a long time; a NOOP tells us cheaply.
            timed(QUICK, "noop", async { s.noop().await?; Ok(()) }).await?;
            gmail::drain(&mut s);
        }
    }

    /// Sends changes made here to Gmail, oldest first.
    async fn flush_ops(&self, s: &mut Session, paths: &HashMap<String, String>) -> Result<()> {
        for op in self.store.ops() {
            let Some(path) = paths.get(&op.folder) else {
                self.store.finish_op(op.id);
                continue;
            };
            let result = match op.kind.as_str() {
                "flag" => {
                    timed(QUICK, "set flag", async {
                        s.select(path).await?;
                        let _: Vec<_> = s.uid_store(op.uid.to_string(), &op.arg).await?.try_collect().await?;
                        Ok(())
                    })
                    .await
                }
                "move" => match paths.get(&op.arg) {
                    Some(target) => {
                        timed(QUICK, "move", async {
                            s.select(path).await?;
                            s.uid_mv(op.uid.to_string(), target).await?;
                            Ok(())
                        })
                        .await
                    }
                    None => Err(anyhow!("no folder {}", op.arg)),
                },
                _ => Err(anyhow!("unknown change {}", op.kind)),
            };
            gmail::drain(s);
            match result {
                Ok(()) => {
                    self.store.finish_op(op.id);
                    if op.kind == "move" {
                        self.wanted.lock().unwrap().insert(op.arg.clone());
                    }
                }
                Err(e) if gmail::is_refusal(&e) || e.to_string().starts_with("no folder") || e.to_string().starts_with("unknown") => {
                    // Gmail won't ever accept it (the letter is gone, say): drop it and re-check.
                    crate::diag!("copy: Gmail refused a {} change; dropping it", op.kind);
                    self.store.finish_op(op.id);
                    self.wanted.lock().unwrap().insert(op.folder.clone());
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    async fn sync_folder(&self, s: &mut Session, folder: &str, path: &str) -> Result<()> {
        let started = Instant::now();
        let mailbox = timed(QUICK, "select", async { Ok(s.select(path).await?) }).await?;
        if self.store.set_folder(folder, path, mailbox.uid_validity.unwrap_or(0))? {
            crate::diag!("copy: Gmail rebuilt {folder}; copying it afresh");
        }
        // Every letter in the folder: uid, Gmail id and flags. Read one response at a time;
        // collecting them all first costs ~4 KB per letter in the IMAP library.
        let mut server: Vec<(u32, u64, bool, bool)> = Vec::with_capacity(mailbox.exists as usize);
        if mailbox.exists > 0 {
            timed(BULK, "reading flags", async {
                let mut stream = s.uid_fetch("1:*", "(UID FLAGS X-GM-MSGID)").await?;
                while let Some(f) = stream.try_next().await? {
                    if let (Some(uid), Some(msgid)) = (f.uid, f.gmail_msg_id()) {
                        server.push((uid, *msgid, gmail::has_flag(&f, &Flag::Seen), gmail::has_flag(&f, &Flag::Flagged)));
                    }
                }
                Ok(())
            })
            .await?;
        }
        gmail::drain(s);
        let (mut missing, changed) = self.store.apply_server_state(folder, &server)?;
        drop(server);
        if changed {
            self.changed(false);
        }
        if missing.is_empty() {
            return Ok(());
        }
        // Summaries for letters we've never seen, newest first so the top of the list fills in first.
        missing.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let total = missing.len() as u64;
        let mut done = 0u64;
        for chunk in missing.chunks(HEADER_CHUNK) {
            let set = chunk.iter().map(|(u, _)| u.to_string()).collect::<Vec<_>>().join(",");
            let mut rows: Vec<HeaderRow> = Vec::with_capacity(chunk.len());
            timed(BULK, "reading summaries", async {
                let mut stream = s.uid_fetch(&set, HEADER_QUERY).await?;
                while let Some(f) = stream.try_next().await? {
                    if let Some(row) = gmail::header_row(&f) {
                        rows.push(row);
                    }
                }
                Ok(())
            })
            .await?;
            gmail::drain(s);
            self.store.insert_headers(folder, &rows)?;
            done += chunk.len() as u64;
            self.report("listing", done, total, false);
            self.changed(false);
            if self.stopped() {
                return Ok(());
            }
            // Something more urgent (a change you made, new mail)? Come back to this later.
            if !self.store.ops().is_empty() {
                self.flush_ops_quiet(s).await?;
                timed(QUICK, "select", async { Ok(s.select(path).await?) }).await?;
            }
        }
        crate::diag!("copy: listed {total} new letters in {folder} in {}ms", started.elapsed().as_millis());
        Ok(())
    }

    /// `flush_ops` from inside a folder sync, where the paths map isn't to hand.
    async fn flush_ops_quiet(&self, s: &mut Session) -> Result<()> {
        let paths = self.store.folder_paths();
        self.flush_ops(s, &paths).await
    }

    /// Downloads whole letters within the keep setting, newest first, a few MB at a time.
    /// Steps aside whenever something more urgent is asked for.
    async fn download_bodies(&self, s: &mut Session, paths: &HashMap<String, String>) -> Result<()> {
        let started = Instant::now();
        let mut fetched = 0u64;
        loop {
            if self.stopped() || !self.wanted.lock().unwrap().is_empty() {
                break;
            }
            if !self.store.ops().is_empty() {
                self.flush_ops(s, paths).await?;
            }
            let cut = cutoff(self.keep_days.load(Ordering::Relaxed));
            let skip = self.failed.lock().unwrap().clone();
            let wanted = self.store.bodies_wanted(cut, 200, &skip)?;
            let Some(first) = wanted.first() else { break };
            // One folder per batch, up to a few MB.
            let folder = first.folder.clone();
            let mut batch = Vec::new();
            let mut bytes = 0u64;
            for w in wanted.into_iter().filter(|w| w.folder == folder) {
                if !batch.is_empty() && (bytes + w.size as u64 > BODY_BATCH_BYTES || batch.len() >= BODY_BATCH_MAX) {
                    break;
                }
                bytes += w.size as u64;
                batch.push(w);
            }
            let Some(path) = paths.get(&folder) else {
                self.failed.lock().unwrap().extend(batch.iter().map(|w| w.msgid));
                continue;
            };
            let set = batch.iter().map(|w| w.uid.to_string()).collect::<Vec<_>>().join(",");
            let mut got: HashSet<u64> = HashSet::new();
            let store = &self.store;
            timed(BULK, "copying letters", async {
                s.select(path).await?;
                let mut stream = s.uid_fetch(&set, "(UID X-GM-MSGID BODY.PEEK[])").await?;
                while let Some(f) = stream.try_next().await? {
                    if let (Some(msgid), Some(body)) = (f.gmail_msg_id(), f.body()) {
                        store.write_body(*msgid, body)?;
                        got.insert(*msgid);
                    }
                }
                Ok(())
            })
            .await?;
            gmail::drain(s);
            fetched += got.len() as u64;
            // Anything asked for but not returned has moved or gone; the next full check sorts it out.
            self.failed.lock().unwrap().extend(batch.iter().map(|w| w.msgid).filter(|m| !got.contains(m)));
            let (kept, total) = self.store.body_progress(cut);
            self.report("copying", kept, total, false);
            self.store.persist_soon();
        }
        if fetched > 0 {
            crate::diag!("copy: kept {fetched} whole letters in {}s", started.elapsed().as_secs());
        }
        Ok(())
    }
}
