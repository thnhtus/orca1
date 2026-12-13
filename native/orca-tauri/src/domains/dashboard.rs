use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

static POPOUT_OPEN: AtomicBool = AtomicBool::new(false);
static LAST_SNAPSHOT: OnceLock<Mutex<Option<Value>>> = OnceLock::new();

fn last_snapshot() -> &'static Mutex<Option<Value>> {
    LAST_SNAPSHOT.get_or_init(|| Mutex::new(None))
}

fn dashboard_enabled(app: &tauri::AppHandle) -> bool {
    storage::read_optional_profile_state_domain(app, "settings")
        .ok()
        .flatten()
        .and_then(|s| s.get("experimentalAgentDashboardPopout").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn dashboard_open_popout(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if !dashboard_enabled(ctx.app) {
        return Ok(Value::Null);
    }
    crate::popout_windows::open_dashboard(ctx.app)
        .map_err(|error| error.clone())?;
    POPOUT_OPEN.store(true, Ordering::SeqCst);
    let _ = ctx.app.emit("host:dashboard:popoutOpenChanged", true);
    Ok(Value::Null)
}

fn dashboard_publish_snapshot(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if !dashboard_enabled(ctx.app) {
        return Ok(Value::Null);
    }
    let Some(snapshot) = params else {
        return Ok(Value::Null);
    };
    if !snapshot.is_object() {
        return Ok(Value::Null);
    }
    if let Ok(mut guard) = last_snapshot().lock() {
        let mut merged = snapshot.clone();
        if let (Some(prev), Some(next_obj)) = (guard.as_ref(), merged.as_object_mut()) {
            if !next_obj.contains_key("repoIconsByRepoId") {
                if let Some(icons) = prev.get("repoIconsByRepoId") {
                    next_obj.insert("repoIconsByRepoId".to_string(), icons.clone());
                }
            }
        }
        *guard = Some(merged);
    }
    let _ = ctx.app.emit("host:dashboard:snapshot", snapshot);
    Ok(Value::Null)
}

fn dashboard_get_popout_open(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let open = dashboard_enabled(ctx.app) && crate::popout_windows::is_dashboard_open(ctx.app);
    POPOUT_OPEN.store(open, Ordering::SeqCst);
    to_host_value(open)
}

fn dashboard_request_snapshot(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if !dashboard_enabled(ctx.app) {
        return Ok(Value::Null);
    }
    if let Ok(guard) = last_snapshot().lock() {
        if let Some(ref cached) = *guard {
            let _ = ctx.window.emit("host:dashboard:snapshot", cached.clone());
        }
    }
    let _ = ctx.app.emit("host:dashboard:snapshotRequested", Value::Null);
    Ok(Value::Null)
}

fn dashboard_reveal_agent(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(args) = params {
        if args.is_object() {
            let _ = ctx.app.emit("host:dashboard:revealAgent", args);
        }
    }
    Ok(Value::Null)
}

fn dashboard_ack_agent(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    let Some(pane_key) = params
        .get("paneKey")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    else {
        return Ok(Value::Null);
    };
    let intent = match params.get("intent").and_then(Value::as_str) {
        Some("explicit") => "explicit",
        _ => "view",
    };
    let _ = ctx.app.emit(
        "host:dashboard:ackAgent",
        serde_json::json!({ "paneKey": pane_key, "intent": intent }),
    );
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("dashboard.openPopout", dashboard_open_popout),
    ("dashboard.publishSnapshot", dashboard_publish_snapshot),
    ("dashboard.getPopoutOpen", dashboard_get_popout_open),
    ("dashboard.requestSnapshot", dashboard_request_snapshot),
    ("dashboard.revealAgent", dashboard_reveal_agent),
    ("dashboard.ackAgent", dashboard_ack_agent),
];
