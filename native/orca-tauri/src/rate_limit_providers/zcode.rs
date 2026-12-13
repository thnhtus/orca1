//! ZCode (GLM) Coding Plan quota from the Z.ai monitor endpoint; credentials come from
//! `~/.zcode/cli/config.json`. The host reads the same file the CLI writes — no login here.

use super::{base, finite_number, json_body, request, with_metadata, with_window, Request, Window};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const API_TIMEOUT_SECS: u64 = 15;

fn zcode_home() -> PathBuf {
    super::home_dir().join(".zcode").join("cli")
}

/// `https://host` for one of the supported Z.ai plan hosts; rejects other origins.
fn https_origin(base_url: &str) -> Option<String> {
    let rest = base_url.trim().strip_prefix("https://")?;
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    if !matches!(host, "api.z.ai" | "open.bigmodel.cn" | "dev.bigmodel.cn") {
        return None;
    }
    Some(format!("https://{host}"))
}

/// Reads the main provider's apiKey + baseURL from the ZCode CLI config.
fn read_credentials() -> Option<(String, String, String)> {
    let raw = std::fs::read_to_string(zcode_home().join("config.json")).ok()?;
    let config: Value = serde_json::from_str(&raw).ok()?;
    let main_provider = match config.get("model") {
        Some(Value::String(text)) => text.split('/').next().unwrap_or_default().to_string(),
        Some(Value::Object(map)) => map
            .get("main")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => return None,
    };
    if main_provider.is_empty() {
        return None;
    }
    let provider = config
        .get("provider")
        .and_then(|value| value.get(&main_provider))?;
    let options = provider.get("options")?;
    let api_key = options.get("apiKey").and_then(Value::as_str)?.trim();
    let base_url = options.get("baseURL").and_then(Value::as_str)?;
    if api_key.is_empty() || api_key.contains(['\r', '\n']) {
        return None;
    }
    let origin = https_origin(base_url)?;
    let quota_url = format!("{}/api/monitor/usage/quota/limit", origin);
    // The fingerprint only detects account changes; it is never logged with the key.
    let fingerprint = format!("{}:{}:{}", main_provider, origin, api_key);
    Some((api_key.to_string(), quota_url, fingerprint))
}

fn as_number(value: &Value) -> Option<f64> {
    finite_number(value)
}

fn as_used_percent(limit: &Value) -> Option<f64> {
    let total = as_number(limit.get("usage").unwrap_or(&Value::Null))?;
    if total > 0.0 {
        let current = as_number(limit.get("currentValue").unwrap_or(&Value::Null));
        let remaining = as_number(limit.get("remaining").unwrap_or(&Value::Null));
        if current.is_some() || remaining.is_some() {
            let used = current.unwrap_or(total - remaining.unwrap_or(0.0));
            return Some((used / total * 100.0).clamp(0.0, 100.0));
        }
    }
    as_number(limit.get("percentage").unwrap_or(&Value::Null)).map(|value| value.clamp(0.0, 100.0))
}

fn as_window_minutes(limit: &Value) -> Option<i64> {
    let limit_type = limit.get("type").and_then(Value::as_str).unwrap_or("");
    let unit = as_number(limit.get("unit").unwrap_or(&Value::Null))?;
    let count = as_number(limit.get("number").unwrap_or(&Value::Null))?;
    // Z.ai's monthly MCP marker is encoded as one minute.
    if limit_type == "TIME_LIMIT" && unit == 5.0 && count == 1.0 {
        return Some(30 * 24 * 60);
    }
    let multiplier = match unit as i64 {
        1 => 1440,
        3 => 60,
        5 => 1,
        6 => 10080,
        _ => 0,
    };
    if multiplier == 0 || count <= 0.0 || count.fract() != 0.0 {
        return None;
    }
    Some(count as i64 * multiplier)
}

fn as_window(limit: &Value) -> Option<Window> {
    let used_percent = as_used_percent(limit)?;
    let window_minutes = as_window_minutes(limit)?;
    let reset = limit
        .get("nextResetTime")
        .and_then(as_number)
        .filter(|value| *value > 0.0)
        .map(|value| value as i64);
    // Session windows closer than a 5-minute reset horizon read as unanchored.
    let reset = if window_minutes == SESSION_WINDOW_MINUTES
        && reset
            .map(|value| value > super::now_ms() + 301 * 60_000)
            .unwrap_or(false)
    {
        None
    } else {
        reset
    };
    Some(Window::new(used_percent, window_minutes, reset))
}

fn error_map(
    provider: &str,
    error: String,
    failure_kind: &str,
    provenance: &str,
) -> Map<String, Value> {
    let mut map = base(provider, "error", Some(error));
    with_metadata(
        &mut map,
        json!({ "source": "web", "failureKind": failure_kind, "authProvenance": provenance }),
    );
    map
}

pub fn fetch() -> Map<String, Value> {
    let Some((api_key, quota_url, fingerprint)) = read_credentials() else {
        return base(
            "zcode",
            "unavailable",
            Some("ZCode Coding Plan credentials are not configured".to_string()),
        );
    };
    let req = Request {
        url: quota_url,
        headers: vec![
            ("Authorization".into(), api_key),
            ("Accept-Language".into(), "en-US,en".into()),
            ("Content-Type".into(), "application/json".into()),
        ],
        body: None,
        timeout_secs: API_TIMEOUT_SECS,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => {
            return error_map(
                "zcode",
                "ZCode quota request failed".to_string(),
                "network",
                &fingerprint,
            )
        }
    };
    if !(200..300).contains(&response.status) {
        return error_map(
            "zcode",
            format!("ZCode quota request failed ({})", response.status),
            "server",
            &fingerprint,
        );
    }
    let Some(payload) = json_body(&response) else {
        return error_map(
            "zcode",
            "Could not parse ZCode quota response".to_string(),
            "parse",
            &fingerprint,
        );
    };
    let data = payload.get("data").filter(|value| value.is_object());
    let code = payload.get("code");
    let success = payload
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let code_ok = code.is_none() || code == Some(&json!(0)) || code == Some(&json!(200));
    let limits = payload
        .get("data")
        .and_then(|value| value.get("limits"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !success || !code_ok || limits.is_empty() {
        let message = payload
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("Invalid ZCode quota response");
        return error_map("zcode", message.to_string(), "parse", &fingerprint);
    }
    let plan_limits: Vec<Window> = limits
        .iter()
        .filter(|limit| {
            matches!(
                limit.get("type").and_then(Value::as_str),
                Some("TOKENS_LIMIT") | Some("CREDIT_LIMIT")
            )
        })
        .filter_map(as_window)
        .collect();
    let session = plan_limits
        .iter()
        .find(|window| window.window_minutes == SESSION_WINDOW_MINUTES)
        .cloned();
    let weekly = plan_limits
        .iter()
        .find(|window| window.window_minutes == WEEKLY_WINDOW_MINUTES)
        .cloned();
    let monthly = limits
        .iter()
        .find(|limit| limit.get("type").and_then(Value::as_str) == Some("TIME_LIMIT"))
        .and_then(as_window);
    if session.is_none() && weekly.is_none() && monthly.is_none() {
        return error_map(
            "zcode",
            "ZCode quota response contained no usable limits".to_string(),
            "parse",
            &fingerprint,
        );
    }
    let mut map = base("zcode", "ok", None);
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "monthly", &monthly);
    if let Some(value) = data
        .and_then(|value| value.get("level"))
        .and_then(Value::as_str)
    {
        map.insert("planType".into(), json!(value));
    }
    with_metadata(
        &mut map,
        json!({ "source": "web", "credentialSource": "cli", "authProvenance": fingerprint }),
    );
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_window_minutes() {
        let limit = json!({ "type": "TIME_LIMIT", "unit": 5, "number": 1 });
        assert_eq!(as_window_minutes(&limit), Some(30 * 24 * 60));
        let limit = json!({ "type": "TOKENS_LIMIT", "unit": 6, "number": 1 });
        assert_eq!(as_window_minutes(&limit), Some(10080));
    }

    #[test]
    fn computes_used_percent_from_current_value() {
        let limit = json!({
            "type": "TOKENS_LIMIT",
            "unit": 3,
            "number": 5,
            "usage": 1000,
            "currentValue": 250
        });
        let window = as_window(&limit).unwrap();
        assert!((window.used_percent - 25.0).abs() < f64::EPSILON);
        assert_eq!(window.window_minutes, 300);
    }

    #[test]
    fn accepts_supported_origin_hosts_only() {
        assert!(https_origin("https://api.z.ai/v4").is_some());
        assert!(https_origin("https://example.com").is_none());
    }
}
