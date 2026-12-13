//! D1.1 popout companion windows, mirroring `src/main/window/dashboard-popout-window.ts` and
//! `src/main/window/workspace-space-window.ts`: one reused window per feature, closed by the user.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

pub const DASHBOARD_LABEL: &str = "dashboardPopout";
pub const SPACE_LABEL: &str = "workspaceSpacePopout";

const DASHBOARD_PAGE: &str = "popout.html";
const SPACE_PAGE: &str = "space.html";

const BOUNDS_DOMAIN: &str = "windowBounds";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SavedBounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

static LAST_BOUNDS: Mutex<Option<HashMap<String, SavedBounds>>> = Mutex::new(None);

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

    let mut builder = WebviewWindowBuilder::new(app, spec.label, WebviewUrl::App(spec.page.into()))
        .title(spec.title)
        .inner_size(spec.width, spec.height)
        .min_inner_size(spec.min_width, spec.min_height)
        .visible(!crate::is_background_launch())
        .initialization_script(crate::init_script(app));

    if let Some(saved) = read_saved_bounds(app, spec.label) {
        let width = saved.width.max(spec.min_width as u32);
        let height = saved.height.max(spec.min_height as u32);
        builder = builder
            .inner_size(width as f64, height as f64)
            .position(saved.x as f64, saved.y as f64);
    }

    let window = builder
        .build()
        .map_err(|error| format!("build {} window: {error}", spec.label))?;

    watch_events(app.clone(), window, spec.label);
    Ok(())
}

fn watch_events(app: AppHandle, window: WebviewWindow, label: &'static str) {
    let tracking = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
            if let (Ok(pos), Ok(size)) = (tracking.outer_position(), tracking.outer_size()) {
                let mut guard = LAST_BOUNDS.lock().unwrap();
                let map = guard.get_or_insert_with(HashMap::new);
                map.insert(
                    label.to_string(),
                    SavedBounds {
                        x: pos.x,
                        y: pos.y,
                        width: size.width,
                        height: size.height,
                    },
                );
            }
        }
        WindowEvent::CloseRequested { .. } => persist_bounds(&app, label),
        WindowEvent::Destroyed => {
            persist_bounds(&app, label);
            let (event_name, payload) = if label == DASHBOARD_LABEL {
                ("host:dashboard:popoutOpenChanged", Value::Bool(false))
            } else if label == SPACE_LABEL {
                ("host:workspaceSpace:windowClosed", Value::Null)
            } else {
                return;
            };
            let _ = app.emit(event_name, payload);
        }
        _ => {}
    });
}

fn persist_bounds(app: &AppHandle, label: &'static str) {
    let saved = LAST_BOUNDS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|map| map.get(label).cloned());
    let Some(saved) = saved else {
        return;
    };
    let mut map = read_bounds_map(app);
    map.insert(label.to_string(), json!(saved));
    let value = Value::Object(map);
    let _ = crate::storage::write_profile_state_domain(app, BOUNDS_DOMAIN, &value, None);
}

fn read_saved_bounds(app: &AppHandle, label: &'static str) -> Option<SavedBounds> {
    let map = read_bounds_map(app);
    map.get(label)
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
}

fn read_bounds_map(app: &AppHandle) -> serde_json::Map<String, Value> {
    let value = crate::storage::read_optional_profile_state_domain(app, BOUNDS_DOMAIN)
        .ok()
        .flatten()
        .unwrap_or(Value::Null);
    match value {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}
