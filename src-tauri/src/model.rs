//! Types shared with the web UI, and turning raw RFC 822 bytes into them.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use mail_parser::{AddressList, MessageParser};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Addr {
    pub name: String,
    pub address: String,
}

impl Addr {
    pub fn new(name: &str, address: &str) -> Self {
        Self { name: name.into(), address: address.into() }
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub uid: u32,
    pub from: Addr,
    pub to: Vec<Addr>,
    pub subject: String,
    pub date: String,
    pub seen: bool,
    pub flagged: bool,
    pub has_attachments: bool,
    /// The whole letter is kept on this computer (not just its summary).
    #[serde(default)]
    pub kept: bool,
    /// You chose to keep it here, so the keep setting never clears it.
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ListPage {
    pub messages: Vec<Summary>,
    pub total: u32,
    pub page: u32,
    pub page_size: u32,
    /// The first copy of this folder is still on its way from Gmail.
    pub copying: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub index: usize,
    pub filename: String,
    pub size: usize,
    pub content_type: String,
    /// A kind of file that can run code (a program, script, macro document, disk image…).
    pub risky: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Letter {
    pub uid: u32,
    pub folder_id: String,
    pub from: Addr,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub reply_to: Vec<Addr>,
    pub subject: String,
    pub date: String,
    pub html: Option<String>,
    pub text: String,
    pub message_id: Option<String>,
    pub references: Vec<String>,
    pub flagged: bool,
    pub attachments: Vec<AttachmentInfo>,
    /// Reasons to be careful with this letter (spoofing signs, risky files…), in plain words.
    pub warnings: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub unread: u32,
}

pub const PAGE_SIZE: u32 = 40;

fn addrs(list: Option<AddressList>) -> Vec<Addr> {
    list.map(|l| {
        l.mailboxes()
            .map(|m| Addr::new(m.name().unwrap_or(""), m.address().unwrap_or("")))
            .collect()
    })
    .unwrap_or_default()
}

/// Builds a list entry from a message's header block.
pub fn summary_from_header(uid: u32, header: &[u8], seen: bool, flagged: bool, fallback_date: Option<String>) -> Summary {
    let parsed = MessageParser::default().parse_headers(header);
    let (from, to, subject, date, has_attachments) = match parsed.as_ref() {
        Some(m) => (
            clean_addr(addrs(m.from()).into_iter().next().unwrap_or_default()),
            addrs(m.to()).into_iter().map(clean_addr).collect(),
            m.subject().unwrap_or("").to_string(),
            m.date().map(|d| d.to_rfc3339()),
            m.content_type()
                .map(|c| c.ctype().eq_ignore_ascii_case("multipart") && c.subtype().is_some_and(|s| s.eq_ignore_ascii_case("mixed")))
                .unwrap_or(false),
        ),
        None => (Addr::default(), vec![], String::new(), None, false),
    };
    Summary {
        uid,
        from,
        to,
        subject: { let s = clean(&subject); if s.is_empty() { "(no subject)".into() } else { s } },
        date: date.or(fallback_date).unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        seen,
        flagged,
        has_attachments,
        kept: false,
        pinned: false,
    }
}

/// Characters that can disguise text, like right-to-left overrides that make
/// "invoice\u{202E}fdp.exe" display as "invoiceexe.pdf".
fn is_disguise(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}') || (c.is_control() && c != '\t')
}

/// Strips disguising and control characters (and line breaks) from a header-ish string.
pub fn clean(s: &str) -> String {
    s.chars().filter(|c| !is_disguise(*c)).collect::<String>().trim().to_string()
}

fn clean_addr(a: Addr) -> Addr {
    Addr { name: clean(&a.name), address: clean(&a.address) }
}

/// File types that can run code when opened.
pub fn is_risky_name(name: &str) -> bool {
    const RISKY: &[&str] = &[
        "exe", "com", "scr", "pif", "bat", "cmd", "msi", "msp", "msix", "appx", "appxbundle", "dll", "cpl", "sys", "drv",
        "js", "jse", "vbs", "vbe", "wsf", "wsh", "ps1", "psm1", "psd1", "hta", "jar", "lnk", "url", "reg", "inf", "scf",
        "iso", "img", "vhd", "vhdx", "chm", "application", "gadget", "sh", "py", "pyw", "html", "htm", "svg", "xhtml",
        "docm", "dotm", "xlsm", "xltm", "xlam", "pptm", "potm", "ppam", "sldm", "one", "library-ms", "search-ms",
        "settingcontent-ms", "xll", "ade", "adp", "mde", "accde", "mht", "mhtml", "cab", "ace", "arj",
    ];
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    RISKY.contains(&ext) || lower.ends_with(".") || lower.contains(".exe.") || lower.contains("\u{0}")
}

/// The first (topmost) value of a header, unfolded. Gmail adds its own headers at the top, so
/// for Authentication-Results the first one is Google's verdict, not something the sender wrote.
fn first_header(raw: &[u8], name: &str) -> Option<String> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n").or_else(|| raw.windows(2).position(|w| w == b"\n\n"))?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.lines().peekable();
    let prefix = format!("{}:", name.to_ascii_lowercase());
    while let Some(line) = lines.next() {
        if line.to_ascii_lowercase().starts_with(&prefix) {
            let mut value = line[prefix.len()..].trim().to_string();
            while lines.peek().is_some_and(|l| l.starts_with(' ') || l.starts_with('\t')) {
                value.push(' ');
                value.push_str(lines.next().unwrap().trim());
            }
            return Some(value);
        }
    }
    None
}

fn domain(addr: &str) -> String {
    addr.rsplit('@').next().unwrap_or("").trim().trim_end_matches('>').to_ascii_lowercase()
}

/// The registrable-ish part of a domain ("mail.example.co.uk" → "example.co.uk"), good enough
/// to compare a From with a Reply-To.
fn base_domain(d: &str) -> String {
    let parts: Vec<&str> = d.split('.').filter(|p| !p.is_empty()).collect();
    let n = parts.len();
    let keep = if n >= 3 && parts[n - 2].len() <= 3 && parts[n - 1].len() == 2 { 3 } else { 2 };
    parts[n.saturating_sub(keep)..].join(".")
}

/// Signs that a letter may not be what it claims, in plain words for the reader.
fn safety_warnings(raw: &[u8], from: &Addr, reply_to: &[Addr], attachments: &[AttachmentInfo]) -> Vec<String> {
    let mut w = Vec::new();
    let from_domain = domain(&from.address);

    // Gmail checks SPF, DKIM and DMARC for every letter it receives and writes the verdict at the top.
    if let Some(auth) = first_header(raw, "Authentication-Results").filter(|a| a.to_ascii_lowercase().contains("google.com")) {
        let a = auth.to_ascii_lowercase();
        let failed = |k: &str| a.contains(&format!("{k}=fail")) || a.contains(&format!("{k}=softfail")) || a.contains(&format!("{k}=permerror"));
        if failed("dmarc") || (failed("spf") && !a.contains("dkim=pass")) {
            w.push(format!(
                "Gmail could not confirm this letter really comes from {}. It may be forged: be careful with its links and attachments, and don’t reply with anything private.",
                if from_domain.is_empty() { "its sender" } else { &from_domain }
            ));
        }
    }

    // A display name dressed up as a different address: "support@yourbank.com" <x@elsewhere.net>.
    let name = from.name.to_ascii_lowercase();
    if let Some(pos) = name.find('@') {
        let start = name[..pos].rfind(|c: char| c.is_whitespace() || c == '<' || c == '"' || c == '(').map(|i| i + 1).unwrap_or(0);
        let end = name[pos..].find(|c: char| c.is_whitespace() || c == '>' || c == '"' || c == ')').map(|i| pos + i).unwrap_or(name.len());
        let shown = &name[start..end];
        if !shown.is_empty() && shown != from.address.to_ascii_lowercase() {
            w.push(format!("The sender’s name shows the address {shown}, but the letter actually came from {}.", from.address));
        }
    }

    // Look-alike domains written in other alphabets (xn--… is how they travel).
    if from_domain.split('.').any(|p| p.starts_with("xn--")) || !from.address.is_ascii() {
        w.push(format!("The sender’s address ({}) uses unusual letters that can imitate a familiar name.", from.address));
    }

    if let Some(rt) = reply_to.first() {
        let rd = domain(&rt.address);
        if !rd.is_empty() && !from_domain.is_empty() && base_domain(&rd) != base_domain(&from_domain) {
            w.push(format!("Replies to this letter go to {}, not to the address it came from.", rt.address));
        }
    }

    let risky: Vec<&str> = attachments.iter().filter(|a| a.risky).map(|a| a.filename.as_str()).collect();
    if !risky.is_empty() {
        w.push(format!(
            "{} can run programs on your computer. Only open {} if you were expecting {} and trust the sender.",
            risky.join(", "),
            if risky.len() == 1 { "it" } else { "them" },
            if risky.len() == 1 { "it" } else { "them" },
        ));
    }
    w
}

/// Parses a whole message for reading. Inline images (cid:) become data: URIs.
pub fn letter_from_raw(folder_id: &str, uid: u32, raw: &[u8], flagged: bool) -> anyhow::Result<Letter> {
    let msg = MessageParser::default()
        .parse(raw)
        .ok_or_else(|| anyhow::anyhow!("This letter could not be read."))?;

    let has_html = msg.html_body().any(|p| p.is_content_type("text", "html"));
    let mut html = if has_html { msg.body_html(0).map(|c| c.into_owned()) } else { None };
    let mut inline_cids = Vec::new();
    if let Some(h) = html.as_mut() {
        for part in msg.parts() {
            let Some(cid) = part.content_id() else { continue };
            let cid = cid.trim().trim_start_matches('<').trim_end_matches('>');
            let needle = format!("cid:{cid}");
            if cid.is_empty() || !h.contains(&needle) {
                continue;
            }
            let ct = part
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
                .unwrap_or_else(|| "application/octet-stream".into());
            *h = h.replace(&needle, &format!("data:{ct};base64,{}", B64.encode(part.decoded())));
            inline_cids.push(cid.to_string());
        }
    }

    let attachments = msg
        .attachments()
        .enumerate()
        .filter(|(_, p)| {
            let cid = p.content_id().map(|c| c.trim().trim_start_matches('<').trim_end_matches('>').to_string());
            !cid.is_some_and(|c| inline_cids.contains(&c))
        })
        .map(|(index, p)| {
            let filename = clean(&p.attachment_name().map(str::to_string).unwrap_or_else(|| format!("attachment-{}", index + 1)));
            AttachmentInfo {
            index,
            risky: is_risky_name(&filename),
            filename,
            size: p.decoded_len(),
            content_type: p
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")))
                .unwrap_or_default(),
        }})
        .collect::<Vec<_>>();

    let references = msg
        .references()
        .map(|r| (0..r.len()).filter_map(|i| r.get(i).map(str::to_string)).collect())
        .unwrap_or_default();

    let from = clean_addr(addrs(msg.from()).into_iter().next().unwrap_or_default());
    let reply_to: Vec<Addr> = addrs(msg.reply_to()).into_iter().map(clean_addr).collect();
    let warnings = safety_warnings(raw, &from, &reply_to, &attachments);
    Ok(Letter {
        uid,
        folder_id: folder_id.into(),
        from,
        to: addrs(msg.to()).into_iter().map(clean_addr).collect(),
        cc: addrs(msg.cc()).into_iter().map(clean_addr).collect(),
        reply_to,
        subject: Some(clean(msg.subject().unwrap_or(""))).filter(|s| !s.is_empty()).unwrap_or_else(|| "(no subject)".into()),
        date: msg.date().map(|d| d.to_rfc3339()).unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        html,
        text: msg.body_text(0).map(|c| c.into_owned()).unwrap_or_default(),
        message_id: msg.message_id().map(str::to_string),
        references,
        flagged,
        attachments,
        warnings,
    })
}

/// Returns (filename, bytes) for the attachment at `index` (same numbering as `Letter.attachments`).
pub fn attachment_from_raw(raw: &[u8], index: usize) -> anyhow::Result<(String, Vec<u8>)> {
    let msg = MessageParser::default()
        .parse(raw)
        .ok_or_else(|| anyhow::anyhow!("This letter could not be read."))?;
    let part = msg
        .attachments()
        .nth(index)
        .ok_or_else(|| anyhow::anyhow!("Attachment not found."))?;
    let name = clean(&part.attachment_name().map(str::to_string).unwrap_or_else(|| format!("attachment-{}", index + 1)));
    Ok((name, part.decoded().into_owned()))
}
