// Hide the console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod demo;
mod diag;
mod gmail;
mod local;
mod mailbox;
mod model;
mod store;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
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
    poller_running: AtomicBool,
    /// The bird page has loaded and is listening.
    bird_ready: AtomicBool,
    bird_building: AtomicBool,
    while_away: AtomicBool,
    /// Set when the bird is clicked before the mail window exists: (uid to open).
    open_on_start: Mutex<Option<Option<u32>>>,
    main_building: AtomicBool,
    online: AtomicBool,
    /// Only files the user picked in the file dialog may be attached.
    picked: Mutex<HashSet<PathBuf>>,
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

fn stop_backend(app: &AppHandle) {
    let old = app.state::<AppState>().backend.lock().unwrap().take();
    if let Some(Backend::Gmail(m, stop)) = old {
        let _ = stop.send(true);
        tauri::async_runtime::spawn(async move { m.gmail.logout().await });
    }
}

/// Where this account's copy of the mailbox lives: %LOCALAPPDATA%\com.birdpost.mailbox\mail\<address>.
fn mail_dir(app: &AppHandle, email: &str) -> Option<PathBuf> {
    let safe: String = email.chars().map(|c| if c.is_ascii_alphanumeric() || "@._-+".contains(c) { c } else { '_' }).collect();
    app.path().app_local_data_dir().ok().map(|d| d.join("mail").join(safe))
}

const DEFAULT_KEEP_DAYS: u32 = 365;

fn keep_days(app: &AppHandle) -> u32 {
    store::load(app).keep_days.unwrap_or(DEFAULT_KEEP_DAYS)
}

fn start_gmail(app: &AppHandle, account: Account) -> Res<()> {
    stop_backend(app);
    let dir = mail_dir(app, &account.email).ok_or("No folder for the mail copy.")?;
    let local = Arc::new(LocalStore::open(dir).map_err(|e| {
        diag!("could not open the mail copy: {e:#}");
        format!("Could not open the copy of your mail on this computer: {e:#}")
    })?);
    let (tx, rx) = watch::channel(false);
    let (c1, c2) = (app.clone(), app.clone());
    let mailbox = mailbox::start(
        account.clone(),
        local,
        keep_days(app),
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
    gmail::spawn_watcher(
        account,
        store::load(app).inbox_mark,
        rx,
        move |mark| store::update(&a1, |s| s.inbox_mark = Some(mark)),
        move |NewMail { messages, while_away }| on_new_mail(&a2, messages, while_away, false),
        move |online| {
            a3.state::<AppState>().online.store(online, Ordering::Relaxed);
            let _ = a3.emit_to("main", "mail:status", if online { "online" } else { "offline" });
        },
        move || mailbox.request_sync(&["inbox"]),
    );
    refresh_tray(app);
    Ok(())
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
/// so an idle Bird Post in the tray holds no web view at all.
fn show_main(app: &AppHandle) {
    if let Some(w) = main_window(app) {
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

fn on_new_mail(app: &AppHandle, messages: Vec<Summary>, while_away: bool, test: bool) {
    let _ = app.emit_to("main", "mail:changed", ());
    // If you're already looking at the mailbox, the bird doesn't need to fly in.
    if !test {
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
}

fn deliver_bird(app: &AppHandle, while_away: bool) {
    let state = app.state::<AppState>();
    state.while_away.store(while_away, Ordering::SeqCst);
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
    let payload = {
        let state = app.state::<AppState>();
        let pending = state.pending.lock().unwrap();
        let Some(latest) = pending.first() else { return };
        BirdPayload {
            count: pending.len(),
            while_away,
            from: if latest.from.name.is_empty() { latest.from.address.clone() } else { latest.from.name.clone() },
            subject: latest.subject.clone(),
            chirp: store::load(app).chirp.unwrap_or(true),
        }
    };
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

/// The overlay covers the screen but must let clicks through everywhere except the bird.
/// While the bird is visible, watch the cursor and only catch the mouse when it's over the bird.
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
    let signed_in = state.backend.lock().unwrap().is_some();
    let from_bird = state.open_on_start.lock().unwrap().take();
    json!({
        "signedIn": signed_in,
        "fromBird": from_bird.is_some(),
        "birdUid": from_bird.flatten(),
        "demo": demo,
        "online": state.online.load(Ordering::Relaxed),
        "email": if demo { Some("you@example.com".to_string()) } else { settings.email },
        "name": if demo { Some("You".to_string()) } else { settings.name },
    })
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
    store::save_account(&app, &account).map_err(|e| format!("{e:#}"))?;
    start_gmail(&app, account)
}

#[tauri::command]
fn begin_demo(app: AppHandle) {
    start_demo(&app);
}

#[tauri::command]
fn sign_out(app: AppHandle) {
    let email = store::load(&app).email;
    stop_backend(&app);
    store::clear_account(&app);
    refresh_tray(&app);
    // Signing out takes your mail off this computer too.
    if let Some(dir) = email.and_then(|e| mail_dir(&app, &e)) {
        remove_dir_soon(dir);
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
    let (storage, folder) = match &backend {
        Some(Backend::Gmail(m, _)) => (Some(m.progress()), Some(m.store.dir().to_string_lossy().to_string())),
        _ => (None, None),
    };
    json!({
        "demo": matches!(backend, Some(Backend::Demo(_))),
        "email": settings.email,
        "name": settings.name,
        "keepDays": settings.keep_days.unwrap_or(DEFAULT_KEEP_DAYS),
        "chirp": settings.chirp.unwrap_or(true),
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
}

#[tauri::command]
fn update_settings(app: AppHandle, state: State<'_, AppState>, patch: SettingsPatch) -> Res<()> {
    if let Some(on) = patch.autostart {
        let al = app.autolaunch();
        if on { al.enable() } else { al.disable() }.map_err(err)?;
    }
    store::update(&app, |s| {
        if let Some(name) = &patch.name {
            s.name = Some(name.trim().to_string());
        }
        if let Some(days) = patch.keep_days {
            s.keep_days = Some(days);
        }
        if let Some(on) = patch.chirp {
            s.chirp = Some(on);
        }
    });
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
    if main_window(&app).is_some() {
        show_main(&app);
        let _ = app.emit_to("main", "mail:openFromBird", json!({ "uid": uid }));
    } else {
        *state.open_on_start.lock().unwrap() = Some(uid); // picked up by `app_state`
        show_main(&app);
    }
}

#[tauri::command]
fn bird_ready(app: AppHandle, state: State<'_, AppState>) {
    state.bird_ready.store(true, Ordering::SeqCst);
    let while_away = state.while_away.load(Ordering::SeqCst);
    if state.pending.lock().unwrap().is_empty() {
        let _ = app.get_webview_window("bird").map(|b| b.close());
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
            on_new_mail(app, vec![letter], false, true);
        }
        Some(Backend::Gmail(..)) => {
            let test = model::summary_from_header(0, b"From: Bird Post <bird@localhost>\r\nSubject: Just checking my wings!\r\n\r\n", false, false, None);
            on_new_mail(app, vec![test], false, true);
        }
        None => {}
    }
}

fn build_tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let signed_in = app.state::<AppState>().backend.lock().unwrap().is_some();
    let chirp = store::load(app).chirp.unwrap_or(true);
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Bird Post", true, None::<&str>)?,
            &MenuItem::with_id(app, "test", "Send a test bird", signed_in, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &CheckMenuItem::with_id(app, "chirp", "Chirp when mail arrives", true, chirp, None::<&str>)?,
            &CheckMenuItem::with_id(app, "autostart", "Start with Windows", true, autostart, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )
}

fn refresh_tray(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
        let _ = tray.set_tooltip(Some(if is_demo(app) { "Bird Post (demo)" } else { "Bird Post" }));
    }
}

fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Bird Post")
        .menu(&build_tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "test" => send_test_bird(app),
            "chirp" => {
                let on = !store::load(app).chirp.unwrap_or(true);
                store::update(app, |s| s.chirp = Some(on));
                refresh_tray(app);
            }
            "autostart" => {
                let al = app.autolaunch();
                let _ = if al.is_enabled().unwrap_or(false) { al.disable() } else { al.enable() };
                refresh_tray(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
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

fn build_main(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Bird Post")
        .inner_size(1320.0, 840.0)
        .min_inner_size(980.0, 620.0)
        .decorations(false)
        .shadow(true)
        .visible(false)
        .background_color(tauri::window::Color(239, 230, 211, 255))
        .additional_browser_args(BROWSER_ARGS)
        .on_navigation(is_app_url)
        .on_new_window(|url, _| {
            if matches!(url.scheme(), "http" | "https") {
                let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()?;
    let handle = app.clone();
    main.on_window_event(move |event| {
        if let WindowEvent::Focused(true) = event {
            // Opening the mailbox yourself counts as receiving the letters.
            let state = handle.state::<AppState>();
            let had = !state.pending.lock().unwrap().is_empty();
            if had {
                state.pending.lock().unwrap().clear();
                let _ = handle.emit_to("bird", "bird:leave", ());
            }
        }
    });
    Ok(main)
}

fn build_bird(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::new(app, "bird", WebviewUrl::App("bird.html".into()))
        .title("Bird Post courier")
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
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        builder = builder
            .position(area.position.x as f64 / scale, area.position.y as f64 / scale)
            .inner_size(area.size.width as f64 / scale, area.size.height as f64 / scale);
    }
    let bird = builder.build()?;
    let _ = bird.set_ignore_cursor_events(true);
    Ok(bird)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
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
            if let Ok(dir) = handle.path().app_log_dir() {
                diag::init(dir);
            }
            // Start the mailbox before any page loads: creating a WebView2 window pumps
            // messages, so the first page can ask "am I signed in?" before setup finishes.
            if force_demo {
                start_demo(&handle);
            } else if let Some(account) = store::load_account(&handle) {
                let _ = start_gmail(&handle, account);
            }
            if !start_hidden {
                build_main(&handle)?.show()?;
            }
            create_tray(&handle)?;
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
            app_state, sign_in, begin_demo, sign_out, folders, list, open, set_flag, move_letter,
            send_letter, pick_files, save_attachment, open_link, ui_log,
            get_settings, update_settings, change_password, reset_local_copy, show_mail_folder, test_bird,
            bird_hitbox, bird_clicked, bird_ready, bird_shoo, bird_gone
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Bird Post")
        .run(|_, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                // Closing windows shouldn't quit; only "Quit" in the tray (which passes a code) does.
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
