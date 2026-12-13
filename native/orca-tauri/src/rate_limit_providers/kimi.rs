//! Kimi Code usage. `config.toml` selects which credential slot (and base URL) the CLI uses, so the
//! host reads the same slot instead of guessing. The CLI owns refreshing that token.

use super::{
    base, finite_number, json_body, parse_timestamp_ms, request, with_metadata, with_window,
    Request, Window,
};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const DEFAULT_OAUTH_HOST: &str = "https://auth.kimi.com";
const DEFAULT_BASE_URL: &str = "https://api.kimi.com/coding/v1";
const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;

fn kimi_home() -> PathBuf {
    std::env::var_os("KIMI_CODE_HOME")
        .map(|value| PathBuf::from(value.to_string_lossy().trim().to_string()))
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| super::home_dir().join(".kimi-code"))
}

fn strip_trailing_slashes(value: &str) -> String {
    value.trim_end_matches('/').to_string()
}

/// Reads the two fields the CLI uses from `[providers."managed:kimi-code"]`, including `oauth`
/// inline-table form. Values may be quoted or bare.
fn managed_provider(config_toml: &str) -> (Option<String>, Option<String>) {
    let mut base_url = None;
    let mut oauth_host = None;
    let mut in_section = false;
    for line in config_toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_section = trimmed.contains("managed:kimi-code");
            continue;
        }
        if !in_section {
            continue;
        }
        for (key, slot) in [("base_url", &mut base_url), ("oauth_host", &mut oauth_host)] {
            if let Some(rest) = trimmed.strip_prefix(key) {
                let Some(value) = rest.trim_start().strip_prefix('=') else {
                    continue;
                };
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    *slot = Some(value.to_string());
                }
            }
        }
    }
    (base_url, oauth_host)
}

fn env_override(name: &str) -> Option<Option<String>> {
    std::env::var(name)
        .ok()
        .map(|value| Some(strip_trailing_slashes(&value)))
}

struct RuntimeAuth {
    token_name: String,
    usage_url: String,
}

/// Mirrors the CLI: effective host/base URL (not stale `oauth.key`) pick the credential file.
fn resolve_runtime_auth(config_toml: &str) -> RuntimeAuth {
    let (provider_base, provider_oauth) = managed_provider(config_toml);
    let env_base = env_override("KIMI_CODE_BASE_URL");
    let env_oauth =
        env_override("KIMI_CODE_OAUTH_HOST").or_else(|| env_override("KIMI_OAUTH_HOST"));
    let has_env_override = env_base.is_some() || env_oauth.is_some();
    let base_url = env_base.flatten().or(provider_base);
    let oauth_host = if has_env_override {
        env_oauth.flatten()
    } else {
        provider_oauth
    };
    let effective_host =
        strip_trailing_slashes(oauth_host.as_deref().unwrap_or(DEFAULT_OAUTH_HOST));
    let effective_host = effective_host.trim().to_string();
    let effective_base = strip_trailing_slashes(base_url.as_deref().unwrap_or(DEFAULT_BASE_URL));
    let is_shared = effective_host == DEFAULT_OAUTH_HOST && effective_base == DEFAULT_BASE_URL;
    let token_name = if is_shared {
        "kimi-code".to_string()
    } else {
        // Key order matters: the CLI hashes JSON.stringify({ oauthHost, baseUrl }).
        let scope = json!({ "oauthHost": effective_host, "baseUrl": effective_base }).to_string();
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(scope.as_bytes());
        let hex: String = digest
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("kimi-code-env-{hex}")
    };
    RuntimeAuth {
        token_name,
        usage_url: format!("{effective_base}/usages"),
    }
}

fn read_credentials_file(path: &Path) -> Option<(String, Option<i64>)> {
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed = serde_json::from_str::<Value>(&raw).ok()?;
    let token = parsed
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_string();
    // Kimi writes epoch seconds.
    let expires_at = parsed.get("expires_at").and_then(finite_number);
    Some((token, expires_at.map(|value| value as i64)))
}

fn read_token(runtime: &RuntimeAuth) -> Option<(String, Option<i64>)> {
    let home = kimi_home();
    read_credentials_file(
        &home
            .join("credentials")
            .join(format!("{}.json", runtime.token_name)),
    )
    .or_else(|| read_credentials_file(&home.join("credentials").join("kimi-code.json")))
}

fn window_from_detail(detail: &Value, window_minutes: i64) -> Option<Window> {
    if !detail.is_object() {
        return None;
    }
    let limit = finite_number(detail.get("limit").unwrap_or(&Value::Null))?;
    if limit <= 0.0 {
        return None;
    }
    let used = match finite_number(detail.get("used").unwrap_or(&Value::Null)) {
        Some(used) => used,
        None => {
            let remaining = finite_number(detail.get("remaining").unwrap_or(&Value::Null))?;
            limit - remaining
        }
    };
    let resets_at = detail
        .get("resetTime")
        .or_else(|| detail.get("resetAt"))
        .and_then(parse_timestamp_ms);
    Some(Window::new(used / limit * 100.0, window_minutes, resets_at))
}

fn duration_minutes(window: &Value) -> Option<i64> {
    let duration = finite_number(window.get("duration").unwrap_or(&Value::Null))?;
    let unit = window
        .get("timeUnit")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_uppercase();
    let minutes = if unit.contains("MINUTE") {
        duration
    } else if unit.contains("HOUR") {
        duration * 60.0
    } else if unit.contains("DAY") {
        duration * 1_440.0
    } else if unit.contains("SECOND") {
        duration / 60.0
    } else {
        duration
    };
    Some(minutes.round() as i64)
}

fn ratio_window(entry: &Value, window_minutes: i64) -> Option<Window> {
    let ratio = finite_number(entry.get("used_ratio").unwrap_or(&Value::Null))?;
    let resets_at = entry.get("reset_time").and_then(parse_timestamp_ms);
    Some(Window::new(ratio * 100.0, window_minutes, resets_at))
}

/// Top-level `usage` is the weekly pool; `limits[]` carries the shorter rolling windows.
fn map_usage(payload: &Value) -> (Option<Window>, Option<Window>, Option<Window>) {
    let weekly = window_from_detail(
        payload.get("usage").unwrap_or(&Value::Null),
        WEEKLY_WINDOW_MINUTES,
    );
    let mut session: Option<Window> = None;
    for limit in payload
        .get("limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let minutes = limit
            .get("window")
            .and_then(duration_minutes)
            .unwrap_or(SESSION_WINDOW_MINUTES);
        let Some(mapped) = window_from_detail(limit.get("detail").unwrap_or(&Value::Null), minutes)
        else {
            continue;
        };
        // Prefer the window closest to a 5h session; otherwise keep the first seen.
        let closer = session.as_ref().is_none_or(|current: &Window| {
            (minutes - SESSION_WINDOW_MINUTES).abs()
                < (current.window_minutes - SESSION_WINDOW_MINUTES).abs()
        });
        if closer {
            session = Some(mapped);
        }
    }
    // Current plans report the monthly pool as a 0..1 ratio.
    let monthly = payload
        .pointer("/usages/limit_month_total")
        .and_then(|entry| ratio_window(entry, MONTHLY_WINDOW_MINUTES));
    (session, weekly, monthly)
}

fn expired_message() -> String {
    "Kimi session expired — run kimi on the computer running Orca, then retry usage.".to_string()
}

pub fn fetch() -> Map<String, Value> {
    let home = kimi_home();
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
    let runtime = resolve_runtime_auth(&config);
    let Some((token, expires_at_epoch_seconds)) = read_token(&runtime) else {
        let mut map = base(
            "kimi",
            "unavailable",
            Some("Not signed in to Kimi Code".to_string()),
        );
        with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
        return map;
    };
    // Leave expiry skew for requests in flight; the CLI refreshes on next use.
    if let Some(expires_at) = expires_at_epoch_seconds {
        if expires_at - (super::now_ms() / 1000) <= 5 {
            let mut map = base("kimi", "error", Some(expired_message()));
            with_metadata(
                &mut map,
                json!({ "failureKind": "delegated-refresh-required", "source": "oauth" }),
            );
            return map;
        }
    }
    let req = Request {
        url: runtime.usage_url,
        headers: vec![
            ("Authorization".into(), format!("Bearer {token}")),
            ("Accept".into(), "application/json".into()),
        ],
        body: None,
        timeout_secs: 10,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => {
            let mut map = base(
                "kimi",
                "error",
                Some("Kimi usage request failed".to_string()),
            );
            with_metadata(
                &mut map,
                json!({ "source": "oauth", "failureKind": "network" }),
            );
            return map;
        }
    };
    if !(200..300).contains(&response.status) {
        let mut map = base(
            "kimi",
            "error",
            Some(format!(
                "Kimi usage request failed (HTTP {})",
                response.status
            )),
        );
        with_metadata(
            &mut map,
            json!({ "source": "oauth", "failureKind": "server" }),
        );
        return map;
    }
    let Some(payload) = json_body(&response) else {
        let mut map = base(
            "kimi",
            "error",
            Some("Kimi usage response could not be parsed".to_string()),
        );
        with_metadata(
            &mut map,
            json!({ "source": "oauth", "failureKind": "parse" }),
        );
        return map;
    };
    let (session, weekly, monthly) = map_usage(&payload);
    let has_window = session.is_some() || weekly.is_some() || monthly.is_some();
    let mut map = base(
        "kimi",
        if has_window { "ok" } else { "error" },
        (!has_window).then(|| "Kimi usage response did not include quota windows".to_string()),
    );
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "monthly", &monthly);
    with_metadata(&mut map, json!({ "source": "oauth" }));
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_shared_defaults_to_the_plain_credential_name() {
        let auth = resolve_runtime_auth("");
        assert_eq!(auth.token_name, "kimi-code");
        assert_eq!(auth.usage_url, "https://api.kimi.com/coding/v1/usages");
    }

    #[test]
    fn scopes_the_credential_name_to_a_custom_base_url() {
        let config = "[providers.\"managed:kimi-code\"]\nbase_url = \"https://example.test/v1\"\n";
        let auth = resolve_runtime_auth(config);
        assert!(
            auth.token_name.starts_with("kimi-code-env-"),
            "{}",
            auth.token_name
        );
        assert_eq!(auth.usage_url, "https://example.test/v1/usages");
    }

    #[test]
    fn maps_weekly_usage_and_monthly_ratio() {
        let (session, weekly, monthly) = map_usage(&json!({
            "usage": { "limit": "1000", "used": "250" },
            "limits": [
                { "window": { "duration": 5, "timeUnit": "HOUR" },
                  "detail": { "limit": "100", "remaining": "90" } }
            ],
            "usages": { "limit_month_total": { "used_ratio": "0.1" } }
        }));
        assert_eq!(session.unwrap().window_minutes, SESSION_WINDOW_MINUTES);
        assert!((session.unwrap().used_percent - 10.0).abs() < f64::EPSILON);
        assert!((weekly.unwrap().used_percent - 25.0).abs() < f64::EPSILON);
        assert!((monthly.unwrap().used_percent - 10.0).abs() < f64::EPSILON);
    }

    #[test]
    fn reports_no_windows_when_the_response_is_empty() {
        let (session, weekly, monthly) = map_usage(&json!({}));
        assert!(session.is_none() && weekly.is_none() && monthly.is_none());
    }
}
