use super::api::{Ctx, Routes};
use crate::updater_feed;
use tauri::Manager;
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

fn current_status() -> &'static Mutex<Value> {
    static STATUS: OnceLock<Mutex<Value>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(json!({ "state": "idle" })))
}

fn emit_status(ctx: &Ctx<'_>, status: &Value) {
    let _ = ctx.window.emit("host:updater:status", status.clone());
}

/// Used by the system tray's macOS-only "Check for Updates..." item, which has no calling window.
pub fn host_initiated_check(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    for (state, user_initiated) in [("checking", true), ("not-available", true)] {
        let status = json!({ "state": state, "userInitiated": user_initiated });
        if let Ok(mut guard) = current_status().lock() {
            *guard = status.clone();
        }
        let _ = window.emit("host:updater:status", status);
    }
}

fn updater_get_version(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::String(env!("CARGO_PKG_VERSION").to_string()))
}

fn updater_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = current_status()
        .lock()
        .map_err(|_| "updater status lock poisoned")?;
    Ok(guard.clone())
}

fn updater_check(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let user_initiated = params
        .as_ref()
        .and_then(|p| p.get("userInitiated"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let checking = json!({ "state": "checking", "userInitiated": user_initiated });
    if let Ok(mut guard) = current_status().lock() {
        *guard = checking.clone();
    }
    emit_status(ctx, &checking);

    // No HTTP client is linked into the host: the opt-in feed override (tests, mirrors) is read
    // as one manifest file, else a packaged build without a feed answers "cannot check" instead
    // of claiming it is up to date.
    let manifest = std::env::var_os("ORCA_TAURI_UPDATE_MANIFEST")
        .and_then(|path| std::fs::read_to_string(path).ok());
    let done = match manifest {
        Some(manifest) => updater_feed::check_status(
            env!("CARGO_PKG_VERSION"),
            Some(&manifest),
            user_initiated,
        ),
        None => json!({
            "state": "error",
            "message": "Updates are not configured in this Tauri build.",
            "failurePhase": "check",
        }),
    };
    if let Ok(mut guard) = current_status().lock() {
        *guard = done.clone();
    }
    emit_status(ctx, &done);
    Ok(Value::Null)
}

fn updater_download(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn updater_quit_and_install(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let app = ctx.app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(120));
        app.restart();
    });
    Ok(Value::Null)
}

fn record_updater_flag(ctx: &Ctx<'_>, key: &str, value: Value) -> Result<(), String> {
    let mut state = storage::read_optional_profile_state_domain(ctx.app, "updaterState")?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    state.insert(key.to_string(), value);
    storage::write_profile_state_domain(ctx.app, "updaterState", &Value::Object(state), None)?;
    let _ = ctx.window.emit("host:updater:clearDismissal", ());
    Ok(())
}

fn updater_dismiss_nudge(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    record_updater_flag(ctx, "nudgeDismissedAt", json!(catalog::now_ms()))?;
    Ok(Value::Null)
}

fn updater_dismiss_available_update(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    record_updater_flag(ctx, "availableDismissedAt", json!(catalog::now_ms()))?;
    Ok(Value::Null)
}

fn updater_snooze_required_update(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    record_updater_flag(ctx, "snoozedAt", json!(catalog::now_ms()))?;
    Ok(Value::Null)
}

fn updater_get_linux_package_install_instructions(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let status = current_status()
        .lock()
        .map_err(|_| "updater status lock poisoned")?
        .clone();
    if status
        .get("recovery")
        .and_then(|r| r.get("kind"))
        .and_then(Value::as_str)
        != Some("linux-package-install")
    {
        return Err("No Linux package install recovery is active.".to_string());
    }
    Ok(json!({
        "ok": false,
        "reason": "no-package-manager",
        "message": "Manual Linux package installation instructions are unavailable.",
    }))
}

fn updater_show_linux_package(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Err("No downloaded Linux update package is cached.".to_string())
}

fn updater_list_builds(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let channel = params
        .as_ref()
        .and_then(|p| p.get("channel"))
        .and_then(Value::as_str)
        .unwrap_or("stable");
    Ok(json!({
        "ok": true,
        "channel": channel,
        "builds": [],
    }))
}

pub const ROUTES: Routes = &[
    ("updater.getVersion", updater_get_version),
    ("updater.getStatus", updater_get_status),
    ("updater.check", updater_check),
    ("updater.download", updater_download),
    ("updater.quitAndInstall", updater_quit_and_install),
    ("updater.dismissNudge", updater_dismiss_nudge),
    (
        "updater.dismissAvailableUpdate",
        updater_dismiss_available_update,
    ),
    (
        "updater.snoozeRequiredUpdate",
        updater_snooze_required_update,
    ),
    (
        "updater.getLinuxPackageInstallInstructions",
        updater_get_linux_package_install_instructions,
    ),
    ("updater.showLinuxPackage", updater_show_linux_package),
    ("updater.listBuilds", updater_list_builds),
];
