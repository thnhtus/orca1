use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn claude_projects_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join("projects");
    }
    home_dir().join(".claude/projects")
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
        .and_then(|s| s.get("claudeUsageEnabled").and_then(Value::as_bool))
        .unwrap_or(true)
}

pub(crate) fn scan_claude_usage(
    enabled: bool,
    projects_dir: &Path,
    scope: &str,
    range: &str,
    limit: usize,
) -> Value {
    let mut files = Vec::new();
    if enabled && projects_dir.is_dir() {
        collect_jsonl_files(projects_dir, &mut files, 0);
    }
    let has_data = !files.is_empty();
    let mut daily_map: BTreeMap<String, (u64, u64, u64, u64)> = BTreeMap::new();
    let mut model_map: HashMap<String, (u64, u64, u64, u64, u64)> = HashMap::new();
    let mut total_in = 0u64;
    let mut total_out = 0u64;
    let mut total_cache_read = 0u64;
    let mut total_cache_write = 0u64;
    let mut total_turns = 0u64;

    for path in files.iter().take(200) {
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in raw.lines() {
            let Ok(ev) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let usage = ev.pointer("/message/usage").or_else(|| ev.get("usage"));
            let Some(u) = usage else {
                continue;
            };
            let inp = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let out = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            let cr = u
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cw = u
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if inp + out + cr + cw == 0 {
                continue;
            }
            total_turns += 1;
            total_in += inp;
            total_out += out;
            total_cache_read += cr;
            total_cache_write += cw;

            let day = ev
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(|ts| ts.get(..10))
                .unwrap_or("1970-01-01")
                .to_string();
            let d = daily_map.entry(day).or_insert((0, 0, 0, 0));
            d.0 += inp;
            d.1 += out;
            d.2 += cr;
            d.3 += cw;

            let model = ev
                .pointer("/message/model")
                .or_else(|| ev.get("model"))
                .and_then(Value::as_str)
                .unwrap_or("claude")
                .to_string();
            let m = model_map.entry(model).or_insert((0, 0, 0, 0, 0));
            m.0 += 1;
            m.1 += inp;
            m.2 += out;
            m.3 += cr;
            m.4 += cw;
        }
    }

    let denom = total_in + total_cache_read;
    let cache_reuse_rate = if denom > 0 {
        Some(total_cache_read as f64 / denom as f64)
    } else {
        None
    };

    let daily: Vec<Value> = daily_map
        .into_iter()
        .map(|(day, (i, o, cr, cw))| {
            json!({
                "day": day,
                "inputTokens": i,
                "outputTokens": o,
                "cacheReadTokens": cr,
                "cacheWriteTokens": cw,
            })
        })
        .collect();

    let mut top_model: Option<String> = None;
    let mut best_tokens = 0u64;
    let model_breakdown: Vec<Value> = model_map
        .into_iter()
        .map(|(key, (turns, i, o, cr, cw))| {
            if i + o > best_tokens {
                best_tokens = i + o;
                top_model = Some(key.clone());
            }
            json!({
                "key": key,
                "label": key,
                "sessions": 1,
                "turns": turns,
                "inputTokens": i,
                "outputTokens": o,
                "cacheReadTokens": cr,
                "cacheWriteTokens": cw,
                "estimatedCostUsd": Value::Null,
            })
        })
        .collect();

    let _ = limit;
    let now = storage::now_millis();
    json!({
        "scanState": {
            "enabled": enabled,
            "isScanning": false,
            "lastScanStartedAt": now,
            "lastScanCompletedAt": now,
            "lastScanError": Value::Null,
            "hasAnyClaudeData": has_data,
        },
        "summary": {
            "scope": scope,
            "range": range,
            "sessions": files.len().min(200),
            "turns": total_turns,
            "zeroCacheReadTurns": 0,
            "inputTokens": total_in,
            "outputTokens": total_out,
            "cacheReadTokens": total_cache_read,
            "cacheWriteTokens": total_cache_write,
            "cacheReuseRate": cache_reuse_rate,
            "estimatedCostUsd": Value::Null,
            "hasUnpricedModels": false,
            "topModel": top_model,
            "topProject": Value::Null,
            "hasAnyClaudeData": has_data,
        },
        "daily": daily,
        "modelBreakdown": model_breakdown,
        "projectBreakdown": [],
        "recentSessions": [],
    })
}

fn claude_usage_get_scan_state(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let enabled = read_enabled_flag(ctx.app);
    let snap = scan_claude_usage(enabled, &claude_projects_dir(), "all", "30d", 20);
    Ok(snap["scanState"].clone())
}

fn claude_usage_set_enabled(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let enabled = params
        .as_ref()
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if let Ok(mut settings) = storage::read_profile_state_domain(ctx.app, "settings") {
        if let Some(obj) = settings.as_object_mut() {
            obj.insert("claudeUsageEnabled".to_string(), Value::Bool(enabled));
            let _ = storage::write_profile_state_domain(ctx.app, "settings", &settings, None);
        }
    }
    let snap = scan_claude_usage(enabled, &claude_projects_dir(), "all", "30d", 20);
    Ok(snap["scanState"].clone())
}

fn claude_usage_refresh(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let enabled = read_enabled_flag(ctx.app);
    let snap = scan_claude_usage(enabled, &claude_projects_dir(), "all", "30d", 20);
    Ok(snap["scanState"].clone())
}

fn snap_for_params(ctx: &Ctx<'_>, params: Option<Value>) -> Value {
    let enabled = read_enabled_flag(ctx.app);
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
    let limit = params
        .as_ref()
        .and_then(|v| v.get("limit"))
        .and_then(Value::as_u64)
        .unwrap_or(20) as usize;
    scan_claude_usage(enabled, &claude_projects_dir(), scope, range, limit)
}

fn claude_usage_get_snapshot(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params))
}

fn claude_usage_get_summary(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["summary"].clone())
}

fn claude_usage_get_daily(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["daily"].clone())
}

fn claude_usage_get_breakdown(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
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

fn claude_usage_get_recent_sessions(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    to_host_value(snap_for_params(ctx, params)["recentSessions"].clone())
}

pub const ROUTES: Routes = &[
    ("claudeUsage.getScanState", claude_usage_get_scan_state),
    ("claudeUsage.setEnabled", claude_usage_set_enabled),
    ("claudeUsage.refresh", claude_usage_refresh),
    ("claudeUsage.getSnapshot", claude_usage_get_snapshot),
    ("claudeUsage.getSummary", claude_usage_get_summary),
    ("claudeUsage.getDaily", claude_usage_get_daily),
    ("claudeUsage.getBreakdown", claude_usage_get_breakdown),
    (
        "claudeUsage.getRecentSessions",
        claude_usage_get_recent_sessions,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_jsonl_usage_turns() {
        let base = std::env::temp_dir().join("orca-claude-usage-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(
            base.join("session.jsonl"),
            "{\"timestamp\":\"2026-12-01T10:00:00Z\",\"message\":{\"model\":\"claude-sonnet-4\",\"usage\":{\"input_tokens\":10,\"output_tokens\":25,\"cache_read_input_tokens\":40,\"cache_creation_input_tokens\":5}}}\n",
        )
        .unwrap();

        let snap = scan_claude_usage(true, &base, "all", "30d", 20);
        assert_eq!(snap["summary"]["turns"], 1);
        assert_eq!(snap["summary"]["inputTokens"], 10);
        assert_eq!(snap["summary"]["outputTokens"], 25);
        assert_eq!(snap["summary"]["topModel"], "claude-sonnet-4");
        let _ = std::fs::remove_dir_all(&base);
    }
}
