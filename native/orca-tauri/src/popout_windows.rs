//! D1.1 popout companion windows, mirroring `src/main/window/dashboard-popout-window.ts` and
//! `src/main/window/workspace-space-window.ts`: one reused window per feature, closed by the user.

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const DASHBOARD_LABEL: &str = "dashboardPopout";
pub const SPACE_LABEL: &str = "workspaceSpacePopout";

const DASHBOARD_PAGE: &str = "popout.html";
const SPACE_PAGE: &str = "space.html";

struct WindowSpec {
    label: &'static str,
    page: &'static str,
    title: &'static str,
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
}

const DASHBOARD: WindowSpec = WindowSpec {
    label: DASHBOARD_LABEL,
    page: DASHBOARD_PAGE,
    title: "Orca Agent Dashboard",
    width: 960.0,
    height: 720.0,
    min_width: 480.0,
    min_height: 360.0,
};

const SPACE: WindowSpec = WindowSpec {
    label: SPACE_LABEL,
    page: SPACE_PAGE,
    title: "Orca Space Beta",
    width: 1180.0,
    height: 820.0,
    min_width: 700.0,
    min_height: 520.0,
};

pub fn open_dashboard(app: &AppHandle) -> Result<(), String> {
    open(app, &DASHBOARD)
}

pub fn open_space(app: &AppHandle) -> Result<(), String> {
    open(app, &SPACE)
}

pub fn is_dashboard_open(app: &AppHandle) -> bool {
    app.get_webview_window(DASHBOARD_LABEL).is_some()
}

fn open(app: &AppHandle, spec: &WindowSpec) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(spec.label) {
        let _ = window.unminimize();
        let _ = window.show();
        if !crate::is_background_launch() {
            let _ = window.set_focus();
        }
        return Ok(());
    }

    // The popout is a second renderer entry, so it needs the same preload-equivalent bootstrap
    // (platform/settings sync reads) the main window receives.
    let window = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(spec.page.into()))
        .title(spec.title)
        .inner_size(spec.width, spec.height)
        .min_inner_size(spec.min_width, spec.min_height)
        .visible(!crate::is_background_launch())
        .initialization_script(crate::init_script(app))
        .build()
        .map_err(|error| format!("build {} window: {error}", spec.label))?;

    watch_close(app.clone(), window, spec.label);
    Ok(())
}

/// The renderer keeps its popout state in the main window, so a user close must be announced.
fn watch_close(app: AppHandle, window: WebviewWindow, label: &'static str) {
    window.on_window_event(move |event| {
        if !matches!(event, tauri::WindowEvent::Destroyed) {
            return;
        }
        let (event_name, payload) = if label == DASHBOARD_LABEL {
            (
                "host:dashboard:popoutOpenChanged",
                serde_json::Value::Bool(false),
            )
        } else if label == SPACE_LABEL {
            ("host:workspaceSpace:windowClosed", serde_json::Value::Null)
        } else {
            return;
        };
        let _ = app.emit(event_name, payload);
    });
}
