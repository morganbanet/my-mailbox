//! Settings in a small JSON file; the Gmail app password lives in Windows Credential Manager.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const KEYRING_SERVICE: &str = "My Mailbox (Gmail app password)";
/// The name used before the app was renamed; passwords saved under it are moved over.
const OLD_KEYRING_SERVICE: &str = "Bird Post (Gmail app password)";

#[derive(Clone, Debug)]
pub struct Account {
    pub email: String,
    pub name: String,
    pub password: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub uid_validity: u32,
    pub last_uid: u32,
}

/// One Gmail account, with the settings that belong to it alone.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SavedAccount {
    pub email: String,
    pub name: Option<String>,
    /// The newest inbox letter the bird has told you about.
    pub inbox_mark: Option<Mark>,
    /// Keep whole copies of letters from the last N days (0 = forever).
    pub keep_days: Option<u32>,
    /// Call out when a letter arrives for this account.
    pub chirp: Option<bool>,
}

/// The mail window's last normal size and place, in physical pixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The account the mail window shows.
    pub email: Option<String>,
    /// Every account you've added, the open one included.
    #[serde(default)]
    pub accounts: Vec<SavedAccount>,
    /// Before there were several accounts these lived here; moved into `accounts` on load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox_mark: Option<Mark>,
    /// Defaults for an account that hasn't chosen its own.
    pub chirp: Option<bool>,
    pub keep_days: Option<u32>,
    /// "cafe" or "rustic".
    pub theme: Option<String>,
    pub rounded: Option<bool>,
    /// "robin", "eagle", "dragon", or "none" (no new-mail notification at all).
    pub courier: Option<String>,
    /// "left" or "right".
    pub fly_from: Option<String>,
    /// "left" or "right".
    pub perch: Option<String>,
    /// Lock after this many minutes unused (0 = only when asked). Only matters with a password.
    pub lock_after: Option<u32>,
    /// Ask for the password each time My Mailbox starts (on unless you turn it off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_on_start: Option<bool>,
    /// Lock when the window is minimized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_on_minimize: Option<bool>,
    /// Lock when the window is closed to the tray.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_on_hide: Option<bool>,
    /// Where the mail window was and how big, so it opens the same way next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowPlace>,
    /// A folder of your choosing for the mail copies (None = the app's own folder).
    pub mail_root: Option<String>,
    /// You switched off starting with Windows (it's on unless you do).
    pub autostart_off: Option<bool>,
    /// Take emoji out of subjects and names in the lists.
    pub strip_emoji: Option<bool>,
    /// Don't show how many unread letters are in Spam.
    pub hide_spam_count: Option<bool>,
    /// Little sound effects in the app (on unless switched off).
    pub sounds: Option<bool>,
}

impl Settings {
    pub fn account(&self, email: &str) -> Option<&SavedAccount> {
        self.accounts.iter().find(|a| a.email.eq_ignore_ascii_case(email))
    }

    pub fn account_mut(&mut self, email: &str) -> Option<&mut SavedAccount> {
        self.accounts.iter_mut().find(|a| a.email.eq_ignore_ascii_case(email))
    }

    pub fn active(&self) -> Option<&SavedAccount> {
        self.email.as_deref().and_then(|e| self.account(e))
    }

    pub fn active_mut(&mut self) -> Option<&mut SavedAccount> {
        let email = self.email.clone()?;
        self.account_mut(&email)
    }

    pub fn keep_days_for(&self, email: &str) -> Option<u32> {
        self.account(email).and_then(|a| a.keep_days).or(self.keep_days)
    }

    pub fn chirp_for(&self, email: &str) -> bool {
        self.account(email).and_then(|a| a.chirp).or(self.chirp).unwrap_or(true)
    }

    /// Settings from before several accounts: the one account moves into the list.
    fn migrate(&mut self) {
        if let Some(email) = self.email.clone() {
            if self.account(&email).is_none() {
                self.accounts.push(SavedAccount {
                    email,
                    name: self.name.take(),
                    inbox_mark: self.inbox_mark.take(),
                    keep_days: self.keep_days,
                    chirp: self.chirp,
                });
            }
        }
        self.name = None;
        self.inbox_mark = None;
    }
}

fn file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir().context("no config folder")?.join("settings.json"))
}

pub fn load(app: &AppHandle) -> Settings {
    file(app)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
        .map(|mut s| {
            s.migrate();
            s
        })
        .unwrap_or_default()
}

pub fn save(app: &AppHandle, settings: &Settings) -> Result<()> {
    let path = file(app)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(settings)?)?;
    Ok(())
}

pub fn update(app: &AppHandle, f: impl FnOnce(&mut Settings)) {
    let mut s = load(app);
    f(&mut s);
    if let Err(e) = save(app, &s) {
        eprintln!("[settings] {e:#}");
    }
}

/// Adds an account (or updates its password) and makes it the open one.
pub fn save_account(app: &AppHandle, account: &Account) -> Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, &account.email)?
        .set_password(&account.password)
        .context(if cfg!(windows) { "Could not save the password to Windows Credential Manager" } else { "Could not save the password to the system keyring" })?;
    update(app, |s| {
        let name = Some(account.name.clone()).filter(|n| !n.is_empty());
        match s.account_mut(&account.email) {
            Some(a) => {
                if name.is_some() {
                    a.name = name;
                }
            }
            None => s.accounts.push(SavedAccount { email: account.email.clone(), name, ..Default::default() }),
        }
        s.email = Some(account.email.clone());
    });
    Ok(())
}

fn password(email: &str) -> Option<String> {
    match keyring::Entry::new(KEYRING_SERVICE, email).ok()?.get_password() {
        Ok(p) => Some(p),
        Err(_) => {
            let old = keyring::Entry::new(OLD_KEYRING_SERVICE, email).ok()?;
            let p = old.get_password().ok()?;
            if keyring::Entry::new(KEYRING_SERVICE, email).ok()?.set_password(&p).is_ok() {
                let _ = old.delete_credential();
            }
            Some(p)
        }
    }
}

/// The open account, with its password.
pub fn load_account(app: &AppHandle) -> Option<Account> {
    let email = load(app).email?;
    load_account_for(app, &email)
}

pub fn load_account_for(app: &AppHandle, email: &str) -> Option<Account> {
    let s = load(app);
    let saved = s.account(email)?;
    let password = password(&saved.email)?;
    Some(Account { email: saved.email.clone(), name: saved.name.clone().unwrap_or_default(), password })
}

/// Every account but the open one, with passwords (for the bird to keep watch on).
pub fn other_accounts(app: &AppHandle) -> Vec<Account> {
    let s = load(app);
    let active = s.email.clone().unwrap_or_default();
    s.accounts
        .iter()
        .filter(|a| !a.email.eq_ignore_ascii_case(&active))
        .filter_map(|a| load_account_for(app, &a.email))
        .collect()
}

pub fn mark_for(app: &AppHandle, email: &str) -> Option<Mark> {
    load(app).account(email).and_then(|a| a.inbox_mark.clone())
}

pub fn set_mark(app: &AppHandle, email: &str, mark: Mark) {
    update(app, |s| {
        if let Some(a) = s.account_mut(email) {
            a.inbox_mark = Some(mark);
        }
    });
}

/// Opens another account in the mail window.
pub fn activate(app: &AppHandle, email: &str) -> bool {
    let mut found = false;
    update(app, |s| {
        if let Some(a) = s.account(email) {
            s.email = Some(a.email.clone());
            found = true;
        }
    });
    found
}

/// Forgets the open account (its password too); the next one, if any, becomes the open one.
pub fn clear_account(app: &AppHandle) -> Option<String> {
    let s = load(app);
    if let Some(email) = &s.email {
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, email) {
            let _ = entry.delete_credential();
        }
    }
    let mut next = None;
    update(app, |s| {
        if let Some(email) = s.email.take() {
            s.accounts.retain(|a| !a.email.eq_ignore_ascii_case(&email));
        }
        next = s.accounts.first().map(|a| a.email.clone());
        s.email = next.clone();
    });
    next
}
