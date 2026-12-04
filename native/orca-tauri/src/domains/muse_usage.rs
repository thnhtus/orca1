use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::path::PathBuf;

fn muse_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join(".muse")
}

fn read_enabled_flag(app: &tauri::AppHandle) -> bool {
    storage::read_optional_profile_state_domain(app, "settings")
        .ok()
        .flatten()
        .and_then(|s| s.get("museUsageEnabled").and_then(Value::as_bool))
        .unwrap_or(true)
}

fn build_snapshot(enabled: bool, scope: &str, range: &str) -> Value {
    let has_data = enabled && muse_data_dir().exists();
    let now = storage::now_millis();
    json!({
        "scanState": {
            "enabled": enabled,
            "isScanning": false,
            "lastScanStartedAt": now,
            "lastScanCompletedAt": now,
            "lastScanError": Value::Null,
            "hasAnyMuseData": has_data,
        },
        "summary": {
            "scope": scope,
            "range": range,
            "sessions": 0,
            "events": 0,
            "inputTokens": 0,
            "cachedInputTokens": 0,
            "outputTokens": 0,
            "reasoningOutputTokens": 0,
            "totalTokens": 0,
            "topModel": Value::Null,
            "topProject": Value::Null,
            "hasAnyMuseData": has_data,
        },
        "daily": [],
        "modelBreakdown": [],
        "projectBreakdown": [],
        "recentSessions": [],
    })
}

fn muse_usage_get_scan_state(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(build_snapshot(read_enabled_flag(ctx.app), "all", "30d")["scanState"].clone())
}

fn muse_usage_set_enabled(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let enabled = params
        .as_ref()
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if let Ok(mut settings) = storage::read_profile_state_domain(ctx.app, "settings") {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("museUsageEnabled".to_string(), Value::Bool(enabled));
            let _ = storage::write_profile_state_domain(ctx.app, "settings", &settings, None);
        }
    }
    Ok(build_snapshot(enabled, "all", "30d")["scanState"].clone())
}

fn muse_usage_refresh(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(build_snapshot(read_enabled_flag(ctx.app), "all", "30d")["scanState"].clone())
}

fn snap_for(ctx: &Ctx<'_>, params: Option<Value>) -> Value {
    let scope = params
        .as_ref()
        .and_then(|v| v.get("scope"))
        .and_then(Value::as_str)
        .unwrap_or("all");
    let range = params
        .as_ref()
        .and_then(|v| v.get("range"))
        .and_then(Value::as_str)
        .unwrap_or("30d");
    build_snapshot(read_enabled_flag(ctx.app), scope, range)
}

fn muse_usage_get_snapshot(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for(ctx, params))
}

fn muse_usage_get_summary(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for(ctx, params)["summary"].clone())
}

fn muse_usage_get_daily(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for(ctx, params)["daily"].clone())
}

fn muse_usage_get_breakdown(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let is_project = params
        .as_ref()
        .and_then(|v| v.get("kind"))
        .and_then(Value::as_str)
        == Some("project");
    let snap = snap_for(ctx, params);
    let key = if is_project {
        "projectBreakdown"
    } else {
        "modelBreakdown"
    };
    to_host_value(snap[key].clone())
}

fn muse_usage_get_recent_sessions(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for(ctx, params)["recentSessions"].clone())
}

pub const ROUTES: Routes = &[
    ("museUsage.getScanState", muse_usage_get_scan_state),
    ("museUsage.setEnabled", muse_usage_set_enabled),
    ("museUsage.refresh", muse_usage_refresh),
    ("museUsage.getSnapshot", muse_usage_get_snapshot),
    ("museUsage.getSummary", muse_usage_get_summary),
    ("museUsage.getDaily", muse_usage_get_daily),
    ("museUsage.getBreakdown", muse_usage_get_breakdown),
    ("museUsage.getRecentSessions", muse_usage_get_recent_sessions),
];
