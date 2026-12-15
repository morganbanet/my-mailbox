//! Linux: the courier bird flies from a little helper process of its own.
//!
//! The mail window runs natively on Wayland, where scrolling is smooth and immediate. But on
//! Wayland an app may not place a window over the desktop or keep one on top, which is exactly
//! what the bird's see-through overlay needs. So the overlay is a second copy of this program,
//! started with `--courier` on X11 (XWayland, always there on Ubuntu). The two talk over the
//! helper's stdin and stdout, one JSON message per line. The helper lives only while a bird is
//! out: it quits once the bird has flown off.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

/// Marks the helper's messages on its stdout (anything else printed there is ignored).
const TAG: &str = "@courier ";

struct Helper {
    id: u32,
    child: Child,
    stdin: ChildStdin,
}

static HELPER: Mutex<Option<Helper>> = Mutex::new(None);
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

// ------------------------------------------------------------------------------------------
// In the mail app
// ------------------------------------------------------------------------------------------

pub fn running() -> bool {
    HELPER.lock().unwrap().is_some()
}

/// Starts the helper. It says "ready" once its page is listening for letters.
pub fn start(app: &AppHandle) -> std::io::Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("--courier")
        .env("GDK_BACKEND", "x11")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    *HELPER.lock().unwrap() = Some(Helper { id, child, stdin });

    let app = app.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(msg) = line.strip_prefix(TAG).and_then(|m| serde_json::from_str::<Value>(m).ok()) {
                crate::courier_said(&app, &msg);
            }
        }
        // Its stdout closed: the helper has gone (the bird flew off, or it was sent away).
        let gone = {
            let mut slot = HELPER.lock().unwrap();
            if slot.as_ref().is_some_and(|h| h.id == id) { slot.take() } else { None }
        };
        if let Some(mut h) = gone {
            let _ = h.child.wait();
            crate::courier_gone(&app);
        }
    });
    Ok(())
}

/// Sends the helper a message (dropped if no bird is out).
pub fn send(msg: Value) {
    if let Some(h) = HELPER.lock().unwrap().as_mut() {
        let _ = writeln!(h.stdin, "{msg}").and_then(|_| h.stdin.flush());
    }
}

/// Sends the bird away at once (its window simply goes).
pub fn stop() {
    let old = HELPER.lock().unwrap().take();
    if let Some(mut h) = old {
        let _ = h.child.kill();
        std::thread::spawn(move || {
            let _ = h.child.wait();
        });
    }
}

// ------------------------------------------------------------------------------------------
// In the helper (`my-mailbox --courier`)
// ------------------------------------------------------------------------------------------

pub fn run_helper(context: tauri::Context) {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![bird_ready, bird_clicked, bird_shoo, bird_gone, bird_hitbox, ui_log])
        .setup(|app| {
            let handle = app.handle().clone();
            crate::build_bird(&handle)?;
            std::thread::spawn(move || listen(handle));
            Ok(())
        })
        .build(context)
        .expect("error while starting the courier")
        .run(|_, _| {});
}

fn tell(msg: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{TAG}{msg}").and_then(|_| out.flush());
}

/// Reads the mail app's messages until it goes away, then goes too.
fn listen(app: AppHandle) {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        match msg["cmd"].as_str() {
            Some("deliver") => deliver(&app, msg["payload"].clone()),
            Some("leave") => {
                let _ = app.emit_to("bird", "bird:leave", ());
            }
            _ => {}
        }
    }
    app.exit(0);
}

fn deliver(app: &AppHandle, payload: Value) {
    let Some(bird) = app.get_webview_window("bird") else { return };
    if !bird.is_visible().unwrap_or(false) {
        if let Ok(Some(monitor)) = bird.primary_monitor() {
            let area = monitor.work_area();
            let _ = bird.set_position(PhysicalPosition::new(area.position.x, area.position.y));
            let _ = bird.set_size(PhysicalSize::new(area.size.width, area.size.height));
        }
        let _ = bird.show();
        catch_mouse(app, None);
        let _ = bird.set_always_on_top(true);
    }
    let _ = bird.emit("bird:deliver", payload);
}

/// The overlay covers the screen, but only the bird and its note should catch the mouse: every
/// other click passes through to the desktop. (`None`: nothing catches it.)
fn catch_mouse(app: &AppHandle, rect: Option<(f64, f64, f64, f64)>) {
    let Some(bird) = app.get_webview_window("bird") else { return };
    let window = bird.clone();
    let _ = bird.run_on_main_thread(move || {
        use gtk::prelude::WidgetExt;
        let Ok(gtk_window) = window.gtk_window() else { return };
        let Some(gdk_window) = gtk_window.window() else { return };
        let region = match rect {
            Some((x, y, w, h)) => gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(
                x.floor() as i32,
                y.floor() as i32,
                w.ceil() as i32 + 1,
                h.ceil() as i32 + 1,
            )),
            None => gtk::cairo::Region::create(),
        };
        gdk_window.input_shape_combine_region(&region, 0, 0);
    });
}

#[tauri::command]
fn bird_ready() {
    tell(json!({ "cmd": "ready" }));
}

#[tauri::command]
fn bird_clicked() {
    tell(json!({ "cmd": "clicked" }));
}

#[tauri::command]
fn bird_shoo() {
    tell(json!({ "cmd": "shoo" }));
}

#[tauri::command]
fn bird_gone(app: AppHandle) {
    app.exit(0); // the mail app sees the helper go
}

#[tauri::command]
fn bird_hitbox(app: AppHandle, rect: Option<(f64, f64, f64, f64)>) {
    catch_mouse(&app, rect);
}

#[tauri::command]
fn ui_log(level: String, msg: String) {
    tell(json!({ "cmd": "log", "level": level, "msg": msg }));
}
