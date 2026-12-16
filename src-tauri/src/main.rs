// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod courier;
mod demo;
mod diag;
mod gmail;
mod local;
mod mailbox;
mod model;
mod preview;
mod store;
#[cfg(target_os = "linux")]
mod tray_linux;
mod vault;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
#[cfg(not(target_os = "linux"))]
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
#[cfg(not(target_os = "linux"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::image::Image;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt;
use tokio::sync::watch;

use demo::Demo;
use gmail::{Draft, Gmail, NewMail};
use local::LocalStore;
use mailbox::Mailbox;
use model::{Folder, Letter, ListPage, Summary};
use store::Account;

#[derive(Clone)]
enum Backend {
    Gmail(Arc<Mailbox>, Arc<watch::Sender<bool>>),
    Demo(Arc<Mutex<Demo>>),
}

#[derive(Default)]
struct AppState {
    backend: Mutex<Option<Backend>>,
    /// Letters the bird is carrying right now.
    pending: Mutex<Vec<Summary>>,
    /// The bird's clickable area inside the overlay, in CSS pixels.
    hitbox: Mutex<Option<(f64, f64, f64, f64)>>,
    #[cfg_attr(target_os = "linux", allow(dead_code))] // Linux: the courier helper does this
    poller_running: AtomicBool,
    /// The bird page has loaded and is listening.
    bird_ready: AtomicBool,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    bird_building: AtomicBool,
    while_away: AtomicBool,
    /// Set when the bird is clicked before the mail window exists: (uid to open).
    open_on_start: Mutex<Option<Option<u32>>>,
    main_building: AtomicBool,
    /// Bumped on every move or resize of the mail window; the place is saved once it settles.
    place_moves: AtomicU32,
    online: AtomicBool,
    /// Only files the user picked in the file dialog may be attached.
    picked: Mutex<HashSet<PathBuf>>,
    /// The key that unseals the mail copy, while the mailbox is unlocked.
    key: Mutex<Option<vault::Key>>,
    /// The mailbox has a password and is locked: only the bird's watcher runs.
    locked: AtomicBool,
    /// Stops the watcher that runs while locked.
    locked_watch: Mutex<Option<watch::Sender<bool>>>,
    /// Why the mail copy couldn't be opened (say, its drive is unplugged).
    storage_error: Mutex<Option<String>>,
    last_activity: Mutex<Option<Instant>>,
    /// Watchers for the accounts that aren't open, so the bird brings their letters too.
    others: Mutex<Vec<watch::Sender<bool>>>,
    /// Which account the letters the bird is carrying came to (the latest one).
    pending_from: Mutex<Option<String>>,
}

type Res<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn backend(state: &AppState) -> Res<Backend> {
    state.backend.lock().unwrap().clone().ok_or_else(|| "Not signed in.".to_string())
}

// ------------------------------------------------------------------------------------------
// Starting and stopping the mail backend
// ------------------------------------------------------------------------------------------

fn stop_backend(app: &AppHandle) -> Option<Arc<Mailbox>> {
    let state = app.state::<AppState>();
    if let Some(tx) = state.locked_watch.lock().unwrap().take() {
        let _ = tx.send(true);
    }
    let old = state.backend.lock().unwrap().take();
    if let Some(Backend::Gmail(m, stop)) = old {
        let _ = stop.send(true);
        if let Err(e) = m.store.persist() {
            diag!("could not save the sealed index: {e:#}");
        }
        let g = m.gmail.clone();
        tauri::async_runtime::spawn(async move { g.logout().await });
        return Some(m);
    }
    None
}

/// Stops the mailbox and waits for its copy worker to let go of the files.
async fn stop_backend_and_wait(app: &AppHandle) {
    if let Some(m) = stop_backend(app) {
        let store = m.store.clone();
        drop(m);
        for _ in 0..80 {
            if Arc::strong_count(&store) <= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(125)).await;
        }
        let _ = store.persist();
    }
}

fn safe_name(email: &str) -> String {
    email.chars().map(|c| if c.is_ascii_alphanumeric() || "@._-+".contains(c) { c } else { '_' }).collect()
}

/// The default home for mail copies: %LOCALAPPDATA%\com.mymailbox.app\mail.
fn default_mail_root(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join("mail"))
}

/// Where mail copies are kept: the folder chosen in Settings, or the default.
fn mail_root(app: &AppHandle) -> Option<PathBuf> {
    match store::load(app).mail_root {
        Some(r) if !r.is_empty() => Some(PathBuf::from(r)),
        _ => default_mail_root(app),
    }
}

/// This account's copy of the mailbox: <mail root>\<address>.
fn mail_dir(app: &AppHandle, email: &str) -> Option<PathBuf> {
    mail_root(app).map(|d| d.join(safe_name(email)))
}

const DEFAULT_KEEP_DAYS: u32 = 365;

fn keep_days(app: &AppHandle, email: &str) -> u32 {
    store::load(app).keep_days_for(email).unwrap_or(DEFAULT_KEEP_DAYS)
}

fn start_gmail(app: &AppHandle, account: Account) -> Res<()> {
    stop_backend(app);
    let state = app.state::<AppState>();
    *state.storage_error.lock().unwrap() = None;
    let dir = mail_dir(app, &account.email).ok_or("No folder for the mail copy.")?;
    let mut key = state.key.lock().unwrap().clone();
    let mut remembered = false;
    if key.is_none() && vault::is_locked(&dir) {
        if !store::load(app).lock_on_start.unwrap_or(true) {
            key = remembered_key(&account.email);
            remembered = key.is_some();
        }
        if key.is_none() {
            start_locked(app, account);
            return Ok(());
        }
        *state.key.lock().unwrap() = key.clone();
        touch_activity(app);
    }
    let missing_root = mail_root(app).is_some_and(|r| !r.exists()) && store::load(app).mail_root.is_some();
    let opened = if missing_root {
        Err(anyhow::anyhow!("The folder isn't there (is the drive plugged in?)"))
    } else {
        LocalStore::open(dir.clone(), key)
    };
    let local = match opened {
        Ok(l) => Arc::new(l),
        Err(e) if remembered => {
            // The remembered key no longer fits (say a backup with another password was restored).
            diag!("the remembered key didn't open the copy: {e:#}");
            forget_key(&account.email);
            *state.key.lock().unwrap() = None;
            start_locked(app, account);
            return Ok(());
        }
        Err(e) => {
            diag!("could not open the mail copy: {e:#}");
            let msg = format!("Your letters are kept in {}, but they can’t be opened there right now: {e:#}", dir.display());
            *state.storage_error.lock().unwrap() = Some(msg.clone());
            // Still let the bird bring news of new mail.
            start_watch_only(app, account);
            return Err(msg);
        }
    };
    state.locked.store(false, Ordering::SeqCst);
    let (tx, rx) = watch::channel(false);
    let (c1, c2) = (app.clone(), app.clone());
    let mailbox = mailbox::start(
        account.clone(),
        local,
        keep_days(app, &account.email),
        rx.clone(),
        move || {
            let _ = c1.emit_to("main", "mail:changed", ());
        },
        move |progress| {
            let _ = c2.emit_to("main", "sync:progress", progress);
        },
    );
    let state = app.state::<AppState>();
    *state.backend.lock().unwrap() = Some(Backend::Gmail(mailbox.clone(), Arc::new(tx)));
    state.pending.lock().unwrap().clear();

    let (a1, a2, a3) = (app.clone(), app.clone(), app.clone());
    let (e1, e2) = (account.email.clone(), account.email.clone());
    gmail::spawn_watcher(
        account.clone(),
        store::mark_for(app, &account.email),
        rx,
        move |mark| store::set_mark(&a1, &e1, mark),
        move |NewMail { messages, while_away }| on_new_mail(&a2, Some(e2.clone()), messages, while_away, false),
        move |online| {
            a3.state::<AppState>().online.store(online, Ordering::Relaxed);
            let _ = a3.emit_to("main", "mail:status", if online { "online" } else { "offline" });
        },
        move || mailbox.request_sync(&["inbox"]),
    );
    refresh_tray(app);
    Ok(())
}

/// Locked: nothing of the copy is opened, but the bird still says when mail comes.
fn start_locked(app: &AppHandle, account: Account) {
    app.state::<AppState>().locked.store(true, Ordering::SeqCst);
    start_watch_only(app, account);
}

fn start_watch_only(app: &AppHandle, account: Account) {
    let state = app.state::<AppState>();
    let (tx, rx) = watch::channel(false);
    if let Some(old) = state.locked_watch.lock().unwrap().replace(tx) {
        let _ = old.send(true);
    }
    let (a1, a2, a3) = (app.clone(), app.clone(), app.clone());
    let (e1, e2) = (account.email.clone(), account.email.clone());
    gmail::spawn_watcher(
        account.clone(),
        store::mark_for(app, &account.email),
        rx,
        move |mark| store::set_mark(&a1, &e1, mark),
        move |NewMail { messages, while_away }| on_new_mail(&a2, Some(e2.clone()), messages, while_away, false),
        move |online| {
            a3.state::<AppState>().online.store(online, Ordering::Relaxed);
            let _ = a3.emit_to("main", "mail:status", if online { "online" } else { "offline" });
        },
        || {},
    );
    refresh_tray(app);
}

/// Keeps watch on every account that isn't open, so the bird brings their letters too.
fn start_others(app: &AppHandle) {
    let state = app.state::<AppState>();
    for old in state.others.lock().unwrap().drain(..) {
        let _ = old.send(true);
    }
    if is_demo(app) {
        return;
    }
    for account in store::other_accounts(app) {
        let (tx, rx) = watch::channel(false);
        let (a1, a2) = (app.clone(), app.clone());
        let (e1, e2) = (account.email.clone(), account.email.clone());
        gmail::spawn_watcher(
            account.clone(),
            store::mark_for(app, &account.email),
            rx,
            move |mark| store::set_mark(&a1, &e1, mark),
            move |NewMail { messages, while_away }| on_new_mail(&a2, Some(e2.clone()), messages, while_away, false),
            |_| {},
            || {},
        );
        state.others.lock().unwrap().push(tx);
    }
}

/// Forgets everything about the open mailbox's session (its key above all) before another opens.
fn reset_session(app: &AppHandle) {
    let state = app.state::<AppState>();
    *state.key.lock().unwrap() = None;
    state.locked.store(false, Ordering::SeqCst);
    *state.storage_error.lock().unwrap() = None;
}

/// Opens another of your accounts in the mail window.
async fn switch_to(app: &AppHandle, email: &str) -> Res<()> {
    let account = store::load_account_for(app, email)
        .ok_or("The password for that account is missing. Add the account again.")?;
    stop_backend_and_wait(app).await;
    reset_session(app);
    store::activate(app, &account.email);
    let _ = start_gmail(app, account); // a storage problem shows in the window
    start_others(app);
    refresh_tray(app);
    let _ = app.emit_to("main", "app:switched", ());
    diag!("switched account");
    Ok(())
}

fn is_locked(app: &AppHandle) -> bool {
    app.state::<AppState>().locked.load(Ordering::SeqCst)
}

const KEY_SERVICE: &str = "My Mailbox (mail key)";

/// The key remembered in Windows Credential Manager, if you chose not to be asked on start.
fn remembered_key(email: &str) -> Option<vault::Key> {
    let text = keyring::Entry::new(KEY_SERVICE, email).ok()?.get_password().ok()?;
    vault::Key::from_text(&text)
}

fn forget_key(email: &str) {
    if let Ok(entry) = keyring::Entry::new(KEY_SERVICE, email) {
        let _ = entry.delete_credential();
    }
}

/// Keeps Credential Manager in step with "ask for the password when My Mailbox starts":
/// the key is remembered only while that's off (and the mailbox is open).
fn sync_remembered_key(app: &AppHandle) {
    let settings = store::load(app);
    let Some(email) = settings.email.clone() else { return };
    let key = app.state::<AppState>().key.lock().unwrap().clone();
    match key {
        Some(k) if !settings.lock_on_start.unwrap_or(true) => {
            if let Ok(entry) = keyring::Entry::new(KEY_SERVICE, &email) {
                let _ = entry.set_password(&k.to_text());
            }
        }
        _ if settings.lock_on_start.unwrap_or(true) => forget_key(&email),
        _ => {}
    }
}

/// Locks the mailbox: saves and closes the copy, forgets the key, and tells the window.
async fn lock_mailbox(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.key.lock().unwrap().is_none() {
        return; // no password set, or already locked
    }
    stop_backend_and_wait(app).await;
    *state.key.lock().unwrap() = None;
    if let Some(account) = store::load_account(app) {
        start_locked(app, account);
    }
    let _ = app.emit_to("main", "app:locked", ());
    diag!("mailbox locked");
}

fn start_demo(app: &AppHandle) {
    stop_backend(app);
    let state = app.state::<AppState>();
    *state.backend.lock().unwrap() = Some(Backend::Demo(Arc::new(Mutex::new(Demo::new()))));
    state.pending.lock().unwrap().clear();
    state.online.store(true, Ordering::Relaxed);
    refresh_tray(app);
}

fn is_demo(app: &AppHandle) -> bool {
    matches!(*app.state::<AppState>().backend.lock().unwrap(), Some(Backend::Demo(_)))
}

// ------------------------------------------------------------------------------------------
// The bird
// ------------------------------------------------------------------------------------------

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Shows the mail window, building it if it was closed. Closing it really closes it,
/// so an idle My Mailbox in the tray holds no web view at all.
/// Linux: open the mail window from a click in the top bar. The click came with a Wayland
/// activation token, which is what allows the window to come to the front.
#[cfg(target_os = "linux")]
fn show_main_activated(app: &AppHandle, token: Option<String>) {
    if let (Some(w), Some(token)) = (main_window(app), token) {
        let window = w.clone();
        let _ = w.run_on_main_thread(move || {
            use gtk::prelude::GtkWindowExt;
            if let Ok(g) = window.gtk_window() {
                g.set_startup_id(&token);
                g.present();
            }
        });
        return;
    }
    show_main(app);
}

fn show_main(app: &AppHandle) {
    if let Some(w) = main_window(app) {
        // Wayland lets an app neither bring back a minimized window nor raise one by itself
        // (GNOME just says "My Mailbox is ready"). Showing it afresh puts it in front.
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && !w.is_focused().unwrap_or(false) {
            let _ = w.hide();
        }
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if app.state::<AppState>().main_building.swap(true, Ordering::SeqCst) {
        return;
    }
    // Windows must not be built on the main thread from an event handler (WebView2 deadlock).
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match build_main(&app) {
            Ok(w) => {
                let _ = w.show();
                let _ = w.set_focus();
            }
            Err(e) => eprintln!("[window] {e}"),
        }
        app.state::<AppState>().main_building.store(false, Ordering::SeqCst);
    });
}

fn on_new_mail(app: &AppHandle, account: Option<String>, messages: Vec<Summary>, while_away: bool, test: bool) {
    let active = store::load(app).email;
    let for_open = account.is_none() || account.as_deref().map(str::to_lowercase) == active.as_deref().map(str::to_lowercase);
    if for_open {
        let _ = app.emit_to("main", "mail:changed", ());
    } else {
        let _ = app.emit_to("main", "accounts:changed", ());
    }
    // No courier chosen: the lists and counts update, and that's all. Nothing pops up.
    if !test && store::load(app).courier.as_deref() == Some("none") {
        return;
    }
    // If you're already looking at that mailbox, the bird doesn't need to fly in.
    if !test && for_open {
        if let Some(w) = main_window(app) {
            let looking = w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false) && !w.is_minimized().unwrap_or(false);
            if looking {
                return;
            }
        }
    }
    {
        let state = app.state::<AppState>();
        let mut pending = state.pending.lock().unwrap();
        let mut all = messages;
        all.extend(pending.drain(..));
        all.truncate(50);
        *pending = all;
        *state.pending_from.lock().unwrap() = account.or(active);
    }
    deliver_bird(app, while_away);
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct BirdPayload {
    count: usize,
    while_away: bool,
    from: String,
    subject: String,
    chirp: bool,
    courier: String,
    fly_from: String,
    perch: String,
    theme: String,
    rounded: bool,
    /// Locked: the note doesn't say who wrote or what about.
    locked: bool,
    /// Which of your accounts it came to (only when you have more than one).
    account: String,
}

fn deliver_bird(app: &AppHandle, while_away: bool) {
    let state = app.state::<AppState>();
    state.while_away.store(while_away, Ordering::SeqCst);
    // Linux: the bird flies from a helper process of its own (see courier.rs).
    #[cfg(target_os = "linux")]
    {
        if !courier::running() {
            state.bird_ready.store(false, Ordering::SeqCst);
            if let Err(e) = courier::start(app) {
                diag!("could not start the courier: {e}");
            }
        } else if state.bird_ready.load(Ordering::SeqCst) {
            if let Some(payload) = bird_payload(app, while_away) {
                courier::send(json!({ "cmd": "deliver", "payload": payload }));
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    deliver_to_window(app, while_away);
}

#[cfg(not(target_os = "linux"))]
fn deliver_to_window(app: &AppHandle, while_away: bool) {
    let state = app.state::<AppState>();
    let Some(bird) = app.get_webview_window("bird") else {
        // The overlay only exists while a bird is out. Build it; it calls `bird_ready` once
        // loaded, which delivers.
        if !state.bird_building.swap(true, Ordering::SeqCst) {
            state.bird_ready.store(false, Ordering::SeqCst);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = build_bird(&app) {
                    eprintln!("[window] {e}");
                }
                app.state::<AppState>().bird_building.store(false, Ordering::SeqCst);
            });
        }
        return;
    };
    if !state.bird_ready.load(Ordering::SeqCst) {
        return;
    }
    let Some(payload) = bird_payload(app, while_away) else { return };
    if !bird.is_visible().unwrap_or(false) {
        if let Ok(Some(monitor)) = bird.primary_monitor() {
            let area = monitor.work_area();
            let _ = bird.set_position(PhysicalPosition::new(area.position.x, area.position.y));
            let _ = bird.set_size(PhysicalSize::new(area.size.width, area.size.height));
        }
        let _ = bird.set_ignore_cursor_events(true);
        let _ = bird.show();
        let _ = bird.set_always_on_top(true);
    }
    let _ = bird.emit("bird:deliver", payload);
    start_hover_poller(app.clone());
}

/// What the bird carries: who the newest letter is from, and how the bird should look.
fn bird_payload(app: &AppHandle, while_away: bool) -> Option<BirdPayload> {
    Some({
        let state = app.state::<AppState>();
        let pending = state.pending.lock().unwrap();
        let latest = pending.first()?;
        let s = store::load(app);
        let to = state.pending_from.lock().unwrap().clone().or_else(|| s.email.clone()).unwrap_or_default();
        let is_open = s.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(&to));
        // Letters for a sealed mailbox don't say who wrote or what about.
        let locked = if is_open { is_locked(app) } else { mail_dir(app, &to).is_some_and(|d| vault::is_locked(&d)) };
        BirdPayload {
            count: pending.len(),
            while_away,
            from: if locked { String::new() } else if latest.from.name.is_empty() { latest.from.address.clone() } else { latest.from.name.clone() },
            subject: if locked { String::new() } else { latest.subject.clone() },
            chirp: s.chirp_for(&to),
            courier: s.courier.clone().unwrap_or_else(|| "robin".into()),
            fly_from: s.fly_from.clone().unwrap_or_else(|| "left".into()),
            perch: s.perch.clone().unwrap_or_else(|| "right".into()),
            theme: theme(app),
            rounded: s.rounded.unwrap_or(true),
            locked,
            account: if s.accounts.len() > 1 { to } else { String::new() },
        }
    })
}

/// Sends a waiting bird away at once.
fn close_bird(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        courier::stop();
        courier_gone(app);
    }
    #[cfg(not(target_os = "linux"))]
    if let Some(b) = app.get_webview_window("bird") {
        let _ = b.close();
    }
}

/// Asks a waiting bird to fly off (with the letter delivered).
fn bird_leave(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        courier::send(json!({ "cmd": "leave" }));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app.emit_to("bird", "bird:leave", ());
}

/// A message from the courier helper (Linux).
#[cfg(target_os = "linux")]
fn courier_said(app: &AppHandle, msg: &serde_json::Value) {
    match msg["cmd"].as_str() {
        Some("ready") => bird_ready(app.clone(), app.state()),
        Some("clicked") => bird_clicked(app.clone(), app.state()),
        Some("shoo") => bird_shoo(app.state()),
        Some("log") => ui_log(
            msg["level"].as_str().unwrap_or_default().to_string(),
            msg["msg"].as_str().unwrap_or_default().to_string(),
        ),
        _ => {}
    }
}

/// The courier helper has gone: the bird has flown off.
#[cfg(target_os = "linux")]
fn courier_gone(app: &AppHandle) {
    let state = app.state::<AppState>();
    *state.hitbox.lock().unwrap() = None;
    state.bird_ready.store(false, Ordering::SeqCst);
}

/// The overlay covers the screen but must let clicks through everywhere except the bird.
/// While the bird is visible, watch the cursor and only catch the mouse when it's over the bird.
#[cfg(not(target_os = "linux"))]
fn start_hover_poller(app: AppHandle) {
    if app.state::<AppState>().poller_running.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let mut catching = false;
        loop {
            tokio::time::sleep(Duration::from_millis(35)).await;
            let Some(bird) = app.get_webview_window("bird") else { break };
            if !bird.is_visible().unwrap_or(false) {
                break;
            }
            let state = app.state::<AppState>();
            let hitbox = *state.hitbox.lock().unwrap();
            let over = match (hitbox, app.cursor_position(), bird.outer_position(), bird.scale_factor()) {
                (Some((x, y, w, h)), Ok(cursor), Ok(origin), Ok(scale)) => {
                    let cx = (cursor.x - origin.x as f64) / scale;
                    let cy = (cursor.y - origin.y as f64) / scale;
                    cx >= x && cx <= x + w && cy >= y && cy <= y + h
                }
                _ => false,
            };
            if over != catching {
                catching = over;
                let _ = bird.set_ignore_cursor_events(!over);
                let _ = bird.emit("bird:hover", over);
            }
        }
        app.state::<AppState>().poller_running.store(false, Ordering::SeqCst);
    });
}

// ------------------------------------------------------------------------------------------
// Commands for the mail window
// ------------------------------------------------------------------------------------------

#[tauri::command]
fn app_state(app: AppHandle, state: State<'_, AppState>) -> serde_json::Value {
    let demo = is_demo(&app);
    let settings = store::load(&app);
    let locked = state.locked.load(Ordering::SeqCst);
    let storage_error = state.storage_error.lock().unwrap().clone();
    let signed_in = state.backend.lock().unwrap().is_some() || locked || storage_error.is_some();
    let from_bird = state.open_on_start.lock().unwrap().take();
    json!({
        "signedIn": signed_in,
        "locked": locked,
        "storageError": storage_error,
        "look": look(&app),
        "fromBird": from_bird.is_some(),
        "birdUid": from_bird.flatten(),
        "demo": demo,
        "online": state.online.load(Ordering::Relaxed),
        "email": if demo { Some("you@example.com".to_string()) } else { settings.email.clone() },
        "name": if demo { Some("You".to_string()) } else { settings.active().and_then(|a| a.name.clone()) },
        "accounts": accounts_json(&settings),
    })
}

fn accounts_json(s: &store::Settings) -> serde_json::Value {
    let active = s.email.clone().unwrap_or_default();
    s.accounts
        .iter()
        .map(|a| json!({ "email": a.email, "name": a.name, "active": a.email.eq_ignore_ascii_case(&active) }))
        .collect()
}

#[tauri::command]
async fn sign_in(app: AppHandle, email: String, name: String, password: String) -> Res<()> {
    let email = email.trim().to_string();
    let password: String = password.chars().filter(|c| !c.is_whitespace()).collect();
    if !email.contains('@') || !email.contains('.') {
        return Err("That doesn't look like an email address.".into());
    }
    if password.len() < 8 {
        return Err("Paste the 16-letter app password from your Google account.".into());
    }
    let account = Account { email, name: name.trim().to_string(), password };
    Gmail::verify(&account).await.map_err(|e| format!("{e:#}"))?;
    // Adding another account: put the open one away first (and forget its key).
    stop_backend_and_wait(&app).await;
    reset_session(&app);
    store::save_account(&app, &account).map_err(|e| format!("{e:#}"))?;
    let r = start_gmail(&app, account);
    start_others(&app);
    refresh_tray(&app);
    r
}

#[tauri::command]
async fn switch_account(app: AppHandle, email: String) -> Res<()> {
    switch_to(&app, &email).await
}

#[tauri::command]
fn begin_demo(app: AppHandle) {
    start_demo(&app);
}

/// Signs out of the open account; another of yours, if any, opens in its place.
#[tauri::command]
async fn sign_out(app: AppHandle) {
    let settings = store::load(&app);
    let email = settings.email;
    stop_backend_and_wait(&app).await;
    reset_session(&app);
    if let Some(next) = store::clear_account(&app).and_then(|e| store::load_account_for(&app, &e)) {
        let _ = start_gmail(&app, next);
    }
    start_others(&app);
    refresh_tray(&app);
    // Signing out takes your mail off this computer too, unless you keep it in a folder of
    // your own choosing (say on an external drive): that copy is yours to keep or carry.
    if settings.mail_root.is_none() {
        if let Some(dir) = email.and_then(|e| mail_dir(&app, &e)) {
            remove_dir_soon(dir);
        }
    }
}

/// Deletes a mail copy once the copy worker has let go of its files.
fn remove_dir_soon(dir: PathBuf) {
    tauri::async_runtime::spawn(async move {
        for _ in 0..40 {
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        diag!("could not remove the old mail copy");
    });
}

// ------------------------------------------------------------------------------------------
// Settings
// ------------------------------------------------------------------------------------------

#[tauri::command]
fn get_settings(app: AppHandle, state: State<'_, AppState>) -> serde_json::Value {
    let settings = store::load(&app);
    let backend = state.backend.lock().unwrap().clone();
    let storage = match &backend {
        Some(Backend::Gmail(m, _)) => Some(m.progress()),
        _ => None,
    };
    let folder = settings.email.as_deref().and_then(|e| mail_dir(&app, e)).map(|d| d.to_string_lossy().to_string());
    let lock_dir = settings.email.as_deref().and_then(|e| mail_dir(&app, e));
    json!({
        "look": look(&app),
        "courier": settings.courier.clone().unwrap_or_else(|| "robin".into()),
        "flyFrom": settings.fly_from.clone().unwrap_or_else(|| "left".into()),
        "perch": settings.perch.clone().unwrap_or_else(|| "right".into()),
        "lockSet": lock_dir.is_some_and(|d| vault::is_locked(&d)),
        "lockAfter": settings.lock_after.unwrap_or(15),
        "lockOnStart": settings.lock_on_start.unwrap_or(true),
        "lockOnMinimize": settings.lock_on_minimize.unwrap_or(false),
        "lockOnHide": settings.lock_on_hide.unwrap_or(false),
        "customFolder": settings.mail_root.is_some(),
        "sealed": matches!(&backend, Some(Backend::Gmail(m, _)) if m.store.is_sealed()),
        "stripEmoji": settings.strip_emoji.unwrap_or(false),
        "hideSpamCount": settings.hide_spam_count.unwrap_or(false),
        "sounds": settings.sounds.unwrap_or(true),
        "demo": matches!(backend, Some(Backend::Demo(_))),
        "email": settings.email,
        "name": settings.active().and_then(|a| a.name.clone()),
        "keepDays": settings.email.as_deref().and_then(|e| settings.keep_days_for(e)).unwrap_or(DEFAULT_KEEP_DAYS),
        "chirp": settings.email.as_deref().map_or(true, |e| settings.chirp_for(e)),
        "accounts": accounts_json(&settings),
        "autostart": app.autolaunch().is_enabled().unwrap_or(false),
        "storage": storage,
        "folder": folder,
    })
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsPatch {
    name: Option<String>,
    keep_days: Option<u32>,
    chirp: Option<bool>,
    autostart: Option<bool>,
    theme: Option<String>,
    rounded: Option<bool>,
    courier: Option<String>,
    fly_from: Option<String>,
    perch: Option<String>,
    lock_after: Option<u32>,
    lock_on_start: Option<bool>,
    lock_on_minimize: Option<bool>,
    lock_on_hide: Option<bool>,
    strip_emoji: Option<bool>,
    hide_spam_count: Option<bool>,
    sounds: Option<bool>,
}

#[tauri::command]
fn update_settings(app: AppHandle, state: State<'_, AppState>, patch: SettingsPatch) -> Res<()> {
    if let Some(on) = patch.autostart {
        let al = app.autolaunch();
        if on { al.enable() } else { al.disable() }.map_err(err)?;
        store::update(&app, |s| s.autostart_off = Some(!on));
    }
    store::update(&app, |s| {
        // These belong to the open account alone.
        if let Some(a) = s.active_mut() {
            if let Some(name) = &patch.name {
                a.name = Some(name.trim().to_string());
            }
            if let Some(days) = patch.keep_days {
                a.keep_days = Some(days);
            }
            if let Some(on) = patch.chirp {
                a.chirp = Some(on);
            }
        }
        let pick = |v: &Option<String>, allowed: &[&str]| v.as_ref().filter(|x| allowed.contains(&x.as_str())).cloned();
        if let Some(t) = pick(&patch.theme, &["cafe", "rustic", "fantasy"]) {
            s.theme = Some(t);
        }
        if let Some(c) = pick(&patch.courier, &["robin", "eagle", "dragon", "none"]) {
            s.courier = Some(c);
        }
        if patch.courier.as_deref() == Some("none") {
            // send away a bird that's already waiting, and forget what it carried
            state.pending.lock().unwrap().clear();
            close_bird(&app);
        }
        if let Some(f) = pick(&patch.fly_from, &["left", "right"]) {
            s.fly_from = Some(f);
        }
        if let Some(p) = pick(&patch.perch, &["left", "right"]) {
            s.perch = Some(p);
        }
        if let Some(r) = patch.rounded {
            s.rounded = Some(r);
        }
        if let Some(m) = patch.lock_after {
            s.lock_after = Some(m);
        }
        if let Some(on) = patch.lock_on_start {
            s.lock_on_start = Some(on);
        }
        if let Some(on) = patch.lock_on_minimize {
            s.lock_on_minimize = Some(on);
        }
        if let Some(on) = patch.lock_on_hide {
            s.lock_on_hide = Some(on);
        }
        if let Some(e) = patch.strip_emoji {
            s.strip_emoji = Some(e);
        }
        if let Some(h) = patch.hide_spam_count {
            s.hide_spam_count = Some(h);
        }
        if let Some(on) = patch.sounds {
            s.sounds = Some(on);
        }
    });
    if patch.theme.is_some() || patch.rounded.is_some() {
        apply_look(&app);
    }
    if patch.lock_on_start.is_some() {
        sync_remembered_key(&app);
    }
    if let Some(Backend::Gmail(m, _)) = state.backend.lock().unwrap().clone() {
        if let Some(name) = &patch.name {
            m.gmail.set_name(name.trim());
        }
        if let Some(days) = patch.keep_days {
            m.keep_days.store(days, Ordering::Relaxed);
            m.request_sync(&[]); // download more, or trim, right away
        }
    }
    refresh_tray(&app);
    Ok(())
}

/// A new app password (say the old one was revoked in Google's settings).
#[tauri::command]
async fn change_password(app: AppHandle, password: String) -> Res<()> {
    let mut account = store::load_account(&app).ok_or("Not signed in.")?;
    let password: String = password.chars().filter(|c| !c.is_whitespace()).collect();
    if password.len() < 8 {
        return Err("Paste the 16-letter app password from your Google account.".into());
    }
    account.password = password;
    Gmail::verify(&account).await.map_err(|e| format!("{e:#}"))?;
    store::save_account(&app, &account).map_err(|e| format!("{e:#}"))?;
    start_gmail(&app, account)
}

/// How many saved letters a keep period of `days` would clear from this computer.
#[tauri::command]
fn letters_beyond(state: State<'_, AppState>, days: u32) -> Res<serde_json::Value> {
    let (count, bytes) = match backend(&state)? {
        Backend::Gmail(m, _) => m.store.count_prunable(mailbox::cutoff(days)).map_err(|e| format!("{e:#}"))?,
        Backend::Demo(_) => (0, 0),
    };
    Ok(json!({ "count": count, "bytes": bytes }))
}

/// Throws the copy away and starts it again from Gmail.
#[tauri::command]
async fn reset_local_copy(app: AppHandle) -> Res<()> {
    let account = store::load_account(&app).ok_or("Not signed in.")?;
    let dir = mail_dir(&app, &account.email).ok_or("No mail folder.")?;
    stop_backend(&app);
    for _ in 0..40 {
        if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    diag!("mail copy reset");
    start_gmail(&app, account)
}

// ------------------------------------------------------------------------------------------
// The look: theme, rounded corners, and the matching app icon
// ------------------------------------------------------------------------------------------

fn theme(app: &AppHandle) -> String {
    store::load(app).theme.filter(|t| t == "rustic" || t == "fantasy").unwrap_or_else(|| "cafe".into())
}

fn look(app: &AppHandle) -> serde_json::Value {
    let s = store::load(app);
    json!({
        "theme": theme(app),
        "rounded": s.rounded.unwrap_or(true),
        "courier": s.courier.unwrap_or_else(|| "robin".into()),
        "stripEmoji": s.strip_emoji.unwrap_or(false),
        "hideSpamCount": s.hide_spam_count.unwrap_or(false),
        "sounds": s.sounds.unwrap_or(true),
        "flyFrom": s.fly_from.clone().unwrap_or_else(|| "left".into()),
    })
}

fn theme_icon(theme: &str) -> Option<Image<'static>> {
    let bytes: &'static [u8] = match theme {
        "rustic" => include_bytes!("../icons/theme-rustic.png"),
        "fantasy" => include_bytes!("../icons/theme-fantasy.png"),
        _ => include_bytes!("../icons/theme-cafe.png"),
    };
    Image::from_bytes(bytes).ok()
}

/// Square or rounded window corners (Windows 11 rounds undecorated windows by default).
#[cfg(windows)]
fn set_window_corners(w: &WebviewWindow, _rounded: bool) {
    // The page draws the envelope (and its corners) on a see-through window, so Windows
    // must neither clip the corners nor draw its own border around the rectangle.
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
    if let Ok(hwnd) = w.hwnd() {
        let pref: i32 = DWMWCP_DONOTROUND;
        unsafe {
            DwmSetWindowAttribute(hwnd.0 as _, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &pref as *const i32 as *const _, 4);
            DwmSetWindowAttribute(hwnd.0 as _, DWMWA_BORDER_COLOR as u32, &DWMWA_COLOR_NONE as *const u32 as *const _, 4);
        }
    }
}
#[cfg(not(windows))]
fn set_window_corners(_: &WebviewWindow, _: bool) {}

/// Puts the chosen theme's icon on the window and tray, and the chosen corners on the window.
fn apply_look(app: &AppHandle) {
    let t = theme(app);
    let icon = theme_icon(&t);
    if let Some(w) = main_window(app) {
        if let Some(i) = icon.clone() {
            let _ = w.set_icon(i);
        }
        set_window_corners(&w, store::load(app).rounded.unwrap_or(true));
    }
    #[cfg(target_os = "linux")]
    {
        let _ = icon;
        tray_linux::refresh();
    }
    #[cfg(not(target_os = "linux"))]
    if let (Some(tray), Some(i)) = (app.tray_by_id("main"), icon) {
        let _ = tray.set_icon(Some(i));
    }
}

// ------------------------------------------------------------------------------------------
// The lock
// ------------------------------------------------------------------------------------------

fn account_dir(app: &AppHandle) -> Res<PathBuf> {
    let email = store::load(app).email.ok_or("Not signed in.")?;
    mail_dir(app, &email).ok_or_else(|| "No mail folder.".to_string())
}

/// Argon2 takes a moment on purpose; keep it off the async workers.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(err)?.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn unlock(app: AppHandle, password: String) -> Res<()> {
    let dir = account_dir(&app)?;
    let key = blocking(move || vault::unlock(&dir, &password)).await?;
    let account = store::load_account(&app).ok_or("Not signed in.")?;
    *app.state::<AppState>().key.lock().unwrap() = Some(key);
    touch_activity(&app);
    diag!("mailbox unlocked");
    sync_remembered_key(&app);
    start_gmail(&app, account)
}

#[tauri::command]
async fn lock_now(app: AppHandle) {
    lock_mailbox(&app).await;
}

/// Turns the lock on: seals the copy already on this computer with a new password.
#[tauri::command]
async fn set_lock(app: AppHandle, password: String) -> Res<()> {
    if password.chars().count() < 6 {
        return Err("Pick a password of at least 6 characters.".into());
    }
    let dir = account_dir(&app)?;
    if vault::is_locked(&dir) {
        return Err("The mailbox already has a password.".into());
    }
    let account = store::load_account(&app).ok_or("Not signed in.")?;
    stop_backend_and_wait(&app).await;
    let d = dir.clone();
    let key = blocking(move || {
        std::fs::create_dir_all(&d)?;
        // Seal what's here first; write the lock last, so an interrupted run leaves a plain copy.
        let key = vault::create(&d.join(".new-lock"), &password)?;
        LocalStore::rekey(&d, None, Some(&key))?;
        std::fs::rename(d.join(".new-lock").join(vault::LOCK_FILE), d.join(vault::LOCK_FILE))?;
        let _ = std::fs::remove_dir(d.join(".new-lock"));
        Ok(key)
    })
    .await;
    let key = match key {
        Ok(k) => k,
        Err(e) => {
            let _ = start_gmail(&app, account);
            return Err(e);
        }
    };
    *app.state::<AppState>().key.lock().unwrap() = Some(key);
    touch_activity(&app);
    diag!("mailbox lock set");
    sync_remembered_key(&app);
    start_gmail(&app, account)
}

#[tauri::command]
async fn change_lock(app: AppHandle, old: String, new: String) -> Res<()> {
    if new.chars().count() < 6 {
        return Err("Pick a password of at least 6 characters.".into());
    }
    let dir = account_dir(&app)?;
    blocking(move || vault::change_password(&dir, &old, &new)).await
}

/// Takes the lock off: unseals the copy back to plain files.
#[tauri::command]
async fn remove_lock(app: AppHandle, password: String) -> Res<()> {
    let dir = account_dir(&app)?;
    let d = dir.clone();
    let key = blocking(move || vault::unlock(&d, &password)).await?;
    let account = store::load_account(&app).ok_or("Not signed in.")?;
    stop_backend_and_wait(&app).await;
    let d = dir.clone();
    let k = key.clone();
    let result = blocking(move || {
        LocalStore::rekey(&d, Some(&k), None)?;
        std::fs::remove_file(d.join(vault::LOCK_FILE))?;
        Ok(())
    })
    .await;
    let state = app.state::<AppState>();
    *state.key.lock().unwrap() = if result.is_ok() { None } else { Some(key) };
    state.locked.store(false, Ordering::SeqCst);
    if result.is_ok() {
        forget_key(&account.email);
    }
    let restarted = start_gmail(&app, account);
    result.and(restarted)
}

/// Forgot the password: throw this copy away (Gmail keeps the originals) and start afresh.
#[tauri::command]
async fn forget_locked_copy(app: AppHandle) -> Res<()> {
    let dir = account_dir(&app)?;
    let account = store::load_account(&app).ok_or("Not signed in.")?;
    stop_backend_and_wait(&app).await;
    for _ in 0..40 {
        if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let state = app.state::<AppState>();
    *state.key.lock().unwrap() = None;
    state.locked.store(false, Ordering::SeqCst);
    forget_key(&account.email);
    diag!("locked copy discarded");
    start_gmail(&app, account)
}

fn touch_activity(app: &AppHandle) {
    *app.state::<AppState>().last_activity.lock().unwrap() = Some(Instant::now());
}

/// The window says you're still here (sent at most every half minute while you use it).
#[tauri::command]
fn activity(app: AppHandle) {
    touch_activity(&app);
}

/// Locks the mailbox after the chosen minutes without use (whether the window is open or not).
fn start_auto_lock(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let minutes = store::load(&app).lock_after.unwrap_or(15);
            if minutes == 0 {
                continue;
            }
            let state = app.state::<AppState>();
            if state.key.lock().unwrap().is_none() {
                continue;
            }
            let idle = state.last_activity.lock().unwrap().map(|t| t.elapsed()).unwrap_or_default();
            if idle >= Duration::from_secs(minutes as u64 * 60) {
                lock_mailbox(&app).await;
            }
        }
    });
}

// ------------------------------------------------------------------------------------------
// Where the copy is kept
// ------------------------------------------------------------------------------------------

async fn pick_folder(app: &AppHandle, title: &str) -> Res<Option<PathBuf>> {
    let dialog = app.dialog().file().set_title(title);
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder()).await.map_err(err)?;
    Ok(picked.and_then(|f| f.into_path().ok()))
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn restart_after_move(app: &AppHandle) -> Res<()> {
    match store::load_account(app) {
        Some(account) => start_gmail(app, account),
        None => Ok(()),
    }
}

/// Moves the copy (letters, index and lock) to a folder you choose, such as an external drive.
/// If that folder already holds this mailbox's letters (say, a drive from another computer), it
/// switches to those instead.
#[tauri::command]
async fn move_mail_folder(app: AppHandle) -> Res<Option<String>> {
    // Letters go straight into the folder you pick (in a folder named after the address, so
    // several accounts can share it).
    let Some(root) = pick_folder(&app, "Where should your letters be kept?").await? else { return Ok(None) };
    move_copy_to(&app, root).await.map(Some)
}

/// Moves the copy back to the app's own folder on this PC.
#[tauri::command]
async fn move_mail_home(app: AppHandle) -> Res<String> {
    let root = default_mail_root(&app).ok_or("No folder for the mail copy.")?;
    move_copy_to(&app, root).await
}

async fn move_copy_to(app: &AppHandle, root: PathBuf) -> Res<String> {
    let app = app.clone();
    let email = store::load(&app).email.ok_or("Not signed in.")?;
    let old = mail_dir(&app, &email).ok_or("No mail folder.")?;
    let new = root.join(safe_name(&email));
    let shown = root.to_string_lossy().to_string();
    if new == old {
        return Ok(format!("Your letters are already kept in {shown}"));
    }
    let is_default = default_mail_root(&app).is_some_and(|d| d == root);
    if local::has_copy(&new) {
        // Letters for this address are already there: use them (the copy here stays where it was).
        stop_backend_and_wait(&app).await;
        store::update(&app, |s| s.mail_root = if is_default { None } else { Some(shown.clone()) });
        *app.state::<AppState>().key.lock().unwrap() = None;
        diag!("switched to the mail copy already in the chosen folder");
        let _ = restart_after_move(&app);
        return Ok(format!("Found your letters already in {shown}, so they're used from there now"));
    }
    stop_backend_and_wait(&app).await;
    let (o, n) = (old.clone(), new.clone());
    let moved = blocking(move || {
        if o.exists() {
            // A rename is instant on the same drive; across drives, copy then remove.
            if std::fs::rename(&o, &n).is_err() {
                copy_dir(&o, &n)?;
                std::fs::remove_dir_all(&o)?;
            }
            // Leave no empty folder behind (remove_dir only removes an empty one).
            if let Some(old_root) = o.parent() {
                let _ = std::fs::remove_dir(old_root);
            }
        } else {
            std::fs::create_dir_all(&n)?;
        }
        Ok(())
    })
    .await;
    if let Err(e) = moved {
        let _ = restart_after_move(&app);
        return Err(format!("Could not move the letters: {e}"));
    }
    store::update(&app, |s| s.mail_root = if is_default { None } else { Some(shown.clone()) });
    diag!("mail copy moved");
    let _ = restart_after_move(&app);
    Ok(format!("Your letters now live in {shown}"))
}

// ------------------------------------------------------------------------------------------
// Backups: the whole copy in one .zip file
// ------------------------------------------------------------------------------------------

const BACKUP_MANIFEST: &str = "my-mailbox-backup.json";

fn zip_dir(dir: &std::path::Path, prefix: &str, zip: &mut zip::ZipWriter<std::fs::File>) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            zip_dir(&entry.path(), &name, zip)?;
        } else {
            let len = entry.metadata()?.len();
            // Sealed letters don't squeeze; plain ones do.
            let method = if name.ends_with(".eml") || name.ends_with(".db") { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
            let opts = zip::write::SimpleFileOptions::default().compression_method(method).large_file(len > u32::MAX as u64);
            zip.start_file(name, opts)?;
            std::io::copy(&mut std::fs::File::open(entry.path())?, zip)?;
        }
    }
    Ok(())
}

/// Saves the whole copy of the open mailbox (letters, index and password lock) as one file.
#[tauri::command]
async fn export_backup(app: AppHandle) -> Res<Option<String>> {
    let email = store::load(&app).email.ok_or("Not signed in.")?;
    let dir = mail_dir(&app, &email).ok_or("No mail folder.")?;
    if !local::has_copy(&dir) {
        return Err("There are no letters on this computer to back up yet.".into());
    }
    let file_name = format!("My Mailbox backup - {} - {}.zip", safe_name(&email), chrono::Local::now().format("%Y-%m-%d"));
    let mut dialog = app.dialog().file().set_title("Save the backup").set_file_name(&file_name).add_filter("My Mailbox backup", &["zip"]);
    if let Ok(docs) = app.path().document_dir() {
        dialog = dialog.set_directory(docs);
    }
    let target = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file()).await.map_err(err)?;
    let Some(target) = target.and_then(|f| f.into_path().ok()) else { return Ok(None) };
    // Pause the copying so every file is whole and still while it's packed.
    stop_backend_and_wait(&app).await;
    let (t, d, address) = (target.clone(), dir.clone(), email.clone());
    let packed = blocking(move || {
        let part = t.with_extension("zip.part");
        let result = (|| -> anyhow::Result<()> {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&part)?);
            zip.start_file(BACKUP_MANIFEST, zip::write::SimpleFileOptions::default())?;
            let manifest = json!({ "address": address, "folder": safe_name(&address), "made": chrono::Local::now().to_rfc3339(), "app": "My Mailbox" });
            std::io::Write::write_all(&mut zip, manifest.to_string().as_bytes())?;
            zip_dir(&d, &safe_name(&address), &mut zip)?;
            zip.finish()?;
            std::fs::rename(&part, &t)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        result
    })
    .await;
    let _ = restart_after_move(&app);
    packed.map_err(|e| format!("Could not make the backup: {e}"))?;
    diag!("backup saved");
    let _ = tauri_plugin_opener::reveal_item_in_dir(&target);
    Ok(Some(target.to_string_lossy().to_string()))
}

fn read_manifest(path: &std::path::Path) -> Result<(String, String), String> {
    let bad = || "That file isn’t a My Mailbox backup.".to_string();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).map_err(err)?).map_err(|_| bad())?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(BACKUP_MANIFEST).map_err(|_| bad())?, &mut text).map_err(|_| bad())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| bad())?;
    let address = v["address"].as_str().ok_or_else(bad)?.to_string();
    let made = v["made"].as_str().unwrap_or("").to_string();
    Ok((address, made))
}

/// Lets you pick a backup file and says what's in it, before anything is changed.
#[tauri::command]
async fn pick_backup(app: AppHandle) -> Res<Option<serde_json::Value>> {
    let mut dialog = app.dialog().file().set_title("Choose a My Mailbox backup").add_filter("My Mailbox backup", &["zip"]);
    if let Ok(docs) = app.path().document_dir() {
        dialog = dialog.set_directory(docs);
    }
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_file()).await.map_err(err)?;
    let Some(path) = picked.and_then(|f| f.into_path().ok()) else { return Ok(None) };
    let (address, made) = read_manifest(&path)?;
    let settings = store::load(&app);
    let active = settings.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(&address));
    let known = settings.accounts.iter().any(|a| a.email.eq_ignore_ascii_case(&address));
    let exists = mail_dir(&app, &address).is_some_and(|d| local::has_copy(&d));
    Ok(Some(json!({ "path": path.to_string_lossy(), "address": address, "made": made, "active": active, "known": known, "exists": exists })))
}

/// Puts the letters from a backup in place of the copy on this computer.
#[tauri::command]
async fn import_backup(app: AppHandle, path: String) -> Res<String> {
    let path = PathBuf::from(path);
    let (address, _) = read_manifest(&path)?;
    let folder = safe_name(&address);
    let target = mail_dir(&app, &address).ok_or("No folder for the mail copy.")?;
    let active = store::load(&app).email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(&address));
    if active {
        stop_backend_and_wait(&app).await;
    }
    let (p, t, f) = (path.clone(), target.clone(), folder.clone());
    let restored = blocking(move || {
        let staging = t.with_extension("restoring");
        let _ = std::fs::remove_dir_all(&staging);
        let result = (|| -> anyhow::Result<()> {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(&p)?)?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i)?;
                // Only this mailbox's own files, and never anywhere outside its folder.
                let Some(rel) = entry.enclosed_name() else { continue };
                let Ok(inner) = rel.strip_prefix(&f) else { continue };
                let out = staging.join(inner);
                if entry.is_dir() {
                    std::fs::create_dir_all(&out)?;
                    continue;
                }
                if let Some(parent) = out.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::io::copy(&mut entry, &mut std::fs::File::create(&out)?)?;
            }
            if !local::has_copy(&staging) {
                anyhow::bail!("the backup has no letters in it");
            }
            // Swap it in; the old copy is only removed once the new one is in place.
            let old = t.with_extension("replaced");
            let _ = std::fs::remove_dir_all(&old);
            if t.exists() {
                std::fs::rename(&t, &old)?;
            }
            if let Err(e) = std::fs::rename(&staging, &t) {
                let _ = std::fs::rename(&old, &t);
                return Err(e.into());
            }
            let _ = std::fs::remove_dir_all(&old);
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result
    })
    .await;
    if active {
        // The backup may be sealed with a different password: ask for it afresh.
        *app.state::<AppState>().key.lock().unwrap() = None;
        let _ = restart_after_move(&app);
    }
    restored.map_err(|e| format!("Could not restore the backup: {e}"))?;
    diag!("backup restored");
    Ok(address)
}

/// Points the app at a copy that already exists, say on a drive brought from another computer.
#[tauri::command]
async fn use_mail_folder(app: AppHandle) -> Res<Option<serde_json::Value>> {
    let Some(picked) = pick_folder(&app, "Choose the folder that holds your letters").await? else { return Ok(None) };
    let email = store::load(&app).email;
    // Accept the "My Mailbox" folder, the address folder inside it, or the folder above.
    let mut candidates = vec![picked.clone(), picked.join("My Mailbox")];
    if let Some(parent) = picked.parent() {
        if local::has_copy(&picked) {
            candidates.insert(0, parent.to_path_buf());
        }
    }
    let found = candidates.into_iter().find_map(|root| {
        let copies: Vec<String> = std::fs::read_dir(&root)
            .ok()?
            .flatten()
            .filter(|e| local::has_copy(&e.path()))
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        let pick = match &email {
            Some(e) => copies.iter().find(|c| **c == safe_name(e)).cloned(),
            None => copies.first().cloned(),
        }?;
        Some((root, pick))
    });
    let Some((root, address)) = found else {
        return Err(match email {
            Some(e) => format!("There’s no copy of {e}’s mail in that folder."),
            None => "There’s no copy of a mailbox in that folder.".into(),
        });
    };
    stop_backend_and_wait(&app).await;
    let is_default = default_mail_root(&app).is_some_and(|d| d == root);
    store::update(&app, |s| s.mail_root = if is_default { None } else { Some(root.to_string_lossy().to_string()) });
    *app.state::<AppState>().key.lock().unwrap() = None;
    diag!("switched to a mail copy in another folder");
    let _ = restart_after_move(&app);
    Ok(Some(json!({ "folder": root.to_string_lossy(), "address": address })))
}

/// Back to the default folder (the copy there, if any, is used; a new one is made if not).
#[tauri::command]
async fn use_default_mail_folder(app: AppHandle) -> Res<()> {
    stop_backend_and_wait(&app).await;
    store::update(&app, |s| s.mail_root = None);
    *app.state::<AppState>().key.lock().unwrap() = None;
    restart_after_move(&app)
}

#[tauri::command]
async fn retry_storage(app: AppHandle) -> Res<()> {
    restart_after_move(&app)
}

// ------------------------------------------------------------------------------------------
// Looking at attachments inside the app
// ------------------------------------------------------------------------------------------

async fn attachment_of(state: &AppState, folder_id: &str, uid: u32, index: usize) -> Res<(String, Vec<u8>)> {
    match backend(state)? {
        Backend::Gmail(m, _) => m.attachment(folder_id, uid, index).await.map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => d.lock().unwrap().attachment(uid, index),
    }
}

/// The attachment's bytes, for pictures, PDFs, audio, video and text shown in the viewer.
#[tauri::command]
async fn attachment_bytes(state: State<'_, AppState>, folder_id: String, uid: u32, index: usize) -> Res<Response> {
    let (_, bytes) = attachment_of(&state, &folder_id, uid, index).await?;
    Ok(Response::new(bytes))
}

/// Word, Excel and PowerPoint files turned into a simple page.
#[tauri::command]
async fn attachment_html(state: State<'_, AppState>, folder_id: String, uid: u32, index: usize) -> Res<String> {
    let (name, bytes) = attachment_of(&state, &folder_id, uid, index).await?;
    blocking(move || preview::office_to_html(&name, &bytes)).await
}

/// The refresh button: ask Gmail about this folder (and the inbox) now, rather than waiting.
/// The page hears back through `mail:changed` (or `sync:progress` going offline).
#[tauri::command]
fn refresh(app: AppHandle, state: State<'_, AppState>, folder_id: String) {
    let backend = state.backend.lock().unwrap().clone();
    match backend {
        Some(Backend::Gmail(m, _)) => m.request_sync(&[folder_id.as_str(), "inbox"]),
        _ => {
            let _ = app.emit_to("main", "mail:changed", ());
        }
    }
}

#[tauri::command]
fn test_bird(app: AppHandle) {
    send_test_bird(&app);
}

#[tauri::command]
fn show_mail_folder(state: State<'_, AppState>) -> Res<()> {
    if let Some(Backend::Gmail(m, _)) = state.backend.lock().unwrap().clone() {
        tauri_plugin_opener::open_path(m.store.dir(), None::<&str>).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
async fn folders(state: State<'_, AppState>) -> Res<Vec<Folder>> {
    match backend(&state)? {
        Backend::Gmail(m, _) => m.folders().await.map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => Ok(d.lock().unwrap().folders()),
    }
}

#[tauri::command]
async fn list(state: State<'_, AppState>, folder_id: String, page: u32, query: String) -> Res<ListPage> {
    match backend(&state)? {
        Backend::Gmail(m, _) => m.list(&folder_id, page, &query).await.map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => Ok(d.lock().unwrap().list(&folder_id, &query)),
    }
}

#[tauri::command]
async fn open(state: State<'_, AppState>, folder_id: String, uid: u32) -> Res<Letter> {
    match backend(&state)? {
        Backend::Gmail(m, _) => m.open(&folder_id, uid).await.map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => d.lock().unwrap().open(&folder_id, uid),
    }
}

#[tauri::command]
async fn keep_letter(state: State<'_, AppState>, folder_id: String, uid: u32, on: bool) -> Res<()> {
    match backend(&state)? {
        Backend::Gmail(m, _) => m.keep(&folder_id, uid, on).await.map_err(|e| format!("{e:#}")),
        Backend::Demo(_) => Err("The demo post box isn't kept on this computer.".into()),
    }
}

/// Text on the Windows clipboard, for Paste in the right-click menu (reading it from the page
/// would make WebView2 ask permission every time).
#[tauri::command]
fn clipboard_text() -> Res<String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard};
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
        use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
        if IsClipboardFormatAvailable(CF_UNICODETEXT as u32) == 0 {
            return Ok(String::new());
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("The clipboard is busy; try again.".into());
        }
        let mut text = String::new();
        let h = GetClipboardData(CF_UNICODETEXT as u32);
        if !h.is_null() {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut len = 0;
                while *p.add(len) != 0 {
                    len += 1;
                }
                text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        Ok(text)
    }
    #[cfg(target_os = "linux")]
    {
        arboard::Clipboard::new().and_then(|mut c| c.get_text()).or_else(|_| Ok(String::new()))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Ok(String::new())
}

#[tauri::command]
async fn set_flag(state: State<'_, AppState>, folder_id: String, uid: u32, flag: String, on: bool) -> Res<()> {
    match backend(&state)? {
        Backend::Gmail(m, _) => m.set_flag(&folder_id, uid, &flag, on).map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => d.lock().unwrap().set_flag(uid, &flag, on),
    }
}

#[tauri::command]
async fn move_letter(state: State<'_, AppState>, folder_id: String, uid: u32, target: String) -> Res<()> {
    let target: &'static str = match target.as_str() {
        "archive" | "all" => "all",
        "trash" => "trash",
        "inbox" => "inbox",
        "spam" => "spam",
        _ => return Err("Unknown destination".into()),
    };
    match backend(&state)? {
        Backend::Gmail(m, _) => m.move_to(&folder_id, uid, target).map_err(|e| format!("{e:#}")),
        Backend::Demo(d) => d.lock().unwrap().move_to(uid, target),
    }
}

#[tauri::command]
async fn send_letter(state: State<'_, AppState>, draft: Draft) -> Res<()> {
    let attachments: Vec<PathBuf> = {
        let picked = state.picked.lock().unwrap();
        draft.attachments.iter().map(PathBuf::from).filter(|p| picked.contains(p)).collect()
    };
    match backend(&state)? {
        Backend::Gmail(m, _) => {
            let started = std::time::Instant::now();
            let result = m.gmail.send(draft, attachments).await.map_err(|e| format!("{e:#}"));
            if result.is_ok() {
                m.request_sync(&["sent", "inbox"]);
            }
            diag!("smtp send {} in {}ms", if result.is_ok() { "ok" } else { "failed" }, started.elapsed().as_millis());
            result
        }
        Backend::Demo(d) => {
            tokio::time::sleep(Duration::from_millis(700)).await;
            d.lock().unwrap().send(&draft.to, &draft.subject, &draft.text);
            Ok(())
        }
    }
}

#[tauri::command]
async fn pick_files(app: AppHandle, state: State<'_, AppState>) -> Res<Vec<serde_json::Value>> {
    let dialog = app.dialog().file().set_title("Enclose with your letter");
    let files = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_files())
        .await
        .map_err(err)?
        .unwrap_or_default();
    let mut out = Vec::new();
    let mut picked = state.picked.lock().unwrap();
    for f in files {
        let Ok(path) = f.into_path() else { continue };
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        out.push(json!({
            "path": path.to_string_lossy(),
            "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "size": size,
        }));
        picked.insert(path);
    }
    Ok(out)
}

#[tauri::command]
async fn save_attachment(app: AppHandle, state: State<'_, AppState>, folder_id: String, uid: u32, index: usize) -> Res<bool> {
    let (name, bytes) = match backend(&state)? {
        Backend::Gmail(m, _) => m.attachment(&folder_id, uid, index).await.map_err(|e| format!("{e:#}"))?,
        Backend::Demo(d) => d.lock().unwrap().attachment(uid, index)?,
    };
    let safe: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let mut dialog = app.dialog().file().set_file_name(&safe);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let target = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file()).await.map_err(err)?;
    let Some(target) = target.and_then(|f| f.into_path().ok()) else { return Ok(false) };
    std::fs::write(&target, bytes).map_err(err)?;
    let _ = tauri_plugin_opener::reveal_item_in_dir(&target);
    Ok(true)
}

#[tauri::command]
fn ui_log(level: String, msg: String) {
    diag!("page {level}: {}", msg.chars().take(300).collect::<String>());
}

#[tauri::command]
fn open_link(url: String) -> Res<()> {
    if url.starts_with("https://") || url.starts_with("http://") {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(err)
    } else {
        Err("Only web links can be opened.".into())
    }
}

// ------------------------------------------------------------------------------------------
// Commands for the bird overlay
// ------------------------------------------------------------------------------------------

#[tauri::command]
fn bird_hitbox(state: State<'_, AppState>, rect: Option<(f64, f64, f64, f64)>) {
    *state.hitbox.lock().unwrap() = rect;
}

#[tauri::command]
fn bird_clicked(app: AppHandle, state: State<'_, AppState>) {
    let letters: Vec<Summary> = state.pending.lock().unwrap().drain(..).collect();
    let uid = if letters.len() == 1 && letters[0].uid != 0 { Some(letters[0].uid) } else { None };
    // The letters came to an account that isn't open: open that one first.
    let to = state.pending_from.lock().unwrap().take();
    let open = store::load(&app).email;
    if let Some(to) = to.filter(|t| open.as_deref().is_some_and(|o| !o.eq_ignore_ascii_case(t))) {
        tauri::async_runtime::spawn(async move {
            if let Err(e) = switch_to(&app, &to).await {
                diag!("could not switch: {e}");
            }
            open_from_bird(&app, uid);
        });
        return;
    }
    open_from_bird(&app, uid);
}

fn open_from_bird(app: &AppHandle, uid: Option<u32>) {
    if main_window(app).is_some() {
        show_main(app);
        let _ = app.emit_to("main", "mail:openFromBird", json!({ "uid": uid }));
    } else {
        *app.state::<AppState>().open_on_start.lock().unwrap() = Some(uid); // picked up by `app_state`
        show_main(app);
    }
}

#[tauri::command]
fn bird_ready(app: AppHandle, state: State<'_, AppState>) {
    state.bird_ready.store(true, Ordering::SeqCst);
    let while_away = state.while_away.load(Ordering::SeqCst);
    if state.pending.lock().unwrap().is_empty() {
        close_bird(&app);
    } else {
        deliver_bird(&app, while_away);
    }
}

#[tauri::command]
fn bird_shoo(state: State<'_, AppState>) {
    state.pending.lock().unwrap().clear();
}

#[tauri::command]
fn bird_gone(app: AppHandle, state: State<'_, AppState>) {
    *state.hitbox.lock().unwrap() = None;
    state.bird_ready.store(false, Ordering::SeqCst);
    if let Some(bird) = app.get_webview_window("bird") {
        let _ = bird.close(); // free the overlay's web view until the next letter
    }
}

// ------------------------------------------------------------------------------------------
// Tray
// ------------------------------------------------------------------------------------------

fn send_test_bird(app: &AppHandle) {
    let backend = app.state::<AppState>().backend.lock().unwrap().clone();
    match backend {
        Some(Backend::Demo(d)) => {
            let letter = d.lock().unwrap().deliver_test_letter();
            on_new_mail(app, None, vec![letter], false, true);
        }
        Some(Backend::Gmail(..)) => {
            let test = model::summary_from_header(0, b"From: My Mailbox <bird@localhost>\r\nSubject: Just checking my wings!\r\n\r\n", false, false, None);
            on_new_mail(app, None, vec![test], false, true);
        }
        None => {}
    }
}

/// One line of the tray menu (shared by Tauri's tray and the Linux one).
enum TrayEntry {
    Item { id: String, label: String, enabled: bool },
    Check { id: String, label: String, enabled: bool, checked: bool },
    Separator,
}

fn tray_entries(app: &AppHandle) -> Vec<TrayEntry> {
    let state = app.state::<AppState>();
    let signed_in = state.backend.lock().unwrap().is_some() || state.locked.load(Ordering::SeqCst);
    let can_lock = state.key.lock().unwrap().is_some();
    let settings = store::load(app);
    let chirp = settings.email.as_deref().map_or(true, |e| settings.chirp_for(e));
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    let item = |id: &str, label: &str, enabled: bool| TrayEntry::Item { id: id.into(), label: label.into(), enabled };
    let check = |id: &str, label: &str, checked: bool| TrayEntry::Check { id: id.into(), label: label.into(), enabled: true, checked };
    let mut entries = vec![item("open", "Open My Mailbox", true)];
    // With several accounts, any of them can be opened from here.
    if settings.accounts.len() > 1 {
        let active = settings.email.clone().unwrap_or_default();
        for a in &settings.accounts {
            let on = a.email.eq_ignore_ascii_case(&active);
            entries.push(TrayEntry::Check { id: format!("acct:{}", a.email), label: a.email.clone(), enabled: !on, checked: on });
        }
        entries.push(TrayEntry::Separator);
    }
    entries.extend([
        item("test", "Send a test bird", signed_in),
        item("lock", "Lock the mailbox", can_lock),
        TrayEntry::Separator,
        check("chirp", "Chirp when mail arrives", chirp),
        check("autostart", if cfg!(windows) { "Start with Windows" } else { "Start when I log in" }, autostart),
        TrayEntry::Separator,
        item("quit", "Quit", true),
    ]);
    entries
}

fn tray_tooltip(app: &AppHandle) -> &'static str {
    if is_demo(app) { "My Mailbox (demo)" } else if is_locked(app) { "My Mailbox (locked)" } else { "My Mailbox" }
}

#[cfg(not(target_os = "linux"))]
fn build_tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    for entry in tray_entries(app) {
        match entry {
            TrayEntry::Item { id, label, enabled } => menu.append(&MenuItem::with_id(app, id, label, enabled, None::<&str>)?)?,
            TrayEntry::Check { id, label, enabled, checked } => {
                menu.append(&CheckMenuItem::with_id(app, id, label, enabled, checked, None::<&str>)?)?
            }
            TrayEntry::Separator => menu.append(&PredefinedMenuItem::separator(app)?)?,
        }
    }
    Ok(menu)
}

fn refresh_tray(app: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        tray_linux::refresh();
    }
    #[cfg(not(target_os = "linux"))]
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
        let _ = tray.set_tooltip(Some(tray_tooltip(app)));
    }
}

/// A tray menu choice.
fn tray_action(app: &AppHandle, id: &str) {
    match id {
        "open" => show_main(app),
        "test" => send_test_bird(app),
        "lock" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { lock_mailbox(&app).await });
        }
        "chirp" => {
            store::update(app, |s| {
                let on = !s.email.as_deref().map_or(true, |e| s.chirp_for(e));
                match s.active_mut() {
                    Some(a) => a.chirp = Some(on),
                    None => s.chirp = Some(on),
                }
            });
            refresh_tray(app);
        }
        id if id.starts_with("acct:") => {
            let (app, email) = (app.clone(), id["acct:".len()..].to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = switch_to(&app, &email).await {
                    diag!("could not switch: {e}");
                }
                show_main(&app);
            });
        }
        "autostart" => {
            let al = app.autolaunch();
            let on = !al.is_enabled().unwrap_or(false);
            let _ = if on { al.enable() } else { al.disable() };
            store::update(app, |s| s.autostart_off = Some(!on));
            refresh_tray(app);
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

#[cfg(target_os = "linux")]
fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    tray_linux::create(app);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("My Mailbox")
        .menu(&build_tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| tray_action(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = theme_icon(&theme(app)).or_else(|| app.default_window_icon().cloned()) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

// ------------------------------------------------------------------------------------------
// Windows
// ------------------------------------------------------------------------------------------

/// Only the app's own pages may load in its windows; every other link opens in the browser.
fn is_app_url(url: &tauri::Url) -> bool {
    let host = url.host_str().unwrap_or("");
    matches!(url.scheme(), "tauri" | "about" | "data")
        || host == "tauri.localhost"
        // `tauri dev` serves the pages from a local dev server
        || (cfg!(debug_assertions) && matches!(host, "localhost" | "127.0.0.1"))
}

/// Both windows share one WebView2 environment, so they must use identical browser args.
/// Keeps WebView2's defaults and lets the bird chirp without a click first.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

/// Puts a rebuilt mail window back where it was, at the size it was, if that spot is
/// still on one of the screens (a monitor may have been unplugged since).
fn restore_window_place(window: &WebviewWindow, place: Option<store::WindowPlace>) {
    let Some(p) = place else { return };
    let on_screen = window.available_monitors().unwrap_or_default().iter().any(|m| {
        let (pos, size) = (m.position(), m.size());
        // the title bar's middle must be on this screen, so the window can be grabbed
        let (cx, cy) = (p.x + p.width as i32 / 2, p.y + 20);
        cx >= pos.x && cx < pos.x + size.width as i32 && cy >= pos.y && cy < pos.y + size.height as i32
    });
    if !on_screen || p.width < 200 || p.height < 200 {
        return;
    }
    let _ = window.set_size(PhysicalSize::new(p.width, p.height));
    let _ = window.set_position(PhysicalPosition::new(p.x, p.y));
    if p.maximized {
        let _ = window.maximize();
    }
}

/// Moves and resizes come in bursts while dragging: save the place once it has settled.
fn note_window_place(app: &AppHandle, window: &WebviewWindow) {
    let moves = app.state::<AppState>().place_moves.fetch_add(1, Ordering::SeqCst) + 1;
    let (app, window) = (app.clone(), window.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(700)).await;
        if app.state::<AppState>().place_moves.load(Ordering::SeqCst) == moves {
            save_window_place(&app, &window);
        }
    });
}

fn save_window_place(app: &AppHandle, window: &WebviewWindow) {
    if window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(false) {
        return;
    }
    let prev = store::load(app).window;
    let maximized = window.is_maximized().unwrap_or(false);
    let place = match (maximized, prev) {
        // Maximized: remember that, but keep the last normal size for when it's restored.
        (true, Some(p)) => store::WindowPlace { maximized: true, ..p },
        _ => {
            let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size()) else { return };
            store::WindowPlace { x: pos.x, y: pos.y, width: size.width, height: size.height, maximized }
        }
    };
    if prev != Some(place) {
        store::update(app, |s| s.window = Some(place));
    }
}

fn build_main(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("My Mailbox")
        .inner_size(1320.0, 840.0)
        .min_inner_size(980.0, 620.0)
        .decorations(false)
        // The window is drawn as an envelope (see the page), so it's see-through around it
        // and casts its own shadow.
        .transparent(true)
        .shadow(false)
        .visible(false)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .additional_browser_args(BROWSER_ARGS)
        .on_navigation(is_app_url)
        .on_new_window(|url, _| {
            if matches!(url.scheme(), "http" | "https") {
                let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    // Linux on X11 (an X11 session, or GDK_BACKEND=x11): WebKit eases every scroll into place,
    // which there reads as the page lagging behind your fingers. Scroll straight there instead.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_none() || std::env::var("GDK_BACKEND").is_ok_and(|b| b == "x11") {
        let _ = main.with_webview(|wv| {
            use webkit2gtk::{SettingsExt, WebViewExt};
            if let Some(settings) = WebViewExt::settings(&wv.inner()) {
                settings.set_enable_smooth_scrolling(false);
            }
        });
    }
    if let Some(icon) = theme_icon(&theme(app)) {
        let _ = main.set_icon(icon);
    }
    restore_window_place(&main, store::load(app).window);
    set_window_corners(&main, store::load(app).rounded.unwrap_or(true));
    let handle = app.clone();
    let window = main.clone();
    main.on_window_event(move |event| {
        let lock_if = |wanted: fn(&store::Settings) -> Option<bool>| {
            if wanted(&store::load(&handle)).unwrap_or(false) && handle.state::<AppState>().key.lock().unwrap().is_some() {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move { lock_mailbox(&h).await });
            }
        };
        match event {
            WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => lock_if(|s| s.lock_on_minimize),
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => note_window_place(&handle, &window),
            WindowEvent::CloseRequested { .. } => {
                save_window_place(&handle, &window);
                lock_if(|s| s.lock_on_hide)
            }
            _ => {}
        }
        if let WindowEvent::Focused(true) = event {
            touch_activity(&handle);
            // Opening the mailbox yourself counts as receiving the letters.
            let state = handle.state::<AppState>();
            let had = !state.pending.lock().unwrap().is_empty();
            if had {
                state.pending.lock().unwrap().clear();
                bird_leave(&handle);
            }
        }
    });
    Ok(main)
}

fn build_bird(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::new(app, "bird", WebviewUrl::App("bird.html".into()))
        .title("My Mailbox courier")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .resizable(false)
        .visible(false)
        .additional_browser_args(BROWSER_ARGS)
        .on_navigation(is_app_url);
    // Linux: the helper keeps its web data apart from the mail window's (two programs, one folder).
    #[cfg(target_os = "linux")]
    if let Ok(dir) = app.path().app_cache_dir() {
        builder = builder.data_directory(dir.join("courier"));
    }
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        builder = builder
            .position(area.position.x as f64 / scale, area.position.y as f64 / scale)
            .inner_size(area.size.width as f64 / scale, area.size.height as f64 / scale);
    }
    let bird = builder.build()?;
    // (Linux: the helper sets which parts catch the mouse once it's shown, see courier.rs.)
    #[cfg(not(target_os = "linux"))]
    let _ = bird.set_ignore_cursor_events(true);
    // Ubuntu's dock hides itself when an ordinary window overlaps it, and the courier's window
    // covers the whole screen. Marked as a notification, the dock pays it no mind.
    #[cfg(target_os = "linux")]
    if let Ok(w) = bird.gtk_window() {
        use gtk::prelude::GtkWindowExt;
        w.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
    }
    Ok(bird)
}

/// Bird Post was renamed My Mailbox (and its app id with it): bring the old settings and mail
/// copy along on first start.
fn migrate_from_bird_post(app: &AppHandle) {
    const OLD_ID: &str = "com.birdpost.mailbox";
    let pairs = [app.path().app_config_dir(), app.path().app_local_data_dir()];
    for new in pairs.into_iter().flatten() {
        let Some(old) = new.parent().map(|p| p.join(OLD_ID)) else { continue };
        if old.exists() && !new.join("settings.json").exists() && !new.join("mail").exists() {
            let _ = std::fs::create_dir_all(&new);
            for name in ["settings.json", "mail", "logs"] {
                let (from, to) = (old.join(name), new.join(name));
                if from.exists() && !to.exists() {
                    let _ = std::fs::rename(&from, &to);
                }
            }
        }
    }
}

/// Opens a document attachment in the app Windows uses for it. Only document, picture and
/// media types: never anything that could run as a program.
#[tauri::command]
async fn open_attachment(state: State<'_, AppState>, folder_id: String, uid: u32, index: usize) -> Res<()> {
    let (name, bytes) = attachment_of(&state, &folder_id, uid, index).await?;
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    const SAFE: &[&str] = &[
        "pdf", "doc", "docx", "odt", "rtf", "txt", "csv", "xls", "xlsx", "ods", "ppt", "pptx", "odp",
        "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "mp3", "wav", "m4a", "ogg", "mp4", "mov", "webm",
    ];
    if !SAFE.contains(&ext.as_str()) {
        return Err("For safety, only documents, pictures and media open straight from a letter. Save it first if you trust it.".into());
    }
    let safe: String = name.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let dir = std::env::temp_dir().join("My Mailbox attachments");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let path = dir.join(safe);
    std::fs::write(&path, bytes).map_err(err)?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(err)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let context = tauri::generate_context!();
    // Linux: the mail window runs natively (Wayland on Ubuntu), and the courier bird flies from
    // a helper copy of the program on X11 (see courier.rs). This is that helper.
    // (DMA-BUF rendering is left on: turning it off puts all drawing on the CPU, which made
    // scrolling crawl at 7 frames a second on an Intel laptop. If a graphics driver shows the
    // window blank, start it with WEBKIT_DISABLE_DMABUF_RENDERER=1.)
    #[cfg(target_os = "linux")]
    if args.iter().any(|a| a == "--courier") {
        courier::run_helper(context);
        return;
    }
    let start_hidden = args.iter().any(|a| a == "--hidden");
    let force_demo = args.iter().any(|a| a == "--demo");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .manage(AppState::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            migrate_from_bird_post(&handle);
            if let Ok(dir) = handle.path().app_log_dir() {
                diag::init(dir);
            }
            // The app lives in the tray and should always be there for the bird: start with
            // Windows unless you've said otherwise.
            // (Re-registered every start, so it always points at the installed copy.)
            if !cfg!(debug_assertions) && store::load(&handle).autostart_off != Some(true) {
                let _ = handle.autolaunch().enable();
            }
            // Start the mailbox before any page loads: creating a WebView2 window pumps
            // messages, so the first page can ask "am I signed in?" before setup finishes.
            if force_demo {
                start_demo(&handle);
            } else if let Some(account) = store::load_account(&handle) {
                let _ = start_gmail(&handle, account);
            }
            if !force_demo {
                start_others(&handle);
            }
            if !start_hidden {
                build_main(&handle)?.show()?;
            }
            create_tray(&handle)?;
            start_auto_lock(handle.clone());
            if force_demo {
                // Show off the bird a few seconds after the demo starts.
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    send_test_bird(&h);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_state, sign_in, begin_demo, sign_out, folders, list, open, set_flag, move_letter, keep_letter, clipboard_text,
            send_letter, pick_files, save_attachment, open_link, ui_log,
            get_settings, update_settings, change_password, reset_local_copy, show_mail_folder, test_bird, refresh,
            bird_hitbox, bird_clicked, bird_ready, bird_shoo, bird_gone,
            unlock, lock_now, set_lock, change_lock, remove_lock, forget_locked_copy, activity,
            move_mail_folder, move_mail_home, use_mail_folder, use_default_mail_folder, retry_storage,
            export_backup, pick_backup, import_backup, letters_beyond,
            attachment_bytes, attachment_html, open_attachment, switch_account
        ])
        .build(context)
        .expect("error while starting My Mailbox")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { api, code, .. } => {
                // Closing windows shouldn't quit; only "Quit" in the tray (which passes a code) does.
                if code.is_none() {
                    api.prevent_exit();
                }
            }
            tauri::RunEvent::Exit => {
                // Leaving: make sure the sealed index on disk has everything.
                if let Some(Backend::Gmail(m, _)) = app.state::<AppState>().backend.lock().unwrap().clone() {
                    let _ = m.store.persist();
                }
            }
            _ => {}
        });
}
