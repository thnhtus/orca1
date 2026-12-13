//! Grok (xAI) credits from the CLI billing proxy. The Grok CLI owns login/refresh; the host only
//! reads `$GROK_HOME/auth.json`, so a stale token asks the user to run `grok`, never to paste one.

use super::{
    base, finite_number, json_body, parse_timestamp_ms, request, with_metadata, with_window,
    Request, Window,
};
use serde_json::{json, Map, Value};
use std::path::PathBuf;

const DEFAULT_PROXY_BASE: &str = "https://cli-chat-proxy.grok.com/v1";
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;
const CLI_AUTH_HEADER: &str = "xai-grok-cli";
const PREFERRED_ISSUER: &str = "https://auth.x.ai";
const TOKEN_SKEW_MS: i64 = 5 * 60 * 1000;
/// Flat payloads can omit the percent, so the presence of any field marks a real config.
const FLAT_BILLING_FIELDS: [&str; 10] = [
    "creditUsagePercent",
    "currentPeriod",
    "billingPeriodStart",
    "billingPeriodEnd",
    "subscriptionTier",
    "monthlyLimit",
    "used",
    "onDemandCap",
    "onDemandUsed",
    "prepaidBalance",
];

fn grok_home() -> PathBuf {
    std::env::var_os("GROK_HOME")
        .map(|value| PathBuf::from(value.to_string_lossy().trim().to_string()))
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| super::home_dir().join(".grok"))
}

fn proxy_base() -> String {
    std::env::var("GROK_CLI_CHAT_PROXY_BASE_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_PROXY_BASE.to_string())
}

struct Session {
    access_token: String,
    user_id: Option<String>,
    email: Option<String>,
    expires_at_ms: Option<i64>,
}

enum AuthRead {
    Missing,
    Error(String),
    Ok(Box<Session>),
}

fn text_field(entry: &Value, key: &str) -> Option<String> {
    entry
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|value| !value.is_empty())
}

fn is_fresh(session: &Session) -> bool {
    // A missing expiry is inconclusive; the billing endpoint can still reject the token.
    match session.expires_at_ms {
        None => true,
        Some(expires_at) => expires_at - super::now_ms() > TOKEN_SKEW_MS,
    }
}

fn read_auth() -> AuthRead {
    let path = grok_home().join("auth.json");
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return AuthRead::Missing,
        Err(_) => return AuthRead::Error("Unable to read Grok auth file".to_string()),
    };
    let parsed: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(_) => return AuthRead::Error("Grok auth file is invalid".to_string()),
    };
    let Some(entries) = parsed.as_object() else {
        return AuthRead::Error("Grok auth file is invalid".to_string());
    };
    let mut preferred_seen = false;
    let mut expired_preferred: Option<Session> = None;
    let mut fallback: Option<Session> = None;
    // Keys are sorted rather than insertion-ordered, so the fallback pick is deterministic.
    for (issuer, entry) in entries {
        let preferred =
            issuer == PREFERRED_ISSUER || issuer.starts_with(&format!("{PREFERRED_ISSUER}::"));
        preferred_seen |= preferred;
        let Some(token) = text_field(entry, "key") else {
            continue;
        };
        let session = Session {
            access_token: token,
            user_id: text_field(entry, "user_id"),
            email: text_field(entry, "email"),
            expires_at_ms: entry.get("expires_at").and_then(parse_timestamp_ms),
        };
        if preferred {
            if is_fresh(&session) {
                return AuthRead::Ok(Box::new(session));
            }
            if expired_preferred.is_none() {
                expired_preferred = Some(session);
            }
            continue;
        }
        if fallback.is_none() {
            fallback = Some(session);
        }
    }
    // Alternate issuers are fallback only when no default-issuer entry exists at all.
    match expired_preferred.or(if preferred_seen { None } else { fallback }) {
        Some(session) => AuthRead::Ok(Box::new(session)),
        // A tokenless logout is missing auth, not a persistent status-bar error.
        None => AuthRead::Missing,
    }
}

/// Money is a `{val}` object holding a decimal string; `parseFloat` semantics accept a numeric prefix.
fn money(entry: Option<&Value>) -> Option<f64> {
    let raw = entry?.get("val")?;
    match raw {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        Value::String(text) => {
            let trimmed = text.trim_start();
            let end = trimmed
                .find(|ch: char| !(ch.is_ascii_digit() || "+-.eE".contains(ch)))
                .unwrap_or(trimmed.len());
            trimmed[..end]
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
        }
        _ => None,
    }
}

/// `Number(val)`: a strict numeric parse, so `"0invalid"` is NaN rather than zero.
fn strict_money(entry: Option<&Value>) -> Option<f64> {
    finite_number(entry?.get("val")?)
}

fn period_end(config: &Value) -> Option<i64> {
    config
        .pointer("/currentPeriod/end")
        .or_else(|| config.get("billingPeriodEnd"))
        .and_then(parse_timestamp_ms)
}

struct Predicates<'a>(&'a Value);

impl Predicates<'_> {
    fn scalars(&self) -> [Option<&Value>; 5] {
        [
            self.0.get("onDemandCap"),
            self.0.get("onDemandUsed"),
            self.0.get("prepaidBalance"),
            self.0.get("monthlyLimit"),
            self.0.get("used"),
        ]
    }

    fn reports_positive_spend(&self) -> bool {
        [self.0.get("onDemandUsed"), self.0.get("used")]
            .into_iter()
            .any(|value| money(value).unwrap_or(0.0) > 0.0)
    }

    fn omitted_percent_is_unreported(&self) -> bool {
        // A strict zero cap rejects the numeric prefixes `money` tolerates.
        if money(self.0.get("onDemandCap")) == Some(0.0)
            && strict_money(self.0.get("onDemandCap")) == Some(0.0)
        {
            return self.reports_positive_spend();
        }
        self.scalars()
            .into_iter()
            .any(|value| money(value) == Some(0.0))
    }

    fn reports_any_usage_scalar(&self) -> bool {
        self.scalars()
            .into_iter()
            .any(|value| money(value).is_some())
    }
}

fn timestamps_match(left: Option<i64>, right: Option<i64>) -> bool {
    matches!((left, right), (Some(left), Some(right)) if left == right)
}

/// Matching weekly bounds prove the period, not consumption; monthly evidence is checked first.
fn has_confirmed_weekly_period(config: &Value) -> bool {
    let current = config.get("currentPeriod").unwrap_or(&Value::Null);
    let kind = current.get("type").and_then(Value::as_str).unwrap_or("");
    kind == "USAGE_PERIOD_TYPE_WEEKLY"
        && timestamps_match(
            current.get("start").and_then(parse_timestamp_ms),
            config
                .get("billingPeriodStart")
                .and_then(parse_timestamp_ms),
        )
        && timestamps_match(
            current.get("end").and_then(parse_timestamp_ms),
            config.get("billingPeriodEnd").and_then(parse_timestamp_ms),
        )
}

fn map_monthly_usage(config: &Value) -> Option<Window> {
    let limit = money(config.get("monthlyLimit"))?;
    let used = money(config.get("used"))?;
    // Invalid or zero denominators cannot establish quota percentages.
    if limit <= 0.0 {
        return None;
    }
    Some(Window::new(
        used / limit * 100.0,
        MONTHLY_WINDOW_MINUTES,
        period_end(config),
    ))
}

fn resolve_weekly_percent(config: &Value) -> Option<f64> {
    if let Some(reported) = config.get("creditUsagePercent") {
        return finite_number(reported);
    }
    // A computable monthly budget must not be relabelled as weekly zero usage.
    if Predicates(config).omitted_percent_is_unreported() || map_monthly_usage(config).is_some() {
        return None;
    }
    has_confirmed_weekly_period(config).then_some(0.0)
}

fn map_weekly_credits(config: &Value) -> Option<Window> {
    let used_percent = resolve_weekly_percent(config)?;
    Some(Window::new(
        used_percent,
        WEEKLY_WINDOW_MINUTES,
        period_end(config),
    ))
}

fn resolve_billing_config(data: &Value) -> Option<&Value> {
    if let Some(config) = data.get("config").filter(|value| value.is_object()) {
        return Some(config);
    }
    let flat = FLAT_BILLING_FIELDS
        .iter()
        .any(|field| data.get(*field).is_some());
    flat.then_some(data)
}

fn headers(session: &Session) -> Vec<(String, String)> {
    let mut headers = vec![
        (
            "Authorization".into(),
            format!("Bearer {}", session.access_token),
        ),
        ("X-XAI-Token-Auth".into(), CLI_AUTH_HEADER.into()),
        ("Accept".into(), "application/json".into()),
    ];
    if let Some(user_id) = &session.user_id {
        headers.push(("x-userid".into(), user_id.clone()));
    }
    headers
}

enum BillingOutcome {
    Data(Value),
    Result(Map<String, Value>),
}

fn fetch_billing(url: &str, session: &Session) -> BillingOutcome {
    let response = match request(&Request {
        url: url.to_string(),
        headers: headers(session),
        body: None,
        timeout_secs: 10,
    }) {
        Ok(response) => response,
        Err(_) => {
            let mut map = base(
                "grok",
                "error",
                Some("Grok usage request failed".to_string()),
            );
            with_metadata(&mut map, json!({ "failureKind": "network" }));
            return BillingOutcome::Result(map);
        }
    };
    if response.status == 401 || response.status == 403 {
        let mut map = base(
            "grok",
            "error",
            Some(format!(
                "Grok usage request unauthorized (HTTP {})",
                response.status
            )),
        );
        with_metadata(
            &mut map,
            json!({ "source": "oauth", "failureKind": "stale-token" }),
        );
        return BillingOutcome::Result(map);
    }
    if !(200..300).contains(&response.status) {
        let mut map = base(
            "grok",
            "error",
            Some(format!(
                "Grok usage request failed (HTTP {})",
                response.status
            )),
        );
        with_metadata(
            &mut map,
            json!({ "source": "oauth", "failureKind": "server" }),
        );
        return BillingOutcome::Result(map);
    }
    let payload = json_body(&response).unwrap_or_else(|| json!({}));
    BillingOutcome::Data(if payload.is_object() {
        payload
    } else {
        json!({})
    })
}

fn usage_result(
    session: &Session,
    weekly: Option<Window>,
    monthly: Option<Window>,
    tier: Option<&str>,
) -> Map<String, Value> {
    let auth_label = session
        .email
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .or_else(|| session.user_id.clone())
        .unwrap_or_else(|| "Grok account".to_string());
    let provenance = match tier {
        Some(tier) => format!("{auth_label} ({tier})"),
        None => auth_label,
    };
    let mut map = base("grok", "ok", None);
    with_window(&mut map, "weekly", &weekly);
    with_window(&mut map, "monthly", &monthly);
    with_metadata(
        &mut map,
        json!({ "source": "oauth", "authProvenance": provenance }),
    );
    map
}

fn unavailable(error: &str) -> Map<String, Value> {
    base("grok", "unavailable", Some(error.to_string()))
}

pub fn fetch() -> Map<String, Value> {
    let session = match read_auth() {
        AuthRead::Missing => {
            return unavailable("Not signed in to Grok — run grok login");
        }
        AuthRead::Error(error) => return base("grok", "error", Some(error)),
        AuthRead::Ok(session) => session,
    };
    if !is_fresh(&session) {
        // A stored session refreshes on the next Grok use, so this asks for `grok`, not a login.
        let mut map = base(
            "grok",
            "error",
            Some(
                "Grok sign-in expired — run grok on the computer running Orca; sign in if prompted. No chat message is needed."
                    .to_string(),
            ),
        );
        with_metadata(
            &mut map,
            json!({ "failureKind": "delegated-refresh-required", "source": "oauth" }),
        );
        return map;
    }
    let base_url = proxy_base();
    let credits_url = format!("{base_url}/billing?format=credits");
    let config = match fetch_billing(&credits_url, &session) {
        BillingOutcome::Result(result) => return result,
        BillingOutcome::Data(data) => match resolve_billing_config(&data) {
            Some(config) => config.clone(),
            // Successful allowance-free plans hide the bar instead of showing a permanent error.
            None => return unavailable("Grok billing response did not include config"),
        },
    };
    let tier = config
        .get("subscriptionTier")
        .and_then(Value::as_str)
        .map(str::trim);
    if let Some(weekly) = map_weekly_credits(&config) {
        return usage_result(&session, Some(weekly), None, tier);
    }
    // Credits responses may already carry monthly budgets; skip the redundant second request.
    if let Some(monthly) = map_monthly_usage(&config) {
        return usage_result(&session, None, Some(monthly), tier);
    }
    // A percent-free credits view may still have monthly quota in the default view.
    let fallback = match fetch_billing(&format!("{base_url}/billing"), &session) {
        BillingOutcome::Result(result) => return result,
        BillingOutcome::Data(data) => resolve_billing_config(&data)
            .cloned()
            .unwrap_or_else(|| json!({})),
    };
    let fallback_monthly = map_monthly_usage(&fallback);
    // A weekly 0% from an omitted credits cap needs the default view's zero cap and no spend.
    let skip_zero_weekly =
        fallback_monthly.is_some() || Predicates(&fallback).reports_positive_spend();
    let zero_weekly = if skip_zero_weekly {
        None
    } else {
        let mut merged = config.clone();
        for field in ["onDemandCap", "used"] {
            if merged.get(field).is_none() {
                if let Some(value) = fallback.get(field) {
                    merged[field] = value.clone();
                }
            }
        }
        map_weekly_credits(&merged)
    };
    if fallback_monthly.is_some() || zero_weekly.is_some() {
        return usage_result(&session, zero_weekly, fallback_monthly, tier);
    }
    // Reported spend without a computable percent is unknown usage, not zero or quota-less.
    if Predicates(&config).reports_any_usage_scalar()
        || Predicates(&fallback).reports_any_usage_scalar()
    {
        return unavailable("Grok did not report a usage percentage for this account");
    }
    unavailable("Grok billing response did not include credit usage")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_money_with_parse_float_semantics() {
        assert_eq!(money(Some(&json!({ "val": "0invalid" }))), Some(0.0));
        assert_eq!(money(Some(&json!({ "val": 12.5 }))), Some(12.5));
        assert_eq!(money(Some(&json!({ "val": "  " }))), None);
        assert_eq!(strict_money(Some(&json!({ "val": "0invalid" }))), None);
    }

    #[test]
    fn keeps_a_computable_monthly_budget_out_of_the_weekly_bar() {
        let config = json!({ "monthlyLimit": { "val": "100" }, "used": { "val": "20" } });
        assert!(map_weekly_credits(&config).is_none());
        let monthly = map_monthly_usage(&config).unwrap();
        assert!((monthly.used_percent - 20.0).abs() < f64::EPSILON);
        assert_eq!(monthly.window_minutes, MONTHLY_WINDOW_MINUTES);
    }

    #[test]
    fn weekly_zero_requires_confirmed_period_bounds() {
        let config = json!({
            "currentPeriod": {
                "type": "USAGE_PERIOD_TYPE_WEEKLY",
                "start": "2026-12-01T00:00:00Z",
                "end": "2026-12-08T00:00:00Z"
            },
            "billingPeriodStart": "2026-12-01T00:00:00Z",
            "billingPeriodEnd": "2026-12-08T00:00:00Z"
        });
        let weekly = map_weekly_credits(&config).unwrap();
        assert_eq!(weekly.used_percent, 0.0);
        assert_eq!(weekly.resets_at, Some(1_796_688_000_000));
    }

    #[test]
    fn treats_reported_spend_without_a_percent_as_unknown() {
        let config = json!({ "used": { "val": "5" } });
        assert!(Predicates(&config).reports_any_usage_scalar());
        assert!(Predicates(&config).reports_positive_spend());
        assert!(map_weekly_credits(&config).is_none());
    }
}
