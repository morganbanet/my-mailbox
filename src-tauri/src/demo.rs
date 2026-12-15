//! A pretend mailbox with made-up letters, for `npm run demo` and "Peek at a demo".

use chrono::{Duration, Utc};

use crate::model::{Addr, AttachmentInfo, Folder, Letter, ListPage, Summary, PAGE_SIZE};

struct DemoLetter {
    uid: u32,
    folder: &'static str,
    seen: bool,
    flagged: bool,
    minutes_ago: i64,
    from: (&'static str, &'static str),
    to: Option<(String, String)>,
    subject: String,
    text: String,
    html: Option<&'static str>,
    attachments: Vec<(&'static str, usize, &'static str)>,
}

pub struct Demo {
    letters: Vec<DemoLetter>,
    next_uid: u32,
}

const ROASTERY_HTML: &str = r#"<div style="font-family:Georgia,serif;max-width:520px;margin:0 auto;color:#3b2a20">
  <h2 style="color:#6b3f22;margin:0 0 8px">Your parcel has left the roastery</h2>
  <p>Thanks for your order! This month's roast is a <b>Huila washed</b> with notes of
  dark cherry, panela and cocoa nib.</p>
  <table style="border-collapse:collapse;margin:12px 0">
    <tr><td style="padding:4px 14px 4px 0;color:#7a6250">Roast</td><td>Medium</td></tr>
    <tr><td style="padding:4px 14px 4px 0;color:#7a6250">Weight</td><td>340 g</td></tr>
    <tr><td style="padding:4px 14px 4px 0;color:#7a6250">Arrives</td><td>Thursday</td></tr>
  </table>
  <p>Brewing tip: 1:16 ratio, 94&deg;C water, 3&frac12; minute steep.</p>
  <p><a href="https://example.org/track">Track your parcel</a> &middot; <a href="mailto:hello@example.org">Write to us</a></p>
  <img src="https://example.org/banner.jpg" width="480" height="120" alt="Fresh beans">
</div>"#;

fn l(
    uid: u32, folder: &'static str, seen: bool, flagged: bool, minutes_ago: i64,
    from: (&'static str, &'static str), subject: &str, text: &str,
) -> DemoLetter {
    DemoLetter {
        uid, folder, seen, flagged, minutes_ago, from, to: None,
        subject: subject.into(), text: text.into(), html: None, attachments: vec![],
    }
}

impl Demo {
    pub fn new() -> Self {
        let mut letters = vec![
            l(112, "inbox", false, false, 18, ("Juniper Hale", "juniper@example.com"),
              "Saturday morning at the corner café?",
              "Hi friend,\n\nThe little café on Alder Street finally reopened. They have the cardamom buns again!\n\nWould you like to meet there Saturday around 9? I'll save the window seat.\n\nWarmly,\nJuniper"),
            l(111, "inbox", false, true, 120, ("Hearth & Grind Roasters", "hello@example.org"),
              "Your winter beans are on their way", "Your parcel has left the roastery."),
            l(110, "inbox", true, false, 420, ("Grandma Rosa", "rosa@example.net"),
              "The cinnamon roll recipe you asked for",
              "My dear,\n\nHere it is, written down at last.\n\n- 4 cups flour\n- 1 cup warm milk\n- 1/3 cup butter, softened\n- 2 eggs\n- 1 packet yeast\n- Plenty of cinnamon, more than you think\n\nLet the dough rise somewhere warm, by the window is best. Roll it thin, butter it generously, and bake until the kitchen smells like December.\n\nCall me when you make them.\n\nLove,\nGrandma"),
            l(109, "inbox", true, false, 1560, ("Neighborhood Book Club", "club@example.com"),
              "January pick: a quiet novel for snowy evenings",
              "Hello readers,\n\nOur January book is a slow, gentle one about a lighthouse keeper and the letters she writes but never sends.\n\nWe'll meet the last Thursday of the month in the back room. Bring a mug.\n\n— The Book Club"),
            l(108, "inbox", true, true, 3000, ("Theo Marsh", "theo@example.com"),
              "Photos from the lake trip",
              "Finally sorted through them. The one of the canoe at sunrise is my favorite.\n\nI'll send the rest on a USB stick, there are too many for email.\n\nTheo"),
            l(107, "inbox", true, false, 4800, ("Alder Street Library", "notices@example.org"),
              "A book you reserved is ready",
              "Good news! The book you reserved is waiting for you at the front desk.\n\nWe'll hold it for 7 days."),
            l(106, "inbox", true, false, 8400, ("Mina Okafor", "mina@example.com"),
              "Re: pottery class sign-up",
              "Yes! I signed us both up for the Tuesday evening wheel class. Wear something you don't mind getting clay on.\n\nMina"),
            l(301, "sent", true, false, 1800, ("You", "you@example.com"),
              "Thank you for the jam!",
              "Juniper,\n\nThe fig jam was perfect on toast this morning. Thank you!\n\nSee you soon."),
        ];
        letters[1].html = Some(ROASTERY_HTML);
        letters[1].attachments = vec![("brew-guide.pdf", 184_320, "application/pdf")];
        letters[4].attachments = vec![("canoe-sunrise.jpg", 2_457_600, "image/jpeg")];
        letters[7].to = Some(("Juniper Hale".into(), "juniper@example.com".into()));
        Self { letters, next_uid: 113 }
    }

    fn date(minutes_ago: i64) -> String {
        (Utc::now() - Duration::minutes(minutes_ago)).to_rfc3339()
    }

    fn summary(d: &DemoLetter) -> Summary {
        Summary {
            uid: d.uid,
            from: Addr::new(d.from.0, d.from.1),
            to: vec![d.to.as_ref().map(|t| Addr::new(&t.0, &t.1)).unwrap_or_else(|| Addr::new("You", "you@example.com"))],
            subject: d.subject.clone(),
            date: Self::date(d.minutes_ago),
            seen: d.seen,
            flagged: d.flagged,
            has_attachments: !d.attachments.is_empty(),
            kept: true,
            pinned: false,
        }
    }

    fn in_folder<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a DemoLetter> + 'a {
        self.letters.iter().filter(move |d| match folder {
            "starred" => d.flagged && d.folder != "trash",
            "all" => d.folder != "trash" && d.folder != "spam",
            f => d.folder == f,
        })
    }

    pub fn folders(&self) -> Vec<Folder> {
        let unread = self.letters.iter().filter(|d| d.folder == "inbox" && !d.seen).count() as u32;
        [("inbox", "Inbox"), ("starred", "Starred"), ("sent", "Sent"), ("drafts", "Drafts"),
         ("all", "All Mail"), ("spam", "Spam"), ("trash", "Trash")]
            .iter()
            .map(|(id, name)| Folder { id: id.to_string(), name: name.to_string(), unread: if *id == "inbox" { unread } else { 0 } })
            .collect()
    }

    pub fn list(&self, folder: &str, query: &str) -> ListPage {
        let q = query.trim().to_lowercase();
        let mut items: Vec<&DemoLetter> = self
            .in_folder(folder)
            .filter(|d| q.is_empty() || format!("{} {} {}", d.subject, d.from.0, d.text).to_lowercase().contains(&q))
            .collect();
        items.sort_by_key(|d| d.minutes_ago);
        ListPage {
            total: items.len() as u32,
            messages: items.into_iter().map(Self::summary).collect(),
            page: 0,
            page_size: PAGE_SIZE,
            copying: false,
        }
    }

    fn find(&mut self, uid: u32) -> Result<&mut DemoLetter, String> {
        self.letters.iter_mut().find(|d| d.uid == uid).ok_or_else(|| "That letter could not be found.".to_string())
    }

    pub fn open(&mut self, folder: &str, uid: u32) -> Result<Letter, String> {
        let d = self.find(uid)?;
        d.seen = true;
        Ok(Letter {
            uid,
            folder_id: folder.into(),
            from: Addr::new(d.from.0, d.from.1),
            to: vec![d.to.as_ref().map(|t| Addr::new(&t.0, &t.1)).unwrap_or_else(|| Addr::new("You", "you@example.com"))],
            cc: vec![],
            reply_to: vec![],
            subject: d.subject.clone(),
            date: Self::date(d.minutes_ago),
            html: d.html.map(str::to_string),
            text: d.text.clone(),
            message_id: Some(format!("<demo-{uid}@example.com>")),
            references: vec![],
            flagged: d.flagged,
            attachments: d
                .attachments
                .iter()
                .enumerate()
                .map(|(index, (n, size, ct))| AttachmentInfo { index, filename: n.to_string(), size: *size, content_type: ct.to_string(), risky: crate::model::is_risky_name(n) })
                .collect(),
            warnings: vec![],
        })
    }

    pub fn attachment(&mut self, uid: u32, index: usize) -> Result<(String, Vec<u8>), String> {
        let d = self.find(uid)?;
        let (name, _, _) = d.attachments.get(index).ok_or("Attachment not found.")?;
        Ok((name.to_string(), b"This is a pretend attachment from the My Mailbox demo.\n".to_vec()))
    }

    pub fn set_flag(&mut self, uid: u32, flag: &str, on: bool) -> Result<(), String> {
        let d = self.find(uid)?;
        match flag {
            "seen" => d.seen = on,
            "starred" => d.flagged = on,
            _ => return Err(format!("Unknown flag {flag}")),
        }
        Ok(())
    }

    pub fn move_to(&mut self, uid: u32, target: &'static str) -> Result<(), String> {
        self.find(uid)?.folder = target;
        Ok(())
    }

    pub fn send(&mut self, to: &str, subject: &str, text: &str) {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut d = l(uid, "sent", true, false, 0, ("You", "you@example.com"), subject, text);
        d.to = Some((String::new(), to.to_string()));
        self.letters.push(d);
    }

    /// Drops a pretend letter into the inbox (used by "Send a test bird").
    pub fn deliver_test_letter(&mut self) -> Summary {
        const SAMPLES: [(&str, &str, &str, &str); 3] = [
            ("Juniper Hale", "juniper@example.com", "One more thing about Saturday", "They also have a new pear tart. Just saying.\n\n— J"),
            ("Grandma Rosa", "rosa@example.net", "Did the rolls rise?", "Tell me everything.\n\nLove, Grandma"),
            ("Theo Marsh", "theo@example.com", "Found the USB stick", "It was in my coat pocket the whole time."),
        ];
        let uid = self.next_uid;
        self.next_uid += 1;
        let (name, addr, subject, text) = SAMPLES[uid as usize % SAMPLES.len()];
        for d in self.letters.iter_mut() {
            d.minutes_ago += 1;
        }
        let d = l(uid, "inbox", false, false, 0, (name, addr), subject, text);
        let s = Self::summary(&d);
        self.letters.push(d);
        s
    }
}
