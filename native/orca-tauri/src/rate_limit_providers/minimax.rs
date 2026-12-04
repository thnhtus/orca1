//! MiniMax coding-plan allowance from the open-platform `remains` endpoint. A session cookie
//! (browser paste) or an API key both work; the API key wins when both are present.

use super::{base, finite_number, json_body, request, with_metadata, with_window, Request, Window};
use crate::os_keychain;
use serde_json::{json, Map, Value};

const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const USAGE_PATH: &str = "/v1/api/openplatform/coding_plan/remains";
const OVERSEAS_BASE: &str = "https://platform.minimax.io";
const CN_BASE: &str = "https://www.minimaxi.com";
const COOKIE_TIMEOUT_SECS: u64 = 15;
const API_KEY_TIMEOUT_SECS: u64 = 10;
// Expired MiniMax credentials return HTTP 200 with payload status_code 1004.
const UNAUTHENTICATED_STATUS_CODE: i64 = 1004;
// Secrets live in the same keychain accounts the credentials domain writes.
const API_KEY_ACCOUNT: &str = "minimax-api-key";
const API_KEY_LEGACY_FILE: &str = "minimax-api-key.enc";
const COOKIE_ACCOUNT: &str = "minimax-session-cookie";
const COOKIE_LEGACY_FILE: &str = "minimax-session-cookie.enc";

fn endpoint_url(endpoint: &str) -> String {
    let base = if endpoint == "cn" {
        CN_BASE
    } else {
        OVERSEAS_BASE
    };
    format!("{base}{USAGE_PATH}")
}

fn browser_user_agent() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:152.0) Gecko/20100101 Firefox/152.0"
    }
    #[cfg(target_os = "macos")]
    {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:152.0) Gecko/20100101 Firefox/152.0"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "Mozilla/5.0 (X11; Linux x86_64; rv:152.0) Gecko/20100101 Firefox/152.0"
    }
}

fn referer(endpoint: &str) -> String {
    let origin = if endpoint == "cn" {
        "https://platform.minimaxi.com"
    } else {
        OVERSEAS_BASE
    };
    format!("{origin}/console/usage")
}

fn cookie_pairs(cookie: &str) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = cookie
        .split(';')
        .map(str::trim)
        .filter_map(|part| {
            let normalized = part
                .strip_prefix("Cookie:")
                .or_else(|| part.strip_prefix("cookie:"))
                .unwrap_or(part)
                .trim();
            let (name, value) = normalized.split_once('=')?;
            let (name, value) = (name.trim(), value.trim());
            if name.is_empty() || value.is_empty() {
                return None;
            }
            Some((name.to_string(), value.to_string()))
        })
        .collect();
    pairs.extend(quoted_pairs(cookie));
    pairs
}

/// Chromium DevTools storage exports use `name:"value"` pairs; accept those too.
fn quoted_pairs(cookie: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut rest = cookie;
    while let Some(index) = rest.find(':') {
        let name = rest[..index].trim();
        let name = name.rsplit([';', ' ', '\t']).next().unwrap_or_default();
        let after = rest[index + 1..].trim_start();
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            rest = &rest[index + 1..];
            continue;
        };
        let remainder = &after[1..];
        let Some(end) = remainder.find(quote) else {
            break;
        };
        if !name.is_empty() && end > 0 {
            pairs.push((name.to_string(), remainder[..end].to_string()));
        }
        rest = &remainder[end + 1..];
    }
    pairs
}

fn cookie_value(cookie: &str, name: &str) -> Option<String> {
    cookie_pairs(cookie)
        .into_iter()
        .find(|(pair_name, _)| pair_name == name)
        .map(|(_, value)| value)
}

fn normalize_cookie(cookie: &str) -> String {
    cookie_pairs(cookie)
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn expired_credentials(uses_api_key: bool) -> Map<String, Value> {
    let mut map = base(
        "minimax",
        "error",
        Some(format!(
            "MiniMax {} expired. Replace it in Settings.",
            if uses_api_key {
                "API key"
            } else {
                "session cookie"
            }
        )),
    );
    with_metadata(
        &mut map,
        json!({
            "failureKind": "stale-token",
            "source": "web",
            "credentialSource": if uses_api_key { "api-key" } else { "session-cookie" },
        }),
    );
    map
}

fn clamp_percent(value: f64) -> f64 {
    value.clamp(0.0, 100.0).round()
}

fn as_number(value: &Value) -> Option<f64> {
    finite_number(value)
}

fn usage_item(item: &Value) -> Option<(String, Window, Option<Window>)> {
    let model_name = item.get("model_name").and_then(Value::as_str)?;
    let remaining = as_number(
        item.get("current_interval_remaining_percent")
            .unwrap_or(&Value::Null),
    )?;
    let start_time = as_number(item.get("start_time").unwrap_or(&Value::Null))?;
    let end_time = as_number(item.get("end_time").unwrap_or(&Value::Null))?;
    if start_time <= 0.0 || end_time <= 0.0 {
        return None;
    }
    let session = Window::new(
        clamp_percent(100.0 - remaining),
        SESSION_WINDOW_MINUTES,
        Some(end_time as i64),
    );
    let weekly = as_number(
        item.get("current_weekly_remaining_percent")
            .unwrap_or(&Value::Null),
    )
    .map(|weekly_remaining| {
        // `weekly_remains_time` is a duration, so its reset is anchored to now.
        let resets_at = as_number(item.get("weekly_remains_time").unwrap_or(&Value::Null))
            .map(|remaining| super::now_ms() + remaining as i64);
        Window::new(
            clamp_percent(100.0 - weekly_remaining),
            WEEKLY_WINDOW_MINUTES,
            resets_at,
        )
    });
    Some((model_name.to_string(), session, weekly))
}

fn select_snapshot<'a>(
    snapshots: &'a [(String, Window, Option<Window>)],
    models: &'a [String],
) -> Option<&'a (String, Window, Option<Window>)> {
    for model in models {
        if let Some(found) = snapshots.iter().find(|(name, _, _)| name == model) {
            return Some(found);
        }
    }
    (snapshots.len() == 1).then(|| &snapshots[0])
}

fn parse_models(params: &Value) -> Vec<String> {
    let parsed: Vec<String> = match params.get("models") {
        Some(Value::String(raw)) => raw
            .split(',')
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string)
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if parsed.is_empty() {
        vec!["general".to_string()]
    } else {
        parsed
    }
}

fn parse_payload(
    response: &super::HttpResponse,
    models: Vec<String>,
    uses_api_key: bool,
) -> Map<String, Value> {
    let Some(payload) = json_body(response).filter(|value| value.is_object()) else {
        let mut map = base(
            "minimax",
            "error",
            Some("Invalid MiniMax usage response".to_string()),
        );
        with_metadata(&mut map, json!({ "failureKind": "parse" }));
        return map;
    };
    let status_code = payload
        .get("base_resp")
        .and_then(|value| value.get("status_code"))
        .and_then(Value::as_i64);
    if let Some(code) = status_code.filter(|code| *code != 0) {
        if code == UNAUTHENTICATED_STATUS_CODE {
            return expired_credentials(uses_api_key);
        }
        let message = payload
            .get("base_resp")
            .and_then(|value| value.get("status_msg"))
            .and_then(Value::as_str)
            .unwrap_or("MiniMax returned an error");
        let mut map = base("minimax", "error", Some(message.to_string()));
        with_metadata(&mut map, json!({ "failureKind": "usage-unavailable" }));
        return map;
    }
    let snapshots: Vec<(String, Window, Option<Window>)> = payload
        .get("model_remains")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(usage_item).collect())
        .unwrap_or_default();
    let Some((_, session, weekly)) = select_snapshot(&snapshots, &models) else {
        let mut map = base(
            "minimax",
            "error",
            Some("MiniMax usage data for the configured model was not found".to_string()),
        );
        with_metadata(&mut map, json!({ "failureKind": "usage-unavailable" }));
        return map;
    };
    let mut map = base("minimax", "ok", None);
    with_window(&mut map, "session", &Some(*session));
    with_window(&mut map, "weekly", weekly);
    with_metadata(&mut map, json!({ "source": "web" }));
    map
}

pub fn fetch(params: &Value) -> Map<String, Value> {
    let endpoint = params
        .get("endpoint")
        .and_then(Value::as_str)
        .unwrap_or("overseas");
    let models = parse_models(params);
    let api_key = os_keychain::read_secret(API_KEY_ACCOUNT, Some(API_KEY_LEGACY_FILE), None)
        .ok()
        .flatten()
        .filter(|key| !key.trim().is_empty());
    let cookie = os_keychain::read_secret(COOKIE_ACCOUNT, Some(COOKIE_LEGACY_FILE), None)
        .ok()
        .flatten()
        .filter(|value| !value.trim().is_empty());
    let url = endpoint_url(endpoint);
    let uses_api_key = api_key.is_some();
    let (headers, timeout_secs) = match (&api_key, &cookie) {
        (Some(api_key), _) => (
            vec![
                ("Authorization".into(), format!("Bearer {api_key}")),
                ("Accept".into(), "application/json".into()),
            ],
            API_KEY_TIMEOUT_SECS,
        ),
        (None, Some(cookie)) => {
            let normalized = normalize_cookie(cookie);
            if cookie_value(&normalized, "_token").is_none() {
                let mut map = base(
                    "minimax",
                    "error",
                    Some(
                        "MiniMax auth cookie not found — paste a Cookie header with _token"
                            .to_string(),
                    ),
                );
                with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
                return map;
            }
            let mut headers = vec![
                ("Accept".into(), "application/json, text/plain, */*".into()),
                ("Accept-Language".into(), "en-US,en;q=0.9".into()),
                ("Referer".into(), referer(endpoint)),
                ("User-Agent".into(), browser_user_agent().into()),
                ("Cookie".into(), normalized.clone()),
            ];
            let group_id = params
                .get("groupId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .or_else(|| cookie_value(&normalized, "minimax_group_id_v2"));
            if let Some(group_id) = group_id {
                headers.push(("X-Group-Id".into(), group_id));
            }
            (headers, COOKIE_TIMEOUT_SECS)
        }
        (None, None) => {
            let mut map = base(
                "minimax",
                "unavailable",
                Some("MiniMax session cookie not configured".to_string()),
            );
            with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
            return map;
        }
    };
    match request(&Request {
        url,
        headers,
        body: None,
        timeout_secs,
    }) {
        Ok(response) if response.status == 401 || response.status == 403 => {
            expired_credentials(uses_api_key)
        }
        Ok(response) if !(200..300).contains(&response.status) => {
            let mut map = base(
                "minimax",
                "error",
                Some(format!("MiniMax usage fetch failed ({})", response.status)),
            );
            with_metadata(&mut map, json!({ "failureKind": "server" }));
            map
        }
        Ok(response) => parse_payload(&response, models, uses_api_key),
        Err(_) => {
            let mut map = base(
                "minimax",
                "error",
                Some("MiniMax usage fetch failed".to_string()),
            );
            with_metadata(&mut map, json!({ "failureKind": "network" }));
            map
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookie_headers_and_devtools_pairs() {
        assert_eq!(
            cookie_value("Cookie: _token=abc; other=1", "_token"),
            Some("abc".to_string())
        );
        assert_eq!(
            cookie_value(r#"_token : "abc"; x : 'y'"#, "_token"),
            Some("abc".to_string())
        );
        assert_eq!(normalize_cookie("_token = abc"), "_token=abc");
    }

    #[test]
    fn selects_configured_model_or_single_snapshot() {
        let window = Window::new(10.0, 300, None);
        let snapshots = vec![("general".to_string(), window, None)];
        assert!(select_snapshot(&snapshots, &["other".to_string()]).is_some());
        let two = vec![
            ("a".to_string(), window, None),
            ("b".to_string(), window, None),
        ];
        assert!(select_snapshot(&two, &["missing".to_string()]).is_none());
        assert_eq!(
            select_snapshot(&two, &["b".to_string()]).map(|(name, _, _)| name.clone()),
            Some("b".to_string())
        );
    }
}
