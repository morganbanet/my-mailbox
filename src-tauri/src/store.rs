//! Settings in a small JSON file; the Gmail app password lives in Windows Credential Manager.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

const KEYRING_SERVICE: &str = "Bird Post (Gmail app password)";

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

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub email: Option<String>,
    pub name: Option<String>,
    pub chirp: Option<bool>,
    pub inbox_mark: Option<Mark>,
    /// Keep whole copies of letters from the last N days (0 = forever).
    pub keep_days: Option<u32>,
}

fn file(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir().context("no config folder")?.join("settings.json"))
}

pub fn load(app: &AppHandle) -> Settings {
    file(app)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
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

pub fn save_account(app: &AppHandle, account: &Account) -> Result<()> {
    keyring::Entry::new(KEYRING_SERVICE, &account.email)?
        .set_password(&account.password)
        .context("Could not save the password to Windows Credential Manager")?;
    update(app, |s| {
        s.email = Some(account.email.clone());
        s.name = Some(account.name.clone());
        s.inbox_mark = None; // new account, new baseline
    });
    Ok(())
}

pub fn load_account(app: &AppHandle) -> Option<Account> {
    let s = load(app);
    let email = s.email?;
    let password = keyring::Entry::new(KEYRING_SERVICE, &email).ok()?.get_password().ok()?;
    Some(Account { email, name: s.name.unwrap_or_default(), password })
}

pub fn clear_account(app: &AppHandle) {
    let s = load(app);
    if let Some(email) = &s.email {
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, email) {
            let _ = entry.delete_credential();
        }
    }
    update(app, |s| {
        s.email = None;
        s.name = None;
        s.inbox_mark = None;
    });
}
