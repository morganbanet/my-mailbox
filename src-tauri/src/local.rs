//! The copy of the mailbox kept on this computer, like Thunderbird's: every letter's summary
//! in SQLite, and whole letters as .eml files. With the lock on (see vault.rs) both are sealed:
//! the index lives in memory and is written out encrypted, and every letter file is encrypted. Gmail stores one copy of a letter however
//! many labels it has, and so do we: everything is keyed by Gmail's message id (X-GM-MSGID),
//! and a "placement" says which folder holds it under which IMAP uid.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;

use crate::model::{Addr, Summary};
use crate::vault::{self, Key};

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    uid_validity INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS paths (
    id TEXT PRIMARY KEY,
    path TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    msgid INTEGER PRIMARY KEY,
    date INTEGER NOT NULL,
    from_name TEXT NOT NULL,
    from_addr TEXT NOT NULL,
    to_json TEXT NOT NULL,
    subject TEXT NOT NULL,
    has_attach INTEGER NOT NULL,
    size INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    flagged INTEGER NOT NULL,
    body INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS messages_by_date ON messages(date);
CREATE TABLE IF NOT EXISTS placements (
    folder TEXT NOT NULL,
    uid INTEGER NOT NULL,
    msgid INTEGER NOT NULL,
    PRIMARY KEY (folder, uid)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS placements_by_msg ON placements(msgid);
CREATE TABLE IF NOT EXISTS ops (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    folder TEXT NOT NULL,
    uid INTEGER NOT NULL,
    msgid INTEGER NOT NULL,
    arg TEXT NOT NULL
);
";

/// One letter's summary as fetched from Gmail.
pub struct HeaderRow {
    pub uid: u32,
    pub msgid: u64,
    pub date: i64,
    pub from: Addr,
    pub to: Vec<Addr>,
    pub subject: String,
    pub has_attachments: bool,
    pub size: u32,
    pub seen: bool,
    pub flagged: bool,
}

impl HeaderRow {
    pub fn from_summary(s: Summary, msgid: u64, size: u32) -> Self {
        let date = chrono::DateTime::parse_from_rfc3339(&s.date).map(|d| d.timestamp()).unwrap_or(0);
        Self {
            uid: s.uid,
            msgid,
            date,
            from: s.from,
            to: s.to,
            subject: s.subject,
            has_attachments: s.has_attachments,
            size,
            seen: s.seen,
            flagged: s.flagged,
        }
    }
}

/// Where a letter in a folder stands locally.
pub struct Placement {
    pub msgid: u64,
    pub seen: bool,
    pub flagged: bool,
    pub has_body: bool,
    pub date: i64,
}

/// A change made here that Gmail hasn't heard about yet (made offline, or waiting its turn).
pub struct Op {
    pub id: i64,
    pub kind: String,
    pub folder: String,
    pub uid: u32,
    pub arg: String,
}

/// A whole letter to download: which folder and uid to fetch it from.
pub struct Wanted {
    pub msgid: u64,
    pub folder: String,
    pub uid: u32,
    pub size: u32,
}

#[derive(Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Letters listed (summaries).
    pub letters: u64,
    /// Letters kept whole on this computer.
    pub kept: u64,
    /// Bytes of whole letters on disk.
    pub bytes: u64,
}

pub struct LocalStore {
    dir: PathBuf,
    db: Mutex<Connection>,
    /// Set when the copy is sealed with a password.
    key: Option<Key>,
    /// `total_changes()` when the sealed index was last written out.
    saved: AtomicU64,
    last_save: Mutex<std::time::Instant>,
}

const SEALED_DB: &str = "mail.db.enc";

/// An in-memory database can't be in WAL mode; this marks an image as a plain rollback-journal one.
fn unwal(mut bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() > 19 && bytes.starts_with(b"SQLite format 3\0") {
        bytes[18] = 1;
        bytes[19] = 1;
    }
    bytes
}

fn load_image(db: &mut Connection, bytes: &[u8]) -> Result<()> {
    db.deserialize_read_exact(rusqlite::MAIN_DB, bytes, bytes.len(), false)?;
    Ok(())
}

fn remove_plain_db(dir: &Path) {
    for name in ["mail.db", "mail.db-wal", "mail.db-shm"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// True when this folder holds a copy of a mailbox (sealed or not).
pub fn has_copy(dir: &Path) -> bool {
    dir.join("mail.db").exists() || dir.join(SEALED_DB).exists()
}

fn id(msgid: u64) -> i64 {
    msgid as i64
}

impl LocalStore {
    pub fn open(dir: PathBuf, key: Option<Key>) -> Result<Self> {
        std::fs::create_dir_all(dir.join("letters")).context("creating the mail folder")?;
        let sealed_path = dir.join(SEALED_DB);
        let mut saved = 0;
        let db = match &key {
            None => {
                if sealed_path.exists() {
                    anyhow::bail!("This copy of your mail is locked with a password.");
                }
                Connection::open(dir.join("mail.db")).context("opening the mail database")?
            }
            Some(key) => {
                let mut db = Connection::open_in_memory()?;
                if sealed_path.exists() {
                    let image = key.open(&std::fs::read(&sealed_path)?).context("unsealing the letter index")?;
                    load_image(&mut db, &unwal(image))?;
                } else if dir.join("mail.db").exists() {
                    // Turning the lock on for an existing copy: take in the plain index; it is
                    // sealed (and the plain one removed) on the first save.
                    let mut plain = Connection::open(dir.join("mail.db"))?;
                    let image = plain.serialize(rusqlite::MAIN_DB)?.to_vec();
                    drop(plain);
                    load_image(&mut db, &unwal(image))?;
                    saved = u64::MAX;
                }
                db
            }
        };
        db.execute_batch(SCHEMA)?;
        // Letters you chose to keep whatever their age (added after the first release).
        let _ = db.execute("ALTER TABLE messages ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0", []);
        let store = Self { dir, db: Mutex::new(db), key, saved: AtomicU64::new(saved), last_save: Mutex::new(std::time::Instant::now()) };
        if saved == u64::MAX {
            store.persist()?;
        }
        Ok(store)
    }

    pub fn is_sealed(&self) -> bool {
        self.key.is_some()
    }

    /// Writes the sealed index out if anything changed since last time (no-op when unlocked).
    pub fn persist(&self) -> Result<()> {
        let Some(key) = &self.key else { return Ok(()) };
        let mut db = self.db.lock().unwrap();
        let changes = db.total_changes();
        if self.saved.load(Ordering::Relaxed) == changes {
            return Ok(());
        }
        let image = db.serialize(rusqlite::MAIN_DB)?.to_vec();
        drop(db);
        let sealed = key.seal(&image)?;
        let path = self.dir.join(SEALED_DB);
        let tmp = path.with_extension("enc.part");
        std::fs::write(&tmp, sealed)?;
        std::fs::rename(&tmp, &path)?;
        remove_plain_db(&self.dir);
        self.saved.store(changes, Ordering::Relaxed);
        Ok(())
    }

    /// Like `persist`, but at most every few seconds (for use while copying lots of letters).
    pub fn persist_soon(&self) {
        if self.key.is_none() {
            return;
        }
        {
            let mut last = self.last_save.lock().unwrap();
            if last.elapsed() < std::time::Duration::from_secs(8) {
                return;
            }
            *last = std::time::Instant::now();
        }
        if let Err(e) = self.persist() {
            crate::diag!("could not save the sealed index: {e:#}");
        }
    }

    /// Re-writes a whole copy for a new lock state: sealed with `new`, or plain when `None`.
    /// The copy must not be open elsewhere.
    pub fn rekey(dir: &Path, old: Option<&Key>, new: Option<&Key>) -> Result<()> {
        if !has_copy(dir) {
            return Ok(());
        }
        let image = {
            let store = Self::open(dir.to_path_buf(), old.cloned())?;
            let mut db = store.db.lock().unwrap();
            if store.key.is_none() {
                db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
            }
            let image = unwal(db.serialize(rusqlite::MAIN_DB)?.to_vec());
            drop(db);
            store.saved.store(store.db.lock().unwrap().total_changes(), Ordering::Relaxed);
            image
        };
        // Every letter file first, so a copy interrupted halfway still opens with `new`
        // (letters are read whichever way they're stored).
        let letters = dir.join("letters");
        if let Ok(subdirs) = std::fs::read_dir(&letters) {
            for sub in subdirs.flatten() {
                let Ok(files) = std::fs::read_dir(sub.path()) else { continue };
                for f in files.flatten() {
                    let path = f.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("eml") {
                        let _ = std::fs::remove_file(&path); // a leftover partial write
                        continue;
                    }
                    let bytes = std::fs::read(&path)?;
                    let plain = if vault::is_sealed(&bytes) {
                        old.context("a sealed letter but no key")?.open(&bytes)?
                    } else {
                        bytes
                    };
                    let out = match new {
                        Some(k) => k.seal(&plain)?,
                        None => plain,
                    };
                    let tmp = path.with_extension("part");
                    std::fs::write(&tmp, out)?;
                    std::fs::rename(&tmp, &path)?;
                }
            }
        }
        match new {
            Some(k) => {
                let path = dir.join(SEALED_DB);
                std::fs::write(path.with_extension("enc.part"), k.seal(&image)?)?;
                std::fs::rename(path.with_extension("enc.part"), &path)?;
                remove_plain_db(dir);
            }
            None => {
                remove_plain_db(dir);
                std::fs::write(dir.join("mail.db"), &image)?;
                let _ = std::fs::remove_file(dir.join(SEALED_DB));
            }
        }
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn body_file(&self, msgid: u64) -> PathBuf {
        let hex = format!("{msgid:016x}");
        self.dir.join("letters").join(&hex[14..]).join(format!("{hex}.eml"))
    }

    // --- folders -----------------------------------------------------------------------------

    /// Records a folder's IMAP path and UIDVALIDITY. If Gmail rebuilt the folder (a new
    /// UIDVALIDITY), its old uids mean nothing any more, so they are forgotten. Returns true then.
    pub fn set_folder(&self, folder: &str, path: &str, validity: u32) -> Result<bool> {
        let db = self.db.lock().unwrap();
        let old: Option<u32> = db
            .query_row("SELECT uid_validity FROM folders WHERE id = ?1", [folder], |r| r.get(0))
            .optional()?;
        db.execute(
            "INSERT INTO folders (id, path, uid_validity) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET path = excluded.path, uid_validity = excluded.uid_validity",
            params![folder, path, validity],
        )?;
        if old.is_some_and(|o| o != validity) {
            db.execute("DELETE FROM placements WHERE folder = ?1", [folder])?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Remembers which folders the account has (before they're all copied).
    pub fn remember_paths(&self, paths: &HashMap<String, String>) -> Result<()> {
        let db = self.db.lock().unwrap();
        for (folder, path) in paths {
            db.execute(
                "INSERT INTO paths (id, path) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET path = excluded.path",
                params![folder, path],
            )?;
        }
        Ok(())
    }

    pub fn folder_paths(&self) -> HashMap<String, String> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id, path FROM paths").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    /// True once a folder has been copied at least once.
    pub fn has_folder(&self, folder: &str) -> bool {
        let db = self.db.lock().unwrap();
        db.query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(())).is_ok()
    }

    // --- syncing -----------------------------------------------------------------------------

    /// Brings a folder in line with what Gmail says it holds: `server` is every (uid, msgid,
    /// seen, flagged) in the folder. Letters gone from Gmail are dropped, flags updated (except
    /// where a change of ours is still waiting to reach Gmail), and letters we already have from
    /// another folder are placed here without downloading anything. Returns the uids whose
    /// letters we have never seen (their summaries must be fetched) and whether anything changed.
    pub fn apply_server_state(&self, folder: &str, server: &[(u32, u64, bool, bool)]) -> Result<(Vec<(u32, u64)>, bool)> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let mut changed = false;
        let mut missing = Vec::new();
        {
            let existing: HashMap<u32, u64> = {
                let mut stmt = tx.prepare("SELECT uid, msgid FROM placements WHERE folder = ?1")?;
                let rows = stmt.query_map([folder], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, i64>(1)? as u64)))?;
                rows.filter_map(|r| r.ok()).collect()
            };
            let pending: HashSet<u64> = {
                let mut stmt = tx.prepare("SELECT msgid FROM ops")?;
                let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
                rows.filter_map(|r| r.ok()).map(|m| m as u64).collect()
            };
            let on_server: HashSet<u32> = server.iter().map(|s| s.0).collect();
            {
                let mut del = tx.prepare("DELETE FROM placements WHERE folder = ?1 AND uid = ?2")?;
                for uid in existing.keys().filter(|u| !on_server.contains(u)) {
                    del.execute(params![folder, uid])?;
                    changed = true;
                }
            }
            let mut known = tx.prepare("SELECT 1 FROM messages WHERE msgid = ?1")?;
            let mut flags = tx.prepare(
                "UPDATE messages SET seen = ?2, flagged = ?3 WHERE msgid = ?1 AND (seen != ?2 OR flagged != ?3)",
            )?;
            let mut place = tx.prepare("INSERT OR REPLACE INTO placements (folder, uid, msgid) VALUES (?1, ?2, ?3)")?;
            for &(uid, msgid, seen, flagged) in server {
                if known.exists([id(msgid)])? {
                    if !pending.contains(&msgid) && flags.execute(params![id(msgid), seen, flagged])? > 0 {
                        changed = true;
                    }
                    if existing.get(&uid) != Some(&msgid) {
                        place.execute(params![folder, uid, id(msgid)])?;
                        changed = true;
                    }
                } else {
                    missing.push((uid, msgid));
                }
            }
        }
        tx.commit()?;
        Ok((missing, changed))
    }

    pub fn insert_headers(&self, folder: &str, rows: &[HeaderRow]) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        {
            let mut msg = tx.prepare(
                "INSERT INTO messages (msgid, date, from_name, from_addr, to_json, subject, has_attach, size, seen, flagged)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(msgid) DO UPDATE SET seen = excluded.seen, flagged = excluded.flagged",
            )?;
            let mut place = tx.prepare("INSERT OR REPLACE INTO placements (folder, uid, msgid) VALUES (?1, ?2, ?3)")?;
            for r in rows {
                msg.execute(params![
                    id(r.msgid),
                    r.date,
                    r.from.name,
                    r.from.address,
                    serde_json::to_string(&r.to)?,
                    r.subject,
                    r.has_attachments,
                    r.size,
                    r.seen,
                    r.flagged
                ])?;
                place.execute(params![folder, r.uid, id(r.msgid)])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Forgets letters no folder holds any more (deleted in Gmail), with their files.
    /// Only call after every folder has been synced, or a letter mid-move would be lost.
    pub fn collect_garbage(&self) -> Result<usize> {
        let gone: Vec<(u64, bool)> = {
            let db = self.db.lock().unwrap();
            let mut stmt = db.prepare("SELECT msgid, body FROM messages WHERE msgid NOT IN (SELECT msgid FROM placements)")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, bool>(1)?)))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        for (msgid, body) in &gone {
            if *body {
                let _ = std::fs::remove_file(self.body_file(*msgid));
            }
        }
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM messages WHERE msgid NOT IN (SELECT msgid FROM placements)", [])?;
        Ok(gone.len())
    }

    // --- reading -----------------------------------------------------------------------------

    fn summary(r: &rusqlite::Row) -> rusqlite::Result<Summary> {
        let date: i64 = r.get("date")?;
        let to: String = r.get("to_json")?;
        Ok(Summary {
            uid: r.get("uid")?,
            from: Addr::new(&r.get::<_, String>("from_name")?, &r.get::<_, String>("from_addr")?),
            to: serde_json::from_str(&to).unwrap_or_default(),
            subject: r.get("subject")?,
            date: chrono::DateTime::from_timestamp(date, 0).unwrap_or_default().to_rfc3339(),
            seen: r.get("seen")?,
            flagged: r.get("flagged")?,
            has_attachments: r.get("has_attach")?,
            kept: r.get("body")?,
            pinned: r.get("pinned").unwrap_or(false),
        })
    }

    pub fn list(&self, folder: &str, page: u32, page_size: u32) -> Result<(Vec<Summary>, u32)> {
        let db = self.db.lock().unwrap();
        let total: u32 = db.query_row("SELECT COUNT(*) FROM placements WHERE folder = ?1", [folder], |r| r.get(0))?;
        let mut stmt = db.prepare_cached(
            "SELECT p.uid, m.* FROM placements p JOIN messages m ON m.msgid = p.msgid
             WHERE p.folder = ?1 ORDER BY p.uid DESC LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt.query_map(params![folder, page_size, page * page_size], Self::summary)?;
        Ok((rows.filter_map(|r| r.ok()).collect(), total))
    }

    /// Summaries for these uids, in the order given; uids we don't have are skipped.
    pub fn by_uids(&self, folder: &str, uids: &[u32]) -> Result<Vec<Summary>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare_cached(
            "SELECT p.uid, m.* FROM placements p JOIN messages m ON m.msgid = p.msgid WHERE p.folder = ?1 AND p.uid = ?2",
        )?;
        let mut out = Vec::new();
        for uid in uids {
            if let Some(s) = stmt.query_row(params![folder, uid], Self::summary).optional()? {
                out.push(s);
            }
        }
        Ok(out)
    }

    /// Search when Gmail can't be reached. Understands plain words plus from:, to:, subject:,
    /// has:attachment, is:unread, is:read and is:starred.
    pub fn search(&self, folder: &str, query: &str, page: u32, page_size: u32) -> Result<(Vec<Summary>, u32)> {
        let mut clauses = vec!["p.folder = ?".to_string()];
        let mut args: Vec<String> = vec![folder.to_string()];
        for word in query.split_whitespace() {
            let lower = word.to_lowercase();
            let like = |s: &str| format!("%{}%", s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            match lower.split_once(':') {
                Some(("from", v)) if !v.is_empty() => {
                    clauses.push("(m.from_name LIKE ? ESCAPE '\\' OR m.from_addr LIKE ? ESCAPE '\\')".into());
                    args.extend([like(v), like(v)]);
                }
                Some(("to", v)) if !v.is_empty() => {
                    clauses.push("m.to_json LIKE ? ESCAPE '\\'".into());
                    args.push(like(v));
                }
                Some(("subject", v)) if !v.is_empty() => {
                    clauses.push("m.subject LIKE ? ESCAPE '\\'".into());
                    args.push(like(v));
                }
                Some(("has", "attachment")) => clauses.push("m.has_attach = 1".into()),
                Some(("is", "unread")) => clauses.push("m.seen = 0".into()),
                Some(("is", "read")) => clauses.push("m.seen = 1".into()),
                Some(("is", "starred")) => clauses.push("m.flagged = 1".into()),
                _ => {
                    clauses.push(
                        "(m.subject LIKE ? ESCAPE '\\' OR m.from_name LIKE ? ESCAPE '\\' OR m.from_addr LIKE ? ESCAPE '\\' OR m.to_json LIKE ? ESCAPE '\\')".into(),
                    );
                    args.extend(std::iter::repeat_n(like(word), 4));
                }
            }
        }
        let filter = clauses.join(" AND ");
        let db = self.db.lock().unwrap();
        let total: u32 = db.query_row(
            &format!("SELECT COUNT(*) FROM placements p JOIN messages m ON m.msgid = p.msgid WHERE {filter}"),
            params_from_iter(args.iter()),
            |r| r.get(0),
        )?;
        let mut stmt = db.prepare(&format!(
            "SELECT p.uid, m.* FROM placements p JOIN messages m ON m.msgid = p.msgid WHERE {filter}
             ORDER BY p.uid DESC LIMIT {page_size} OFFSET {}",
            page * page_size
        ))?;
        let rows = stmt.query_map(params_from_iter(args.iter()), Self::summary)?;
        Ok((rows.filter_map(|r| r.ok()).collect(), total))
    }

    pub fn unread(&self, folder: &str) -> u32 {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM placements p JOIN messages m ON m.msgid = p.msgid WHERE p.folder = ?1 AND m.seen = 0",
            [folder],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    pub fn lookup(&self, folder: &str, uid: u32) -> Option<Placement> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT m.msgid, m.seen, m.flagged, m.body, m.date FROM placements p JOIN messages m ON m.msgid = p.msgid
             WHERE p.folder = ?1 AND p.uid = ?2",
            params![folder, uid],
            |r| {
                Ok(Placement {
                    msgid: r.get::<_, i64>(0)? as u64,
                    seen: r.get(1)?,
                    flagged: r.get(2)?,
                    has_body: r.get(3)?,
                    date: r.get(4)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    // --- whole letters -------------------------------------------------------------------------

    pub fn read_body(&self, msgid: u64) -> Option<Vec<u8>> {
        let bytes = std::fs::read(self.body_file(msgid)).ok()?;
        if vault::is_sealed(&bytes) {
            self.key.as_ref()?.open(&bytes).ok()
        } else {
            Some(bytes)
        }
    }

    pub fn write_body(&self, msgid: u64, bytes: &[u8]) -> Result<()> {
        let path = self.body_file(msgid);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Write then rename, so a half-written file is never taken for a whole letter.
        let tmp = path.with_extension("part");
        match &self.key {
            Some(key) => std::fs::write(&tmp, key.seal(bytes)?)?,
            None => std::fs::write(&tmp, bytes)?,
        }
        std::fs::rename(&tmp, &path)?;
        let db = self.db.lock().unwrap();
        db.execute("UPDATE messages SET body = 1, size = ?2 WHERE msgid = ?1", params![id(msgid), bytes.len() as i64])?;
        Ok(())
    }

    /// Letters newer than `cutoff` (unix seconds) that aren't on disk yet, newest first.
    pub fn bodies_wanted(&self, cutoff: i64, limit: u32, skip: &HashSet<u64>) -> Result<Vec<Wanted>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare_cached(
            "SELECT m.msgid, m.size, p.folder, p.uid FROM messages m JOIN placements p ON p.msgid = m.msgid
             WHERE m.body = 0 AND m.date >= ?1 GROUP BY m.msgid ORDER BY m.date DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![cutoff, limit + skip.len() as u32], |r| {
            Ok(Wanted { msgid: r.get::<_, i64>(0)? as u64, size: r.get(1)?, folder: r.get(2)?, uid: r.get(3)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).filter(|w| !skip.contains(&w.msgid)).take(limit as usize).collect())
    }

    /// Removes whole copies of letters older than `cutoff`; their summaries stay listed.
    pub fn prune_bodies(&self, cutoff: i64) -> Result<usize> {
        let old: Vec<u64> = {
            let db = self.db.lock().unwrap();
            let mut stmt = db.prepare("SELECT msgid FROM messages WHERE body = 1 AND pinned = 0 AND date < ?1")?;
            let rows = stmt.query_map([cutoff], |r| r.get::<_, i64>(0))?;
            rows.filter_map(|r| r.ok()).map(|m| m as u64).collect()
        };
        for msgid in &old {
            let _ = std::fs::remove_file(self.body_file(*msgid));
        }
        let db = self.db.lock().unwrap();
        db.execute("UPDATE messages SET body = 0 WHERE body = 1 AND pinned = 0 AND date < ?1", [cutoff])?;
        Ok(old.len())
    }

    /// (letters, bytes) that `prune_bodies(cutoff)` would clear.
    pub fn count_prunable(&self, cutoff: i64) -> Result<(u64, u64)> {
        let db = self.db.lock().unwrap();
        Ok(db.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM messages WHERE body = 1 AND pinned = 0 AND date < ?1",
            [cutoff],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )?)
    }

    /// Keep this letter whole whatever its age (or hand it back to the keep setting).
    pub fn set_pinned(&self, msgid: u64, on: bool) -> Result<()> {
        {
            let db = self.db.lock().unwrap();
            db.execute("UPDATE messages SET pinned = ?2 WHERE msgid = ?1", params![id(msgid), on])?;
        }
        self.persist_soon();
        Ok(())
    }

    /// (kept, wanted) whole letters within the keep window, for progress.
    pub fn body_progress(&self, cutoff: i64) -> (u64, u64) {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT COALESCE(SUM(body), 0), COUNT(*) FROM messages WHERE date >= ?1",
            [cutoff],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .unwrap_or((0, 0))
    }

    pub fn stats(&self) -> Stats {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*), COALESCE(SUM(body), 0), COALESCE(SUM(CASE WHEN body = 1 THEN size ELSE 0 END), 0) FROM messages",
            [],
            |r| {
                Ok(Stats {
                    letters: r.get::<_, i64>(0)? as u64,
                    kept: r.get::<_, i64>(1)? as u64,
                    bytes: r.get::<_, i64>(2)? as u64,
                })
            },
        )
        .unwrap_or_default()
    }

    // --- changes made here -------------------------------------------------------------------

    pub fn set_flag(&self, msgid: u64, flag: &str, on: bool) -> Result<()> {
        let column = if flag == "seen" { "seen" } else { "flagged" };
        let db = self.db.lock().unwrap();
        db.execute(&format!("UPDATE messages SET {column} = ?2 WHERE msgid = ?1"), params![id(msgid), on])?;
        Ok(())
    }

    pub fn remove_placement(&self, folder: &str, uid: u32) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute("DELETE FROM placements WHERE folder = ?1 AND uid = ?2", params![folder, uid])?;
        Ok(())
    }

    pub fn push_op(&self, kind: &str, folder: &str, uid: u32, msgid: u64, arg: &str) -> Result<()> {
        let db = self.db.lock().unwrap();
        db.execute(
            "INSERT INTO ops (kind, folder, uid, msgid, arg) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![kind, folder, uid, id(msgid), arg],
        )?;
        Ok(())
    }

    pub fn ops(&self) -> Vec<Op> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id, kind, folder, uid, arg FROM ops ORDER BY id").unwrap();
        stmt.query_map([], |r| Ok(Op { id: r.get(0)?, kind: r.get(1)?, folder: r.get(2)?, uid: r.get(3)?, arg: r.get(4)? }))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    pub fn finish_op(&self, op_id: i64) {
        let db = self.db.lock().unwrap();
        let _ = db.execute("DELETE FROM ops WHERE id = ?1", [op_id]);
    }
}

impl Drop for LocalStore {
    fn drop(&mut self) {
        if let Err(e) = self.persist() {
            crate::diag!("could not save the sealed index: {e:#}");
        }
    }
}
