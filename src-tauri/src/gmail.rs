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

use crate::local::HeaderRow;
use crate::model::{self, Summary};
use crate::store::{Account, Mark};

pub(crate) type Session = async_imap::Session<TlsStream<TcpStream>>;

const IMAP_HOST: &str = "imap.gmail.com";
const SMTP_HOST: &str = "smtp.gmail.com";
const LIST_QUERY: &str = "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER])";
/// What the list needs about a letter: just a few header lines, not the whole header block.
pub(crate) const HEADER_QUERY: &str =
    "(UID X-GM-MSGID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS (FROM TO SUBJECT DATE CONTENT-TYPE)])";

/// Our folder ids and their display names.
pub(crate) const FOLDERS: &[(&str, &str)] = &[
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

pub(crate) async fn connect(acct: &Account) -> Result<Session> {
    let run = async {
        let tcp = TcpStream::connect((IMAP_HOST, 993)).await.context("connecting to Gmail")?;
        let name = ServerName::try_from(IMAP_HOST).expect("valid host");
        let stream = TlsConnector::from(tls()).connect(name, tcp).await.context("securing the connection")?;
        let mut client = async_imap::Client::new(stream);
        client.read_response().await.context("reading greeting")?;
        client.login(&acct.email, &acct.password).await.map_err(|(e, _)| anyhow!(e))
    };
    let started = std::time::Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(25), run)
        .await
        .map_err(|_| anyhow!("Could not reach Gmail (timed out). Check your internet connection."))?
        .map_err(friendly);
    match &result {
        Ok(_) => crate::diag!("imap connected in {}ms", started.elapsed().as_millis()),
        Err(_) => crate::diag!("imap connect failed after {}ms", started.elapsed().as_millis()),
    }
    result
}

pub(crate) fn drain(s: &mut Session) {
    while s.unsolicited_responses.try_recv().is_ok() {}
}

pub(crate) fn has_flag(f: &Fetch, want: &Flag) -> bool {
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

pub(crate) fn header_row(f: &Fetch) -> Option<HeaderRow> {
    let msgid = *f.gmail_msg_id()?;
    let summary = summarize(f)?;
    Some(HeaderRow::from_summary(summary, msgid, f.size.unwrap_or(0)))
}

/// True when Gmail answered "no" or "bad" (the command was refused), as opposed to the
/// connection failing. Refused commands won't succeed by retrying.
pub(crate) fn is_refusal(e: &anyhow::Error) -> bool {
    matches!(e.downcast_ref::<async_imap::error::Error>(), Some(async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)))
}

fn imap_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The connection for things that can't wait: opening a letter that isn't on this computer yet,
/// searching, and sending. Copying the mailbox happens on its own connection (see `sync`).
pub struct Gmail {
    pub account: Account,
    name: std::sync::RwLock<String>,
    session: Mutex<Option<Session>>,
    paths: Mutex<HashMap<String, String>>,
    raw_cache: std::sync::Mutex<VecDeque<(String, u32, Arc<Vec<u8>>, u64)>>,
}

/// Runs IMAP commands on the shared connection. Every run has a time limit: a connection
/// that stops answering is thrown away and the command retried once on a fresh one, instead
/// of waiting for Windows to notice the connection is dead (which can take minutes).
/// Timings go to the diagnostics log.
macro_rules! with_session {
    ($self:ident, $op:expr, $limit:expr, $s:ident => $body:expr) => {{
        let mut attempt = 0;
        loop {
            let asked = std::time::Instant::now();
            let mut guard = $self.session().await?;
            let waited = asked.elapsed();
            let $s = guard.as_mut().expect("session");
            let started = std::time::Instant::now();
            let result: Result<_> = match tokio::time::timeout($limit, async { $body }).await {
                Ok(r) => r,
                Err(_) => Err(anyhow!("Gmail stopped answering ({} timed out).", $op)),
            };
            let took = started.elapsed();
            match result {
                Ok(v) => {
                    if waited.as_millis() > 500 || took.as_millis() > 1500 {
                        crate::diag!("imap {}: waited {}ms for the connection, Gmail took {}ms", $op, waited.as_millis(), took.as_millis());
                    }
                    break Ok(v);
                }
                Err(e) => {
                    let protocol_error = is_refusal(&e);
                    crate::diag!("imap {} failed after {}ms (waited {}ms): {}", $op, took.as_millis(), waited.as_millis(),
                        if protocol_error { "server refused" } else { "connection problem, reconnecting" });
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

/// Time limits for one IMAP round: short for small commands, long for whole letters.
pub(crate) const QUICK: Duration = Duration::from_secs(20);
pub(crate) const BULK: Duration = Duration::from_secs(120);

impl Gmail {
    pub fn new(account: Account) -> Self {
        Self {
            name: std::sync::RwLock::new(account.name.clone()),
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

    /// The name letters are signed with; it can change in Settings while running.
    pub fn set_name(&self, name: &str) {
        *self.name.write().unwrap() = name.to_string();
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

    /// Gmail's folder paths, asking Gmail if they aren't known yet.
    pub async fn paths(&self) -> Result<HashMap<String, String>> {
        drop(self.session().await?);
        Ok(self.paths.lock().await.clone())
    }

    async fn path(&self, folder_id: &str) -> Result<String> {
        self.paths()
            .await?
            .get(folder_id)
            .cloned()
            .ok_or_else(|| anyhow!("This Gmail account has no \"{folder_id}\" folder."))
    }

    /// Downloads one whole letter straight away (one that isn't on this computer yet).
    /// Returns its bytes and Gmail message id.
    pub async fn fetch_raw(&self, folder_id: &str, uid: u32) -> Result<(Arc<Vec<u8>>, u64)> {
        if let Some(hit) = self.cached(folder_id, uid) {
            return Ok(hit);
        }
        let path = self.path(folder_id).await?;
        let (raw, msgid) = with_session!(self, "open letter", BULK, s => {
            s.select(&path).await?;
            let fetched: Vec<Fetch> = s.uid_fetch(uid.to_string(), "(UID X-GM-MSGID BODY.PEEK[])").await?.try_collect().await?;
            drain(s);
            let f = fetched
                .into_iter()
                .find(|f| f.uid == Some(uid))
                .ok_or_else(|| anyhow!("That letter could not be found. It may have been moved."))?;
            let body = f.body().ok_or_else(|| anyhow!("That letter came back empty."))?.to_vec();
            Ok((body, f.gmail_msg_id().copied().unwrap_or(0)))
        })?;
        let raw = Arc::new(raw);
        let mut cache = self.raw_cache.lock().unwrap();
        cache.retain(|(f, u, _, _)| !(f == folder_id && *u == uid));
        cache.push_back((folder_id.to_string(), uid, raw.clone(), msgid));
        while cache.len() > 20 {
            cache.pop_front();
        }
        Ok((raw, msgid))
    }

    fn cached(&self, folder_id: &str, uid: u32) -> Option<(Arc<Vec<u8>>, u64)> {
        self.raw_cache
            .lock()
            .unwrap()
            .iter()
            .find(|(f, u, _, _)| f == folder_id && *u == uid)
            .map(|(_, _, r, m)| (r.clone(), *m))
    }

    /// Gmail's own search (the same syntax as the Gmail search box). Newest first.
    pub async fn search(&self, folder_id: &str, query: &str) -> Result<Vec<u32>> {
        let path = self.path(folder_id).await?;
        let raw = format!("CHARSET UTF-8 X-GM-RAW {}", imap_quote(query));
        with_session!(self, "search", QUICK, s => {
            s.select(&path).await?;
            let mut uids: Vec<u32> = s.uid_search(&raw).await?.into_iter().collect();
            drain(s);
            uids.sort_unstable_by(|a, b| b.cmp(a));
            Ok(uids)
        })
    }

    /// Summaries for a few letters (search results not copied yet).
    pub async fn fetch_headers(&self, folder_id: &str, uids: &[u32]) -> Result<Vec<HeaderRow>> {
        if uids.is_empty() {
            return Ok(vec![]);
        }
        let path = self.path(folder_id).await?;
        let set = uids.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
        with_session!(self, "fetch summaries", QUICK, s => {
            s.select(&path).await?;
            let fetched: Vec<Fetch> = s.uid_fetch(&set, HEADER_QUERY).await?.try_collect().await?;
            drain(s);
            Ok(fetched.iter().filter_map(header_row).collect())
        })
    }

    pub async fn send(&self, draft: Draft, attachments: Vec<PathBuf>) -> Result<()> {
        use lettre::message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart};
        use lettre::transport::smtp::authentication::Credentials;
        use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

        let name = self.name.read().unwrap().clone();
        let me: Mailbox = if name.is_empty() {
            self.account.email.parse()?
        } else {
            Mailbox::new(Some(name), self.account.email.parse()?)
        };
        // No line breaks or disguising characters in the subject (no smuggled extra headers).
        let mut b = Message::builder().from(me).subject(crate::model::clean(&draft.subject).replace(['\r', '\n'], " "));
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

pub(crate) async fn resolve_folders(s: &mut Session) -> Result<HashMap<String, String>> {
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
                Err(e) => crate::diag!("watcher: {}", if format!("{e:#}").contains("timed out") { "timed out" } else { "connection lost, retrying" }),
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
                crate::diag!("watcher: inbox changed");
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
