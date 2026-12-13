//! OpenCode Go (Zen) usage from `https://opencode.ai/zen/go/v1/usage`; the key comes from
//! Orca's settings store or `OPENCODE_API_KEY`, never from a browser session here.

use super::{
    base, finite_number, json_body, now_ms, parse_timestamp_ms, request, with_metadata,
    with_window, Request, Window,
};
use crate::os_keychain;
use serde_json::{json, Map, Value};

const USAGE_URL: &str = "https://opencode.ai/zen/go/v1/usage";
const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;
const API_TIMEOUT_SECS: u64 = 15;
const MAX_PAYLOAD_BYTES: usize = 1_000_000;

fn resolve_key() -> Option<(String, &'static str)> {
    if let Ok(Some(key)) =
        os_keychain::read_secret("opencode-go-api-key", Some("opencode-go-api-key"), None)
    {
        let key = key.trim().to_string();
        if !key.is_empty() {
            return Some((key, "settings"));
        }
    }
    let key = std::env::var("OPENCODE_API_KEY").ok()?.trim().to_string();
    if key.is_empty() {
        None
    } else {
        Some((key, "environment"))
    }
}

fn error_map(message: &str, failure_kind: &str, tier: &str) -> Map<String, Value> {
    let mut map = base("opencode-go", "error", Some(message.to_string()));
    with_metadata(
        &mut map,
        json!({ "source": "web", "failureKind": failure_kind, "authProvenance": tier }),
    );
    map
}

fn no_subscription(tier: &str) -> Map<String, Value> {
    let mut map = base(
        "opencode-go",
        "error",
        Some("OpenCode Go subscription is not active".to_string()),
    );
    with_metadata(
        &mut map,
        json!({
            "source": "web",
            "failureKind": "no-subscription",
            "authProvenance": tier
        }),
    );
    map
}

fn meter_to_window(meter: Option<&Value>, window_minutes: i64) -> Option<Window> {
    let meter = meter?;
    let percent = finite_number(meter.get("percent")?)?;
    Some(Window::new(
        percent,
        window_minutes,
        parse_timestamp_ms(meter.get("resetsAt").unwrap_or(&Value::Null)),
    ))
}

fn stamp_ages(map: &mut Map<String, Value>) {
    if let Some(age_ms) = map.get("updatedAt").and_then(Value::as_i64) {
        map.insert("stampAgeMs".into(), json!((now_ms() - age_ms).max(0)));
    }
}

pub fn fetch() -> Map<String, Value> {
    let Some((api_key, tier)) = resolve_key() else {
        return base(
            "opencode-go",
            "unavailable",
            Some("OpenCode Go API key is not configured".to_string()),
        );
    };
    let req = Request {
        url: USAGE_URL.into(),
        headers: vec![
            ("Authorization".into(), format!("Bearer {api_key}")),
            ("Accept".into(), "application/json".into()),
        ],
        body: None,
        timeout_secs: API_TIMEOUT_SECS,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => return error_map("OpenCode Go usage request failed", "network", tier),
    };
    if response.status == 401 || response.status == 403 {
        return error_map("OpenCode Go API key is rejected", "stale-token", tier);
    }
    if response.body.len() > MAX_PAYLOAD_BYTES {
        return error_map("OpenCode Go usage response is too large", "parse", tier);
    }
    if !(200..300).contains(&response.status) {
        return error_map(
            &format!("OpenCode Go usage request failed ({})", response.status),
            "server",
            tier,
        );
    }
    let Some(payload) = json_body(&response) else {
        return error_map("Could not parse OpenCode Go usage response", "parse", tier);
    };
    if let Some(kind) = payload
        .get("error")
        .and_then(|value| value.get("type"))
        .and_then(Value::as_str)
    {
        let failure_kind = match kind {
            "AuthError" => "stale-token",
            "EntitlementError" | "NoSubscriptionError" => "no-subscription",
            _ => "server",
        };
        if failure_kind == "no-subscription" {
            return no_subscription(tier);
        }
        return error_map(
            "OpenCode Go subscription could not be read",
            failure_kind,
            tier,
        );
    }
    let usage = payload.get("usage");
    let session = meter_to_window(
        usage.and_then(|value| value.get("rolling")),
        SESSION_WINDOW_MINUTES,
    );
    let weekly = meter_to_window(
        usage.and_then(|value| value.get("weekly")),
        WEEKLY_WINDOW_MINUTES,
    );
    let monthly = meter_to_window(
        usage.and_then(|value| value.get("monthly")),
        MONTHLY_WINDOW_MINUTES,
    );
    if session.is_none() && weekly.is_none() {
        return error_map(
            "OpenCode Go usage response contained no usable limits",
            "parse",
            tier,
        );
    }
    let mut map = base("opencode-go", "ok", None);
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "monthly", &monthly);
    with_metadata(
        &mut map,
        json!({ "source": "web", "credentialSource": "api-key", "authProvenance": tier }),
    );
    stamp_ages(&mut map);
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_usage_meters() {
        let payload: Value = serde_json::from_str(
            r#"{"usage":{"rolling":{"percent":25,"resetsAt":"2026-12-04T10:00:00Z"},"weekly":{"percent":50,"resetsAt":"2026-12-07T00:00:00Z"},"monthly":{"percent":75,"resetsAt":"2027-01-01T00:00:00Z"}}}"#,
        )
        .unwrap();
        let usage = payload.get("usage").unwrap();
        let session = meter_to_window(usage.get("rolling"), SESSION_WINDOW_MINUTES).unwrap();
        assert_eq!(session.used_percent, 25.0);
        assert_eq!(session.window_minutes, 300);
        assert_eq!(session.resets_at, Some(1_796_378_400_000));
        let weekly = meter_to_window(usage.get("weekly"), WEEKLY_WINDOW_MINUTES).unwrap();
        assert_eq!(weekly.window_minutes, 10_080);
        let monthly = meter_to_window(usage.get("monthly"), MONTHLY_WINDOW_MINUTES).unwrap();
        assert_eq!(monthly.used_percent, 75.0);
    }

    #[test]
    fn rejects_missing_percent() {
        assert!(meter_to_window(Some(&json!({"resetsAt": "x"})), 300).is_none());
        assert!(meter_to_window(None, 300).is_none());
    }
}
