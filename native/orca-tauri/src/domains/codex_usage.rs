use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn codex_sessions_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join("sessions");
    }
    home_dir().join(".codex/sessions")
}

fn collect_jsonl_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 4 || out.len() > 2000 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_jsonl_files(&path, out, depth + 1);
        } else if ft.is_file()
            && path.extension().and_then(|e| e.to_str()) == Some("jsonl")
        {
            out.push(path);
        }
    }
}

fn read_enabled_flag(app: &tauri::AppHandle) -> bool {
    storage::read_optional_profile_state_domain(app, "settings")
        .ok()
        .flatten()
        .and_then(|s| s.get("codexUsageEnabled").and_then(Value::as_bool))
        .unwrap_or(true)
}

pub(crate) fn scan_codex_usage(
    enabled: bool,
    sessions_dir: &Path,
    scope: &str,
    range: &str,
) -> Value {
    let mut files = Vec::new();
    if enabled && sessions_dir.is_dir() {
        collect_jsonl_files(sessions_dir, &mut files, 0);
    }
    let has_data = !files.is_empty();
    let mut daily_map: BTreeMap<String, (u64, u64, u64, u64, u64)> = BTreeMap::new();
    let mut total_in = 0u64;
    let mut total_cached = 0u64;
    let mut total_out = 0u64;
    let mut total_reasoning = 0u64;
    let mut events = 0u64;

    for path in files.iter().take(200) {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in raw.lines() {
            let Ok(ev) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(u) = ev.pointer("/payload/info/total_token_usage") else {
                continue;
            };
            let inp = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cached = u
                .get("cached_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let out = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            let reasoning = u
                .get("reasoning_output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let tot = u
                .get("total_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(inp + out);
            if tot == 0 {
                continue;
            }
            events += 1;
            total_in += inp;
            total_cached += cached;
            total_out += out;
            total_reasoning += reasoning;
            let day = ev
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|ts| ts.get(..10))
                .unwrap_or("1970-01-01")
                .to_string();
            let d = daily_map.entry(day).or_insert((0, 0, 0, 0, 0));
            d.0 += inp;
            d.1 += cached;
            d.2 += out;
            d.3 += reasoning;
            d.4 += tot;
        }
    }

    let daily: Vec<Value> = daily_map
        .into_iter()
        .map(|(day, (i, ci, o, ro, t))| {
            json!({
                "day": day,
                "inputTokens": i,
                "cachedInputTokens": ci,
                "outputTokens": o,
                "reasoningOutputTokens": ro,
                "totalTokens": t,
            })
        })
        .collect();

    let now = storage::now_millis();
    json!({
        "scanState": {
            "enabled": enabled,
            "isScanning": false,
            "lastScanStartedAt": now,
            "lastScanCompletedAt": now,
            "lastScanError": Value::Null,
            "hasAnyCodexData": has_data,
        },
        "summary": {
            "scope": scope,
            "range": range,
            "sessions": files.len().min(200),
            "events": events,
            "inputTokens": total_in,
            "cachedInputTokens": total_cached,
            "outputTokens": total_out,
            "reasoningOutputTokens": total_reasoning,
            "totalTokens": total_in + total_out,
            "estimatedCostUsd": Value::Null,
            "hasUnpricedModels": false,
            "topModel": Value::Null,
            "topProject": Value::Null,
            "hasAnyCodexData": has_data,
        },
        "daily": daily,
        "modelBreakdown": [],
        "projectBreakdown": [],
        "recentSessions": [],
    })
}

fn codex_usage_get_scan_state(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let snap = scan_codex_usage(read_enabled_flag(ctx.app), &codex_sessions_dir(), "all", "30d");
    Ok(snap["scanState"].clone())
}

fn codex_usage_set_enabled(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let enabled = params
        .as_ref()
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if let Ok(mut settings) = storage::read_profile_state_domain(ctx.app, "settings") {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("codexUsageEnabled".to_string(), Value::Bool(enabled));
            let _ = storage::write_profile_state_domain(ctx.app, "settings", &settings, None);
        }
    }
    let snap = scan_codex_usage(enabled, &codex_sessions_dir(), "all", "30d");
    Ok(snap["scanState"].clone())
}

fn codex_usage_refresh(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let snap = scan_codex_usage(read_enabled_flag(ctx.app), &codex_sessions_dir(), "all", "30d");
    Ok(snap["scanState"].clone())
}

fn snap_for_params(ctx: &Ctx<'_>, params: Option<Value>) -> Value {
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
    scan_codex_usage(read_enabled_flag(ctx.app), &codex_sessions_dir(), scope, range)
}

fn codex_usage_get_snapshot(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params))
}

fn codex_usage_get_summary(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["summary"].clone())
}

fn codex_usage_get_daily(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["daily"].clone())
}

fn codex_usage_get_breakdown(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let is_project = params
        .as_ref()
        .and_then(|v| v.get("kind"))
        .and_then(Value::as_str)
        == Some("project");
    let snap = snap_for_params(ctx, params);
    let key = if is_project {
        "projectBreakdown"
    } else {
        "modelBreakdown"
    };
    to_host_value(snap[key].clone())
}

fn codex_usage_get_recent_sessions(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["recentSessions"].clone())
}

pub const ROUTES: Routes = &[
    ("codexUsage.getScanState", codex_usage_get_scan_state),
    ("codexUsage.setEnabled", codex_usage_set_enabled),
    ("codexUsage.refresh", codex_usage_refresh),
    ("codexUsage.getSnapshot", codex_usage_get_snapshot),
    ("codexUsage.getSummary", codex_usage_get_summary),
    ("codexUsage.getDaily", codex_usage_get_daily),
    ("codexUsage.getBreakdown", codex_usage_get_breakdown),
    (
        "codexUsage.getRecentSessions",
        codex_usage_get_recent_sessions,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_empty_or_sample_codex_directory() {
        let base = std::env::temp_dir().join("orca-codex-usage-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let snap = scan_codex_usage(true, &base, "orca", "7d");
        assert_eq!(snap["summary"]["scope"], "orca");
        assert_eq!(snap["summary"]["range"], "7d");
        assert_eq!(snap["summary"]["sessions"], 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
