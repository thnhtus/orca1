//! Codex usage from the ChatGPT backend; the tokens live in `$CODEX_HOME/auth.json` (CLI-owned).

use super::{
    base, finite_number, json_body, parse_timestamp_ms, request, with_metadata, with_window,
    Request, Window,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;
// Older app-server builds drift the bucket length by a minute.
const DURATION_TOLERANCE_MINUTES: f64 = 1.0;

pub struct Tokens {
    pub access_token: String,
    pub account_id: Option<String>,
}

pub fn codex_home() -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .map(|value| PathBuf::from(value.to_string_lossy().trim().to_string()))
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| super::home_dir().join(".codex"))
}

pub fn read_tokens_at(home: &std::path::Path) -> Option<Tokens> {
    let raw = std::fs::read_to_string(home.join("auth.json")).ok()?;
    let parsed = serde_json::from_str::<Value>(&raw).ok()?;
    let tokens = parsed.get("tokens")?;
    let access_token = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?
        .to_string();
    let account_id = tokens
        .get("account_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    Some(Tokens {
        access_token,
        account_id,
    })
}

/// One backend window plus the duration it declared, if any.
struct Snapshot {
    used_percent: f64,
    window_duration_mins: Option<f64>,
    resets_at: Option<i64>,
}

fn snapshot(raw: Option<&Value>) -> Option<Snapshot> {
    let raw = raw?;
    if !raw.is_object() {
        return None;
    }
    let used_percent = finite_number(raw.get("used_percent").unwrap_or(&Value::Null))?;
    let window_duration_mins = raw
        .get("limit_window_seconds")
        .and_then(finite_number)
        .filter(|seconds| *seconds > 0.0)
        .map(|seconds| (seconds / 60.0).ceil());
    // Codex resets are epoch seconds.
    let resets_at = raw.get("reset_at").and_then(parse_timestamp_ms);
    Some(Snapshot {
        used_percent,
        window_duration_mins,
        resets_at,
    })
}

fn classify(snapshot: &Snapshot) -> Option<&'static str> {
    let duration = snapshot.window_duration_mins?;
    if (duration - SESSION_WINDOW_MINUTES as f64).abs() <= DURATION_TOLERANCE_MINUTES {
        return Some("session");
    }
    if (duration - WEEKLY_WINDOW_MINUTES as f64).abs() <= DURATION_TOLERANCE_MINUTES {
        return Some("weekly");
    }
    None
}

/// Picks the session/weekly pair; unknown durations keep the legacy primary/secondary mapping.
fn classify_windows(
    primary: Option<&Value>,
    secondary: Option<&Value>,
) -> (Option<Window>, Option<Window>) {
    let mut session: Option<Window> = None;
    let mut weekly: Option<Window> = None;
    for raw in [primary, secondary] {
        let Some(snapshot) = raw.and_then(|raw| snapshot(Some(raw))) else {
            continue;
        };
        match classify(&snapshot) {
            Some("session") if session.is_none() => {
                session = Some(Window::new(
                    snapshot.used_percent,
                    SESSION_WINDOW_MINUTES,
                    snapshot.resets_at,
                ));
            }
            Some("weekly") if weekly.is_none() => {
                weekly = Some(Window::new(
                    snapshot.used_percent,
                    WEEKLY_WINDOW_MINUTES,
                    snapshot.resets_at,
                ));
            }
            _ => {}
        }
    }
    if session.is_none() {
        if let Some(snapshot) = primary.and_then(|raw| snapshot(Some(raw))) {
            if classify(&snapshot).is_none() {
                session = Some(Window::new(
                    snapshot.used_percent,
                    SESSION_WINDOW_MINUTES,
                    snapshot.resets_at,
                ));
            }
        }
    }
    if weekly.is_none() {
        if let Some(snapshot) = secondary.and_then(|raw| snapshot(Some(raw))) {
            if classify(&snapshot).is_none() {
                weekly = Some(Window::new(
                    snapshot.used_percent,
                    WEEKLY_WINDOW_MINUTES,
                    snapshot.resets_at,
                ));
            }
        }
    }
    (session, weekly)
}

pub fn backend_headers(tokens: &Tokens) -> Vec<(String, String)> {
    let mut headers = vec![
        (
            "Authorization".into(),
            format!("Bearer {}", tokens.access_token),
        ),
        ("User-Agent".into(), "codex-cli".into()),
        ("OpenAI-Beta".into(), "codex-1".into()),
        ("originator".into(), "Codex Desktop".into()),
        ("Accept".into(), "application/json".into()),
    ];
    if let Some(account_id) = &tokens.account_id {
        headers.push(("ChatGPT-Account-Id".into(), account_id.clone()));
    }
    headers
}

fn reset_credits(raw: &Value) -> Option<Value> {
    let available = finite_number(raw.get("available_count").unwrap_or(&Value::Null))? as i64;
    let mut mapped = Map::new();
    mapped.insert("availableCount".into(), json!(available));
    if let Some(total) = raw.get("total_earned_count").and_then(finite_number) {
        mapped.insert("totalEarnedCount".into(), json!(total as i64));
    }
    if let Some(credits) = raw.get("credits").and_then(Value::as_array) {
        let entries: Vec<Value> = credits
            .iter()
            .map(|credit| {
                json!({
                    "status": credit.get("status").and_then(Value::as_str).unwrap_or("unknown").to_lowercase(),
                    "expiresAt": credit.get("expires_at").and_then(parse_timestamp_ms),
                    "grantedAt": credit.get("granted_at").and_then(parse_timestamp_ms),
                })
            })
            .collect();
        let next_expiry = entries
            .iter()
            .filter(|entry| entry["status"] == json!("available"))
            .filter_map(|entry| entry["expiresAt"].as_i64())
            .min();
        mapped.insert("credits".into(), json!(entries));
        if let Some(next_expiry) = next_expiry {
            mapped.insert("nextExpiresAt".into(), json!(next_expiry));
        }
    }
    Some(Value::Object(mapped))
}

pub fn fetch() -> Map<String, Value> {
    fetch_at(&codex_home())
}

pub fn fetch_at(home: &std::path::Path) -> Map<String, Value> {
    let Some(tokens) = read_tokens_at(home) else {
        let mut map = base(
            "codex",
            "unavailable",
            Some("Not signed in to Codex".to_string()),
        );
        with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
        return map;
    };
    let req = Request {
        url: USAGE_URL.to_string(),
        headers: backend_headers(&tokens),
        body: None,
        timeout_secs: 10,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => {
            let mut map = base(
                "codex",
                "error",
                Some("Codex usage request failed".to_string()),
            );
            with_metadata(&mut map, json!({ "failureKind": "network" }));
            return map;
        }
    };
    if response.status == 401 {
        let mut map = base(
            "codex",
            "error",
            Some(format!("GET {USAGE_URL} failed: 401 Unauthorized")),
        );
        with_metadata(
            &mut map,
            json!({ "source": "web", "failureKind": "stale-token" }),
        );
        return map;
    }
    if !(200..300).contains(&response.status) {
        let mut map = base(
            "codex",
            "error",
            Some(format!(
                "Codex usage request failed (HTTP {})",
                response.status
            )),
        );
        with_metadata(
            &mut map,
            json!({ "source": "web", "failureKind": "server" }),
        );
        return map;
    }
    let Some(payload) = json_body(&response) else {
        let mut map = base(
            "codex",
            "error",
            Some("Codex usage response could not be parsed".to_string()),
        );
        with_metadata(&mut map, json!({ "source": "web", "failureKind": "parse" }));
        return map;
    };
    // A payload without a plan type carries no usable reading.
    let Some(plan_type) = payload.get("plan_type").and_then(Value::as_str) else {
        let mut map = base(
            "codex",
            "unavailable",
            Some("Codex did not report a plan for this account".to_string()),
        );
        with_metadata(
            &mut map,
            json!({ "source": "web", "failureKind": "usage-unavailable" }),
        );
        return map;
    };
    let rate_limit = payload.get("rate_limit");
    let (session, weekly) = classify_windows(
        rate_limit.and_then(|value| value.get("primary_window")),
        rate_limit.and_then(|value| value.get("secondary_window")),
    );
    // Workspace seats cap monthly spend instead; only binds when no plan window exists.
    let monthly = if session.is_none() && weekly.is_none() {
        payload
            .pointer("/spend_control/individual_limit")
            .and_then(|limit| {
                let remaining =
                    finite_number(limit.get("remaining_percent").unwrap_or(&Value::Null))?;
                Some(Window::new(
                    100.0 - remaining,
                    MONTHLY_WINDOW_MINUTES,
                    limit.get("reset_at").and_then(parse_timestamp_ms),
                ))
            })
    } else {
        None
    };
    let mut map = base("codex", "ok", None);
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "monthly", &monthly);
    map.insert("planType".into(), json!(plan_type));
    if let Some(credits) = payload
        .get("rate_limit_reset_credits")
        .and_then(reset_credits)
    {
        map.insert("rateLimitResetCredits".into(), credits);
    }
    with_metadata(&mut map, json!({ "source": "web" }));
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_declared_duration() {
        let primary =
            json!({ "used_percent": 12, "limit_window_seconds": 18000, "reset_at": 1_796_378_400 });
        let secondary = json!({ "used_percent": 40, "limit_window_seconds": 604800 });
        let (session, weekly) = classify_windows(Some(&primary), Some(&secondary));
        let session = session.unwrap();
        assert!((session.used_percent - 12.0).abs() < f64::EPSILON);
        assert_eq!(session.window_minutes, SESSION_WINDOW_MINUTES);
        assert_eq!(session.resets_at, Some(1_796_378_400_000));
        assert_eq!(weekly.unwrap().window_minutes, WEEKLY_WINDOW_MINUTES);
    }

    #[test]
    fn keeps_legacy_mapping_for_unknown_durations() {
        let primary = json!({ "used_percent": 5 });
        let (session, weekly) = classify_windows(Some(&primary), None);
        assert!((session.unwrap().used_percent - 5.0).abs() < f64::EPSILON);
        assert!(weekly.is_none());
    }

    #[test]
    fn maps_reset_credits_with_next_expiry() {
        let credits = reset_credits(&json!({
            "available_count": 2,
            "total_earned_count": 3,
            "credits": [
                { "status": "AVAILABLE", "expires_at": "2026-12-10T00:00:00Z" },
                { "status": "available", "expires_at": "2026-12-08T00:00:00Z" }
            ]
        }))
        .unwrap();
        assert_eq!(credits["availableCount"], json!(2));
        assert_eq!(credits["nextExpiresAt"], json!(1_796_688_000_000i64));
    }
}
