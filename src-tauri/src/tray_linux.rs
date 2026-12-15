//! Linux: the tray icon, spoken directly over D-Bus (StatusNotifierItem).
//!
//! Tauri's tray uses AppIndicator on Linux, which never tells the app about clicks, so the icon
//! could only ever open its menu. Speaking the protocol ourselves, Ubuntu's top bar opens the
//! mail window on a double-click (and shows the menu on a single or right click). The click also
//! hands over a Wayland activation token, which is what lets the window come to the front.

use std::sync::OnceLock;

use ksni::TrayMethods;
use tauri::AppHandle;

use crate::TrayEntry;

pub struct MailTray {
    app: AppHandle,
}

static HANDLE: OnceLock<ksni::Handle<MailTray>> = OnceLock::new();

pub fn create(app: &AppHandle) {
    let tray = MailTray { app: app.clone() };
    tauri::async_runtime::spawn(async move {
        match tray.spawn().await {
            Ok(handle) => {
                let _ = HANDLE.set(handle);
            }
            Err(e) => crate::diag!("tray icon: {e}"),
        }
    });
}

/// Asks the top bar to read the menu, tooltip and icon again.
pub fn refresh() {
    if let Some(handle) = HANDLE.get().cloned() {
        tauri::async_runtime::spawn(async move {
            handle.update(|_| {}).await;
        });
    }
}

fn open(app: &AppHandle) {
    crate::show_main_activated(app, ksni::current_xdg_activation_token());
}

impl ksni::Tray for MailTray {
    fn id(&self) -> String {
        "my-mailbox".into()
    }

    fn title(&self) -> String {
        crate::tray_tooltip(&self.app).into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: crate::tray_tooltip(&self.app).into(), ..Default::default() }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let Some(image) = crate::theme_icon(&crate::theme(&self.app)) else { return vec![] };
        // RGBA in, ARGB (network byte order) out.
        let data = image.rgba().chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: image.width() as i32, height: image.height() as i32, data }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        open(&self.app);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{CheckmarkItem, StandardItem};
        crate::tray_entries(&self.app)
            .into_iter()
            .map(|entry| match entry {
                TrayEntry::Item { id, label, enabled } => StandardItem {
                    label,
                    enabled,
                    activate: Box::new(move |t: &mut Self| {
                        if id == "open" {
                            open(&t.app);
                        } else {
                            crate::tray_action(&t.app, &id);
                        }
                    }),
                    ..Default::default()
                }
                .into(),
                TrayEntry::Check { id, label, enabled, checked } => CheckmarkItem {
                    label,
                    enabled,
                    checked,
                    activate: Box::new(move |t: &mut Self| crate::tray_action(&t.app, &id)),
                    ..Default::default()
                }
                .into(),
                TrayEntry::Separator => ksni::MenuItem::Separator,
            })
            .collect()
    }
}
