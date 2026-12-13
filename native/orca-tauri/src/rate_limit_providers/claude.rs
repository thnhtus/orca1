//! Claude OAuth usage: reads the Claude Code login the CLI owns, then polls Anthropic's
//! `/api/oauth/usage`. Orca never refreshes or writes that token.

use super::{
    base, finite_number, json_body, parse_timestamp_ms, request, with_metadata, with_window,
    HttpResponse, Request, Window,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const OAUTH_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const KEYCHAIN_SERVICE: &str = "Claude Code-credentials";
const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;

#[derive(Default)]
pub struct Credentials {
    pub token: Option<String>,
    pub plan_type: Option<String>,
    /// Keychain item existed but could not be read (locked, denied).
    pub keychain_unavailable: bool,
    pub source: &'static str,
}

fn claude_config_dir() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(|value| PathBuf::from(value.to_string_lossy().trim().to_string()))
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| super::home_dir().join(".claude"))
}

fn keychain_account() -> String {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let valid = !raw.is_empty()
        && raw.len() <= 128
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if valid {
        raw
    } else {
        "claude-code-user".to_string()
    }
}

fn read_keychain_credentials() -> Option<String> {
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            &keychain_account(),
            "-w",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// `max_20x` refinement: the tier only refines a Max plan, it never names one alone.
fn tier_multiplier(tier: &str) -> Option<String> {
    // Mirrors `/(?:^|_)max_(\d+x)$/i`: the digits must run to the end of the tier.
    let trimmed = tier.trim();
    let lower = trimmed.to_ascii_lowercase();
    let index = lower.rfind("max_")?;
    if index > 0 && lower.as_bytes()[index - 1] != b'_' {
        return None;
    }
    let rest = &trimmed[index + 4..];
    let digits = rest.get(..rest.len().saturating_sub(1))?;
    if rest.ends_with('x') && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return Some(rest.to_ascii_lowercase());
    }
    None
}

fn read_plan_type(oauth: &Value) -> Option<String> {
    let plan = oauth
        .get("subscriptionType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?;
    let multiplier = oauth
        .get("rateLimitTier")
        .and_then(Value::as_str)
        .and_then(tier_multiplier);
    if plan.eq_ignore_ascii_case("max") {
        if let Some(multiplier) = multiplier {
            return Some(format!("max_{multiplier}"));
        }
    }
    Some(plan.to_string())
}

fn parse_credentials(raw: &str, source: &'static str) -> Credentials {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return Credentials {
            source,
            ..Credentials::default()
        };
    };
    let oauth = parsed.get("claudeAiOauth").cloned().unwrap_or(Value::Null);
    let token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    Credentials {
        token,
        plan_type: read_plan_type(&oauth),
        keychain_unavailable: false,
        source,
    }
}

/// Keychain first (macOS), then `~/.claude/.credentials.json`; a readable token always wins.
pub fn read_credentials() -> Credentials {
    let keychain = if cfg!(target_os = "macos") {
        match read_keychain_credentials() {
            Some(raw) => {
                let mut credentials = parse_credentials(&raw, "keychain");
                credentials.keychain_unavailable = false;
                credentials
            }
            None => Credentials {
                keychain_unavailable: true,
                source: "none",
                ..Credentials::default()
            },
        }
    } else {
        Credentials {
            source: "none",
            ..Credentials::default()
        }
    };
    if keychain.token.is_some() {
        return keychain;
    }
    let file_path = claude_config_dir().join(".credentials.json");
    match std::fs::read_to_string(file_path) {
        Ok(raw) => {
            let file = parse_credentials(&raw, "credentials-file");
            if file.token.is_some() {
                return file;
            }
            if keychain.keychain_unavailable || keychain.token.is_some() {
                return keychain;
            }
            file
        }
        Err(_) => keychain,
    }
}

fn window_from(raw: Option<&Value>, window_minutes: i64) -> Option<Window> {
    let raw = raw?;
    if !raw.is_object() {
        return None;
    }
    let used = finite_number(raw.get("utilization").unwrap_or(&Value::Null))
        .or_else(|| finite_number(raw.get("used_percentage").unwrap_or(&Value::Null)))?;
    let resets_at = raw.get("resets_at").and_then(parse_timestamp_ms);
    Some(Window::new(used, window_minutes, resets_at))
}

fn money_major(money: &Value) -> Option<f64> {
    if let Some(number) = finite_number(money) {
        return Some(number);
    }
    let amount = finite_number(money.get("amount_minor")?)?;
    let exponent = finite_number(money.get("exponent").unwrap_or(&json!(2)))? as i32;
    if !(0..=6).contains(&exponent) {
        return None;
    }
    Some(amount / 10f64.powi(exponent))
}

fn extra_usage(payload: &Value) -> Option<Value> {
    if let Some(spend) = payload.get("spend").filter(|value| value.is_object()) {
        let spent = money_major(spend.get("used").unwrap_or(&Value::Null));
        let limit = money_major(spend.get("limit").unwrap_or(&Value::Null))
            .or_else(|| money_major(spend.get("cap")?.get("money")?));
        let balance = money_major(spend.get("balance").unwrap_or(&Value::Null));
        if limit.is_some() || balance.is_some() {
            let percent =
                finite_number(spend.get("percent").unwrap_or(&Value::Null)).or_else(|| {
                    match (spent, limit) {
                        (Some(spent), Some(limit)) if limit > 0.0 => Some(spent / limit * 100.0),
                        _ => None,
                    }
                });
            let currency = spend
                .get("used")
                .and_then(|value| value.get("currency"))
                .or_else(|| spend.get("limit").and_then(|value| value.get("currency")))
                .and_then(Value::as_str)
                .unwrap_or("USD");
            return Some(json!({
                "unit": "currency",
                "currencyCode": currency.trim(),
                "enabled": spend.get("enabled").and_then(Value::as_bool).unwrap_or(false),
                "disabledReason": spend.get("disabled_reason").and_then(Value::as_str),
                "balance": balance,
                "spent": spent,
                "spendLimit": limit,
                "spentPercent": percent.map(|value| value.clamp(0.0, 100.0)),
                "resetsAt": Value::Null,
            }));
        }
    }
    let extra = payload.get("extra_usage")?;
    let limit = finite_number(extra.get("monthly_limit").unwrap_or(&Value::Null));
    let spent = finite_number(extra.get("used_credits").unwrap_or(&Value::Null));
    let limit = limit?;
    let percent = match (spent, limit) {
        (Some(spent), limit) if limit > 0.0 => Some(spent / limit * 100.0),
        _ => finite_number(extra.get("utilization").unwrap_or(&Value::Null)),
    };
    Some(json!({
        "unit": "currency",
        "currencyCode": extra.get("currency").and_then(Value::as_str).unwrap_or("USD").trim(),
        "enabled": extra.get("is_enabled").and_then(Value::as_bool).unwrap_or(false),
        "disabledReason": extra.get("disabled_reason").and_then(Value::as_str),
        "balance": Value::Null,
        "spent": spent,
        "spendLimit": limit,
        "spentPercent": percent.map(|value| value.clamp(0.0, 100.0)),
        "resetsAt": Value::Null,
    }))
}

fn spend_limit_window(extra: Option<&Value>) -> Option<Window> {
    let extra = extra?;
    if extra.get("unit").and_then(Value::as_str) != Some("currency") {
        return None;
    }
    let percent = finite_number(extra.get("spentPercent").unwrap_or(&Value::Null))?;
    let limit = finite_number(extra.get("spendLimit").unwrap_or(&Value::Null))?;
    if limit <= 0.0 {
        return None;
    }
    Some(Window::new(percent, MONTHLY_WINDOW_MINUTES, None))
}

/// Scoped weekly windows name their model; only the Fable one is a separate meter.
fn fable_weekly(payload: &Value) -> Option<Window> {
    if let Some(limits) = payload.get("limits").and_then(Value::as_array) {
        for limit in limits {
            if limit.get("kind").and_then(Value::as_str) != Some("weekly_scoped") {
                continue;
            }
            let name = limit
                .pointer("/scope/model/display_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if name == "fable" {
                let scoped = json!({
                    "used_percentage": limit.get("percent").cloned().unwrap_or(Value::Null),
                    "resets_at": limit.get("resets_at").cloned().unwrap_or(Value::Null),
                });
                return window_from(Some(&scoped), WEEKLY_WINDOW_MINUTES);
            }
        }
    }
    for key in ["fable_weekly", "fable_seven_day", "seven_day_fable"] {
        if let Some(window) = window_from(payload.get(key), WEEKLY_WINDOW_MINUTES) {
            return Some(window);
        }
    }
    None
}

fn error_message(response: &HttpResponse) -> String {
    if response.status == 429 {
        return "Claude usage is rate limited right now.".to_string();
    }
    if let Some(payload) = json_body(response) {
        if let Some(message) = payload
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            return message.to_string();
        }
    }
    format!("OAuth API returned {}", response.status)
}

fn failure(status: &str, error: &str, failure_kind: &str) -> Map<String, Value> {
    let mut map = base("claude", status, Some(error.to_string()));
    with_metadata(
        &mut map,
        json!({ "failureKind": failure_kind, "attemptedSources": ["oauth"] }),
    );
    map
}

pub fn fetch() -> Map<String, Value> {
    let credentials = read_credentials();
    let Some(token) = credentials.token else {
        let error = if credentials.keychain_unavailable {
            "Unable to read the Claude login from the macOS Keychain"
        } else {
            "Not signed in to Claude Code — run claude to sign in"
        };
        let kind = if credentials.keychain_unavailable {
            "keychain-unavailable"
        } else {
            "missing-credentials"
        };
        return failure("unavailable", error, kind);
    };
    let req = Request {
        url: OAUTH_USAGE_URL.to_string(),
        headers: vec![
            ("Authorization".into(), format!("Bearer {token}")),
            ("anthropic-beta".into(), "oauth-2025-04-20".into()),
            ("User-Agent".into(), "claude-code/2.1.0".into()),
            ("Accept".into(), "application/json".into()),
        ],
        body: None,
        timeout_secs: 10,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => return failure("error", "Claude usage request failed", "network"),
    };
    if !(200..300).contains(&response.status) {
        let failure_kind = match response.status {
            401 => "stale-token",
            403 => {
                if error_message(&response).contains("user:profile") {
                    "missing-scope"
                } else {
                    "stale-token"
                }
            }
            429 => "rate-limited",
            status if status >= 500 => "server",
            _ => "usage-unavailable",
        };
        return failure("error", &error_message(&response), failure_kind);
    }
    let Some(payload) = json_body(&response) else {
        return failure(
            "error",
            "Claude usage response could not be parsed",
            "parse",
        );
    };
    let session = window_from(payload.get("five_hour"), SESSION_WINDOW_MINUTES);
    let weekly = window_from(payload.get("seven_day"), WEEKLY_WINDOW_MINUTES);
    let extra = extra_usage(&payload);
    let mut map = base("claude", "ok", None);
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "fableWeekly", &fable_weekly(&payload));
    // Overage only binds when no plan window exists; there spend is the account's limit.
    let monthly = if session.is_none() && weekly.is_none() {
        spend_limit_window(extra.as_ref())
    } else {
        None
    };
    with_window(&mut map, "monthly", &monthly);
    if let Some(extra) = extra {
        map.insert("extraUsage".into(), extra);
    }
    if let Some(plan_type) = credentials.plan_type {
        map.insert("planType".into(), json!(plan_type));
    }
    with_metadata(
        &mut map,
        json!({
            "source": "oauth",
            "credentialSource": credentials.source,
            "attemptedSources": ["oauth"],
            "lastSuccessfulSource": "oauth",
        }),
    );
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_plan_type_from_tier() {
        assert_eq!(
            read_plan_type(
                &json!({"subscriptionType": "max", "rateLimitTier": "default_claude_max_20x"})
            ),
            Some("max_20x".to_string())
        );
        assert_eq!(
            read_plan_type(&json!({"subscriptionType": "pro"})),
            Some("pro".to_string())
        );
        assert_eq!(read_plan_type(&json!({})), None);
    }

    #[test]
    fn parses_credentials_json() {
        let credentials = parse_credentials(
            r#"{"claudeAiOauth":{"accessToken":"tok","subscriptionType":"max"}}"#,
            "credentials-file",
        );
        assert_eq!(credentials.token.as_deref(), Some("tok"));
        assert_eq!(credentials.plan_type.as_deref(), Some("max"));
        assert!(parse_credentials("{nope", "x").token.is_none());
    }

    #[test]
    fn maps_windows_and_currency_extra_usage() {
        let payload = json!({
            "five_hour": { "utilization": 42.5, "resets_at": "2026-12-04T15:00:00Z" },
            "seven_day": { "used_percentage": 7 }
        });
        let session = window_from(payload.get("five_hour"), SESSION_WINDOW_MINUTES).unwrap();
        assert!((session.used_percent - 42.5).abs() < f64::EPSILON);
        assert_eq!(session.resets_at, Some(1_796_396_400_000));
        let weekly = window_from(payload.get("seven_day"), WEEKLY_WINDOW_MINUTES).unwrap();
        assert_eq!(weekly.resets_at, None);
        let extra = extra_usage(&json!({
            "spend": { "used": { "amount_minor": 200000, "currency": "USD", "exponent": 2 },
                       "limit": { "amount_minor": 500000, "currency": "USD", "exponent": 2 },
                       "enabled": true }
        }))
        .unwrap();
        assert_eq!(extra["spentLimit"], Value::Null);
        assert!((extra["spent"].as_f64().unwrap() - 2000.0).abs() < f64::EPSILON);
        assert!((extra["spentPercent"].as_f64().unwrap() - 40.0).abs() < f64::EPSILON);
        let monthly = spend_limit_window(Some(&extra)).unwrap();
        assert!((monthly.used_percent - 40.0).abs() < f64::EPSILON);
        assert_eq!(monthly.window_minutes, MONTHLY_WINDOW_MINUTES);
    }

    #[test]
    fn finds_scoped_fable_window() {
        let payload = json!({
            "limits": [
                { "kind": "weekly_scoped", "percent": 12,
                  "scope": { "model": { "display_name": "Fable" } } }
            ]
        });
        let fable = fable_weekly(&payload).unwrap();
        assert!((fable.used_percent - 12.0).abs() < f64::EPSILON);
    }
}
