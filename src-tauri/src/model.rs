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
            addrs(m.from()).into_iter().next().unwrap_or_default(),
            addrs(m.to()),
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
        subject: if subject.trim().is_empty() { "(no subject)".into() } else { subject },
        date: date.or(fallback_date).unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        seen,
        flagged,
        has_attachments,
    }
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
        .map(|(index, p)| AttachmentInfo {
            index,
            filename: p.attachment_name().map(str::to_string).unwrap_or_else(|| format!("attachment-{}", index + 1)),
            size: p.decoded_len(),
            content_type: p
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("")))
                .unwrap_or_default(),
        })
        .collect();

    let references = msg
        .references()
        .map(|r| (0..r.len()).filter_map(|i| r.get(i).map(str::to_string)).collect())
        .unwrap_or_default();

    Ok(Letter {
        uid,
        folder_id: folder_id.into(),
        from: addrs(msg.from()).into_iter().next().unwrap_or_default(),
        to: addrs(msg.to()),
        cc: addrs(msg.cc()),
        reply_to: addrs(msg.reply_to()),
        subject: msg.subject().filter(|s| !s.trim().is_empty()).unwrap_or("(no subject)").to_string(),
        date: msg.date().map(|d| d.to_rfc3339()).unwrap_or_else(|| chrono::Utc::now().to_rfc3339()),
        html,
        text: msg.body_text(0).map(|c| c.into_owned()).unwrap_or_default(),
        message_id: msg.message_id().map(str::to_string),
        references,
        flagged,
        attachments,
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
    let name = part.attachment_name().map(str::to_string).unwrap_or_else(|| format!("attachment-{}", index + 1));
    Ok((name, part.decoded().into_owned()))
}
