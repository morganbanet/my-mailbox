//! Gmail over IMAP (read, flags, push via IDLE) and SMTP (send), using an app password.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use async_imap::extensions::idle::IdleResponse;
use async_imap::types::{Fetch, Flag, NameAttribute};
use futures::TryStreamExt;
use tokio::net::TcpStream;
use tokio::sync::{watch, Mutex};
use tokio_rustls::rustls::{pki_types::ServerName, ClientConfig, RootCertStore};
use tokio_rustls::{client::TlsStream, TlsConnector};

use crate::model::{self, Folder, Letter, ListPage, Summary, PAGE_SIZE};
use crate::store::{Account, Mark};

type Session = async_imap::Session<TlsStream<TcpStream>>;

const IMAP_HOST: &str = "imap.gmail.com";
const SMTP_HOST: &str = "smtp.gmail.com";
const LIST_QUERY: &str = "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])";

/// Our folder ids, their display names, and the IMAP special-use flag Gmail marks them with.
const FOLDERS: &[(&str, &str)] = &[
    ("inbox", "Inbox"),
    ("starred", "Starred"),
    ("sent", "Sent"),
    ("drafts", "Drafts"),
    ("all", "All Mail"),
    ("spam", "Spam"),
    ("trash", "Trash"),
];

fn tls() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            // ring builds without extra tools on Windows (aws-lc-rs needs CMake + NASM).
            #[allow(deprecated)]
            let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
            Arc::new(
                ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .expect("TLS setup")
                    .with_root_certificates(roots)
                    .with_no_client_auth(),
            )
        })
        .clone()
}

fn friendly(err: anyhow::Error) -> anyhow::Error {
    let text = format!("{err:#}");
    if text.contains("AUTHENTICATIONFAILED") || text.contains("Invalid credentials") || text.contains("535") {
        anyhow!("Gmail did not accept that address and app password. Check both and try again.")
    } else if text.contains("dns error") || text.contains("No such host") || text.contains("timed out") || text.contains("os error 11001") {
        anyhow!("Could not reach Gmail. Check your internet connection.")
    } else {
        err
    }
}

async fn connect(acct: &Account) -> Result<Session> {
    let run = async {
        let tcp = TcpStream::connect((IMAP_HOST, 993)).await.context("connecting to Gmail")?;
        let name = ServerName::try_from(IMAP_HOST).expect("valid host");
        let stream = TlsConnector::from(tls()).connect(name, tcp).await.context("securing the connection")?;
        let mut client = async_imap::Client::new(stream);
        client.read_response().await.context("reading greeting")?;
        client.login(&acct.email, &acct.password).await.map_err(|(e, _)| anyhow!(e))
    };
    tokio::time::timeout(Duration::from_secs(25), run)
        .await
        .map_err(|_| anyhow!("Could not reach Gmail (timed out). Check your internet connection."))?
        .map_err(friendly)
}

fn drain(s: &mut Session) {
    while s.unsolicited_responses.try_recv().is_ok() {}
}

fn has_flag(f: &Fetch, want: &Flag) -> bool {
    f.flags().any(|x| &x == want)
}

fn summarize(f: &Fetch) -> Option<Summary> {
    let uid = f.uid?;
    Some(model::summary_from_header(
        uid,
        f.header().unwrap_or(b""),
        has_flag(f, &Flag::Seen),
        has_flag(f, &Flag::Flagged),
        f.internal_date().map(|d| d.to_rfc3339()),
    ))
}

fn imap_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub struct Gmail {
    pub account: Account,
    session: Mutex<Option<Session>>,
    paths: Mutex<HashMap<String, String>>,
    raw_cache: std::sync::Mutex<VecDeque<(String, u32, Arc<Vec<u8>>)>>,
}

/// Runs `$body` with a live session, reconnecting once if the connection had dropped.
macro_rules! with_session {
    ($self:ident, $s:ident => $body:expr) => {{
        let mut attempt = 0;
        loop {
            let mut guard = $self.session().await?;
            let $s = guard.as_mut().expect("session");
            let result: Result<_> = async { $body }.await;
            match result {
                Ok(v) => break Ok(v),
                Err(e) => {
                    let text = format!("{e:#}");
                    let protocol_error = text.contains("no response") || text.contains("bad response");
                    if !protocol_error {
                        *guard = None; // connection is probably dead; reconnect next time
                    }
                    attempt += 1;
                    if attempt >= 2 || protocol_error {
                        break Err(e);
                    }
                }
            }
        }
    }};
}

impl Gmail {
    pub fn new(account: Account) -> Self {
        Self {
            account,
            session: Mutex::new(None),
            paths: Mutex::new(HashMap::new()),
            raw_cache: std::sync::Mutex::new(VecDeque::new()),
        }
    }

    pub async fn verify(account: &Account) -> Result<()> {
        let mut s = connect(account).await?;
        let _ = s.logout().await;
        Ok(())
    }

    async fn session(&self) -> Result<tokio::sync::MutexGuard<'_, Option<Session>>> {
        let mut guard = self.session.lock().await;
        if guard.is_none() {
            let mut s = connect(&self.account).await?;
            if self.paths.lock().await.is_empty() {
                let found = resolve_folders(&mut s).await?;
                *self.paths.lock().await = found;
            }
            *guard = Some(s);
        }
        Ok(guard)
    }

    async fn path(&self, folder_id: &str) -> Result<String> {
        drop(self.session().await?); // make sure folders are known
        self.paths
            .lock()
            .await
            .get(folder_id)
            .cloned()
            .ok_or_else(|| anyhow!("This Gmail account has no \"{folder_id}\" folder."))
    }

    pub async fn folders(&self) -> Result<Vec<Folder>> {
        let paths = { drop(self.session().await?); self.paths.lock().await.clone() };
        let mut out = Vec::new();
        for (id, name) in FOLDERS {
            let Some(path) = paths.get(*id) else { continue };
            let mut unread = 0;
            if *id == "inbox" || *id == "spam" {
                let p = path.clone();
                unread = with_session!(self, s => {
                    let st = s.status(&p, "(UNSEEN)").await?;
                    drain(s);
                    Ok(st.unseen.unwrap_or(0))
                })
                .unwrap_or(0);
            }
            out.push(Folder { id: id.to_string(), name: name.to_string(), unread });
        }
        Ok(out)
    }

    pub async fn list(&self, folder_id: &str, page: u32, query: &str) -> Result<ListPage> {
        let path = self.path(folder_id).await?;
        let query = query.trim().to_string();
        let (mut messages, total) = with_session!(self, s => {
            let mailbox = s.select(&path).await?;
            let mut out = Vec::new();
            let total;
            if !query.is_empty() {
                let mut uids: Vec<u32> = s
                    .uid_search(format!("CHARSET UTF-8 X-GM-RAW {}", imap_quote(&query)))
                    .await?
                    .into_iter()
                    .collect();
                uids.sort_unstable_by(|a, b| b.cmp(a));
                total = uids.len() as u32;
                let slice: Vec<String> = uids
                    .iter()
                    .skip((page * PAGE_SIZE) as usize)
                    .take(PAGE_SIZE as usize)
                    .map(|u| u.to_string())
                    .collect();
                if !slice.is_empty() {
                    let fetched: Vec<Fetch> = s.uid_fetch(slice.join(","), LIST_QUERY).await?.try_collect().await?;
                    out.extend(fetched.iter().filter_map(summarize));
                }
            } else {
                total = mailbox.exists;
                let end = total as i64 - (page * PAGE_SIZE) as i64;
                if end >= 1 {
                    let start = (end - PAGE_SIZE as i64 + 1).max(1);
                    let fetched: Vec<Fetch> = s.fetch(format!("{start}:{end}"), LIST_QUERY).await?.try_collect().await?;
                    out.extend(fetched.iter().filter_map(summarize));
                }
            }
            drain(s);
            Ok((out, total))
        })?;
        messages.sort_by(|a, b| b.uid.cmp(&a.uid));
        Ok(ListPage { messages, total, page, page_size: PAGE_SIZE })
    }

    async fn raw(&self, folder_id: &str, uid: u32) -> Result<(Arc<Vec<u8>>, bool, bool)> {
        let path = self.path(folder_id).await?;
        let (raw, seen, flagged) = with_session!(self, s => {
            s.select(&path).await?;
            let fetched: Vec<Fetch> = s.uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])").await?.try_collect().await?;
            drain(s);
            let f = fetched
                .into_iter()
                .find(|f| f.uid == Some(uid))
                .ok_or_else(|| anyhow!("That letter could not be found. It may have been moved."))?;
            let body = f.body().ok_or_else(|| anyhow!("That letter came back empty."))?.to_vec();
            Ok((body, has_flag(&f, &Flag::Seen), has_flag(&f, &Flag::Flagged)))
        })?;
        let raw = Arc::new(raw);
        let mut cache = self.raw_cache.lock().unwrap();
        cache.retain(|(f, u, _)| !(f == folder_id && *u == uid));
        cache.push_back((folder_id.to_string(), uid, raw.clone()));
        while cache.len() > 20 {
            cache.pop_front();
        }
        Ok((raw, seen, flagged))
    }

    fn cached(&self, folder_id: &str, uid: u32) -> Option<Arc<Vec<u8>>> {
        self.raw_cache
            .lock()
            .unwrap()
            .iter()
            .find(|(f, u, _)| f == folder_id && *u == uid)
            .map(|(_, _, r)| r.clone())
    }

    pub async fn open(&self, folder_id: &str, uid: u32) -> Result<Letter> {
        let (raw, seen, flagged) = self.raw(folder_id, uid).await?;
        if !seen {
            let _ = self.set_flag(folder_id, uid, "seen", true).await;
        }
        model::letter_from_raw(folder_id, uid, &raw, flagged)
    }

    pub async fn attachment(&self, folder_id: &str, uid: u32, index: usize) -> Result<(String, Vec<u8>)> {
        let raw = match self.cached(folder_id, uid) {
            Some(r) => r,
            None => self.raw(folder_id, uid).await?.0,
        };
        model::attachment_from_raw(&raw, index)
    }

    pub async fn set_flag(&self, folder_id: &str, uid: u32, flag: &str, on: bool) -> Result<()> {
        let imap_flag = match flag {
            "seen" => "\\Seen",
            "starred" => "\\Flagged",
            _ => bail!("Unknown flag {flag}"),
        };
        let path = self.path(folder_id).await?;
        let cmd = format!("{}FLAGS.SILENT ({imap_flag})", if on { "+" } else { "-" });
        with_session!(self, s => {
            s.select(&path).await?;
            let _: Vec<Fetch> = s.uid_store(uid.to_string(), &cmd).await?.try_collect().await?;
            drain(s);
            Ok(())
        })
    }

    pub async fn move_to(&self, folder_id: &str, uid: u32, target_id: &str) -> Result<()> {
        let path = self.path(folder_id).await?;
        let target = self.path(target_id).await?;
        with_session!(self, s => {
            s.select(&path).await?;
            s.uid_mv(uid.to_string(), &target).await?;
            drain(s);
            Ok(())
        })?;
        self.raw_cache.lock().unwrap().retain(|(f, u, _)| !(f == folder_id && *u == uid));
        Ok(())
    }

    pub async fn send(&self, draft: Draft, attachments: Vec<PathBuf>) -> Result<()> {
        use lettre::message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart};
        use lettre::transport::smtp::authentication::Credentials;
        use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

        let me: Mailbox = if self.account.name.is_empty() {
            self.account.email.parse()?
        } else {
            Mailbox::new(Some(self.account.name.clone()), self.account.email.parse()?)
        };
        let mut b = Message::builder().from(me).subject(draft.subject.clone());
        let mut any_to = false;
        for (kind, list) in [("to", &draft.to), ("cc", &draft.cc), ("bcc", &draft.bcc)] {
            for a in list.split([',', ';']).map(str::trim).filter(|a| !a.is_empty()) {
                let mb: Mailbox = a.parse().map_err(|_| anyhow!("\"{a}\" is not a valid address."))?;
                b = match kind {
                    "to" => { any_to = true; b.to(mb) }
                    "cc" => b.cc(mb),
                    _ => b.bcc(mb),
                };
            }
        }
        if !any_to {
            bail!("Who is this letter for? Add at least one address.");
        }
        if let Some(irt) = draft.in_reply_to.filter(|s| !s.is_empty()) {
            b = b.in_reply_to(irt);
        }
        if !draft.references.is_empty() {
            b = b.references(draft.references.join(" "));
        }
        let email = if attachments.is_empty() {
            b.body(draft.text)?
        } else {
            let mut mp = MultiPart::mixed().singlepart(SinglePart::plain(draft.text));
            for p in attachments {
                let bytes = tokio::fs::read(&p).await.with_context(|| format!("reading {}", p.display()))?;
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "attachment".into());
                mp = mp.singlepart(Attachment::new(name).body(bytes, ContentType::parse("application/octet-stream")?));
            }
            b.multipart(mp)?
        };
        let mailer = AsyncSmtpTransport::<Tokio1Executor>::relay(SMTP_HOST)?
            .credentials(Credentials::new(self.account.email.clone(), self.account.password.clone()))
            .timeout(Some(Duration::from_secs(60)))
            .build();
        mailer.send(email).await.map_err(|e| friendly(anyhow!(e)))?;
        Ok(())
    }

    pub async fn logout(&self) {
        if let Some(mut s) = self.session.lock().await.take() {
            let _ = s.logout().await;
        }
    }
}

#[derive(serde::Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    pub subject: String,
    pub text: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
}

async fn resolve_folders(s: &mut Session) -> Result<HashMap<String, String>> {
    let names: Vec<_> = s.list(Some(""), Some("*")).await?.try_collect().await?;
    let mut map = HashMap::new();
    for n in &names {
        let id = if n.name().eq_ignore_ascii_case("INBOX") {
            Some("inbox")
        } else {
            n.attributes().iter().find_map(|a| match a {
                NameAttribute::Flagged => Some("starred"),
                NameAttribute::Sent => Some("sent"),
                NameAttribute::Drafts => Some("drafts"),
                NameAttribute::All => Some("all"),
                NameAttribute::Junk => Some("spam"),
                NameAttribute::Trash => Some("trash"),
                _ => None,
            })
        };
        if let Some(id) = id {
            map.insert(id.to_string(), n.name().to_string());
        }
    }
    drain(s);
    Ok(map)
}

// ------------------------------------------------------------------------------------------
// New-mail watcher: its own connection, parked in IDLE on INBOX.
// ------------------------------------------------------------------------------------------

pub struct NewMail {
    pub messages: Vec<Summary>,
    pub while_away: bool,
}

pub fn spawn_watcher(
    account: Account,
    mut mark: Option<Mark>,
    mut stop: watch::Receiver<bool>,
    on_mark: impl Fn(Mark) + Send + Sync + 'static,
    on_mail: impl Fn(NewMail) + Send + Sync + 'static,
    on_status: impl Fn(bool) + Send + Sync + 'static,
    on_change: impl Fn() + Send + Sync + 'static,
) {
    tauri::async_runtime::spawn(async move {
        let mut backoff = 3u64;
        loop {
            if *stop.borrow() {
                return;
            }
            let result = watch_once(&account, &mut mark, &mut stop, &on_mark, &on_mail, &on_status, &on_change).await;
            if *stop.borrow() {
                return;
            }
            on_status(false);
            match result {
                Ok(()) => backoff = 3,
                Err(e) => eprintln!("[watcher] {e:#}"),
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                _ = stop.changed() => return,
            }
            backoff = (backoff * 2).min(60);
        }
    });
}

async fn watch_once(
    account: &Account,
    mark: &mut Option<Mark>,
    stop: &mut watch::Receiver<bool>,
    on_mark: &(impl Fn(Mark) + Send + Sync),
    on_mail: &(impl Fn(NewMail) + Send + Sync),
    on_status: &(impl Fn(bool) + Send + Sync),
    on_change: &(impl Fn() + Send + Sync),
) -> Result<()> {
    let mut s = connect(account).await?;
    let mailbox = s.select("INBOX").await?;
    on_status(true);
    let validity = mailbox.uid_validity.unwrap_or(0);
    match mark {
        Some(m) if m.uid_validity == validity => {
            check_new(&mut s, mark, true, on_mark, on_mail).await?;
        }
        _ => {
            // First time (or the mailbox was rebuilt): remember where we are; no bird for old mail.
            let m = Mark { uid_validity: validity, last_uid: mailbox.uid_next.unwrap_or(1).saturating_sub(1) };
            on_mark(m.clone());
            *mark = Some(m);
        }
    }
    drain(&mut s);

    loop {
        let mut idle = s.idle();
        idle.init().await?;
        let (wait, interrupt) = idle.wait_with_timeout(Duration::from_secs(5 * 60));
        let response = tokio::select! {
            r = wait => r?,
            _ = stop.changed() => return Ok(()),
        };
        drop(interrupt);
        s = idle.done().await?;
        match response {
            IdleResponse::NewData(_) => {
                drain(&mut s);
                on_change();
                check_new(&mut s, mark, false, on_mark, on_mail).await?;
            }
            IdleResponse::Timeout | IdleResponse::ManualInterrupt => {
                s.noop().await?; // keep the connection honest; errors trigger a reconnect
                drain(&mut s);
                check_new(&mut s, mark, false, on_mark, on_mail).await?;
            }
        }
    }
}

async fn check_new(
    s: &mut Session,
    mark: &mut Option<Mark>,
    while_away: bool,
    on_mark: &(impl Fn(Mark) + Send + Sync),
    on_mail: &(impl Fn(NewMail) + Send + Sync),
) -> Result<()> {
    let Some(m) = mark.clone() else { return Ok(()) };
    let from = m.last_uid + 1;
    // "N:*" always returns the newest message even if its uid is below N, so filter.
    let fetched: Vec<Fetch> = s.uid_fetch(format!("{from}:*"), LIST_QUERY).await?.try_collect().await?;
    drain(s);
    let mut max = m.last_uid;
    let mut fresh = Vec::new();
    for f in &fetched {
        let Some(uid) = f.uid else { continue };
        if uid < from {
            continue;
        }
        max = max.max(uid);
        if !has_flag(f, &Flag::Seen) {
            if let Some(sum) = summarize(f) {
                fresh.push(sum);
            }
        }
    }
    if max > m.last_uid {
        let nm = Mark { last_uid: max, ..m };
        on_mark(nm.clone());
        *mark = Some(nm);
    }
    if !fresh.is_empty() {
        fresh.sort_by(|a, b| b.uid.cmp(&a.uid));
        on_mail(NewMail { messages: fresh, while_away });
    }
    Ok(())
}
