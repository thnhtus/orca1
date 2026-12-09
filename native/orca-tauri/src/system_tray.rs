//! D1.3 system tray: parity row "system tray (Open/Quit)" from docs/tauri-migration/parity-matrix.md.

use crate::domains;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

const TRAY_ID: &str = "orca-tray";
const MAIN_WINDOW: &str = "main";

#[cfg(target_os = "macos")]
const TRAY_ICON: &[u8] = include_bytes!("../../../resources/tray/orca-menu-barTemplate.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON: &[u8] = include_bytes!("../../../resources/icon.png");

/// Installs the tray. A host without an app-indicator (Linux) keeps running with a logged warning
/// instead of dying, per spec 007-D1 ("phải báo lỗi rõ ràng, không crash im lặng").
pub fn install(app: &AppHandle) {
    if let Err(error) = build_tray(app) {
        eprintln!(
            "ORCA_TAURI_TRAY_UNAVAILABLE error={error} hint={}",
            install_hint()
        );
    }
}

fn install_hint() -> &'static str {
    if cfg!(target_os = "linux") {
        "install libayatana-appindicator3-1 to enable the system tray"
    } else {
        "tray icon could not be created on this desktop session"
    }
}

fn build_tray(app: &AppHandle) -> Result<(), String> {
    let open = MenuItemBuilder::with_id("orca.tray.open", "Open Orca")
        .build(app)
        .map_err(|error| format!("tray menu open item: {error}"))?;
    let quit = MenuItemBuilder::with_id("orca.tray.quit", "Quit")
        .build(app)
        .map_err(|error| format!("tray menu quit item: {error}"))?;

    let mut menu = MenuBuilder::new(app).item(&open).separator();
    // Electron's tray only shows these two on macOS; keep the same surface so v1 parity matches.
    if cfg!(target_os = "macos") {
        let settings = MenuItemBuilder::with_id("orca.tray.settings", "Settings")
            .build(app)
            .map_err(|error| format!("tray menu settings item: {error}"))?;
        let check = MenuItemBuilder::with_id("orca.tray.checkForUpdates", "Check for Updates...")
            .build(app)
            .map_err(|error| format!("tray menu update item: {error}"))?;
        menu = menu.item(&settings).item(&check).separator();
    }
    let menu = menu
        .item(&quit)
        .build()
        .map_err(|error| format!("tray menu: {error}"))?;

    let icon = tauri::image::Image::from_bytes(TRAY_ICON)
        .map_err(|error| format!("tray icon decode: {error}"))?;

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Orca")
        .menu(&menu)
        .icon_as_template(cfg!(target_os = "macos"))
        // Windows opens the app on left click; macOS keeps the menu on left click like Electron.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, event| handle_menu(app, event.id.as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if !cfg!(target_os = "macos") {
                    reveal_main_window(tray.app_handle());
                }
            }
        })
        .build(app)
        .map(|_| ())
        .map_err(|error| format!("build tray icon: {error}"))
}

fn handle_menu(app: &AppHandle, id: &str) {
    match id {
        "orca.tray.open" => reveal_main_window(app),
        "orca.tray.settings" => {
            domains::ui::enqueue_pending_open_settings();
            emit_to_main(app, "host:ui:openSettings", serde_json::Value::Null);
        }
        "orca.tray.checkForUpdates" => domains::updater::host_initiated_check(app),
        // Same path as the app menu's "Quit Completely": the renderer stops every session first so
        // a tray quit leaves no orphaned terminals, then exits the process.
        "orca.tray.quit" => {
            domains::ui::enqueue_pending_quit_and_stop_all_sessions();
            if !emit_to_main(
                app,
                "host:ui:quitAndStopAllSessions",
                serde_json::Value::Null,
            ) {
                app.exit(0);
            }
        }
        _ => {}
    }
}

fn reveal_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn emit_to_main(app: &AppHandle, event: &str, payload: serde_json::Value) -> bool {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return false;
    };
    window.emit(event, payload).is_ok()
}
