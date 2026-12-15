//! A small diagnostics log: timings and errors only, never mail content or addresses.
//! Written to `%LOCALAPPDATA%\com.mymailbox.app\logs\my-mailbox.log` (kept under ~1 MB).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LOG: OnceLock<Mutex<Option<(PathBuf, File)>>> = OnceLock::new();
const MAX_BYTES: u64 = 1024 * 1024;

pub fn init(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("my-mailbox.log");
    // Keep one previous log around and start fresh when the current one gets big.
    if std::fs::metadata(&path).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("my-mailbox.old.log"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path).ok();
    let _ = LOG.set(Mutex::new(file.map(|f| (path, f))));
    write(&format!("--- My Mailbox {} started", env!("CARGO_PKG_VERSION")));
}

pub fn write(line: &str) {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let line = format!("{stamp} {line}");
    eprintln!("{line}");
    if let Some(lock) = LOG.get() {
        if let Ok(mut guard) = lock.lock() {
            if let Some((_, f)) = guard.as_mut() {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}

#[macro_export]
macro_rules! diag {
    ($($arg:tt)*) => { $crate::diag::write(&format!($($arg)*)) };
}
