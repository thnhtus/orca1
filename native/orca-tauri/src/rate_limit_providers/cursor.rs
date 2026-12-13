//! Cursor usage from cursor.com's dashboard APIs, using the session token the IDE/CLI already stored.

use super::{
    account_fingerprint, base, finite_number, json_body, now_ms, parse_timestamp_ms, request,
    with_metadata, with_window, Request, Window,
};
use crate::domains::cursor_accounts::{self, CursorAuthRead, TokenSource};
use serde_json::{json, Map, Value};

const DASHBOARD_ORIGIN: &str = "https://cursor.com";
const USAGE_SUMMARY_URL: &str = "https://cursor.com/api/usage-summary";
const CURRENT_PERIOD_USAGE_URL: &str = "https://cursor.com/api/dashboard/get-current-period-usage";
const LEGACY_USAGE_URL: &str = "https://cursor.com/api/usage";
const MONTHLY_WINDOW_MINUTES: i64 = 43_200;
// Shorter than any monthly billing cycle (28-31 days), e.g. a weekly Premium seat.
const SUB_MONTHLY_PERIOD_MINUTES: i64 = 27 * 24 * 60;
const MODELS_BUCKET: &str = "Cursor Models";
const OTHER_MODELS_BUCKET: &str = "Other Models";
const ON_DEMAND_BUCKET: &str = "On-demand";
const SIGNED_OUT: &str =
    "No Cursor sign-in on this computer — sign in with Cursor IDE or `cursor-agent login`";
const EXPIRED: &str = "Cursor sign-in expired — run `cursor-agent login` again";

struct Session {
    cookie: String,
    subject: String,
    source: &'static str,
}

fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
        {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn session() -> Result<Session, Map<String, Value>> {
    match cursor_accounts::read_cursor_auth_session(&cursor_accounts::CursorAuthPaths::default()) {
        CursorAuthRead::Missing => {
            let mut map = base("cursor", "unavailable", Some(SIGNED_OUT.to_string()));
            with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
            Err(map)
        }
        CursorAuthRead::Error(error) => {
            let mut map = base("cursor", "error", Some(error));
            with_metadata(&mut map, json!({ "failureKind": "missing-credentials" }));
            Err(map)
        }
        CursorAuthRead::Ok(session) => {
            let source = match session.source {
                // IDE logins are browser sessions; CLI logins are agent tokens.
                TokenSource::Desktop => "web",
                _ => "cli",
            };
            let credential_source = session.source.as_str();
            if cursor_accounts::is_cursor_session_token_expired(&session.token, now_ms()) {
                let mut map = base("cursor", "error", Some(EXPIRED.to_string()));
                with_metadata(
                    &mut map,
                    json!({
                        "source": source,
                        "credentialSource": credential_source,
                        "authProvenance": account_fingerprint(&session.token.subject),
                        "failureKind": "stale-token",
                    }),
                );
                return Err(map);
            }
            Ok(Session {
                // WorkosCursorSessionToken=<subject>::<jwt>
                cookie: format!(
                    "WorkosCursorSessionToken={}%3A%3A{}",
                    encode_component(&session.token.subject),
                    session.token.raw
                ),
                subject: session.token.subject.clone(),
                source,
            })
        }
    }
}

struct Outcome {
    data: Option<Value>,
    failure: Option<Map<String, Value>>,
    http_status: u16,
}

fn fetch_dashboard(session: &Session, url: &str, post: bool) -> Outcome {
    let mut headers = vec![
        ("Cookie".to_string(), session.cookie.clone()),
        ("Accept".to_string(), "application/json".to_string()),
        ("Origin".to_string(), DASHBOARD_ORIGIN.to_string()),
        (
            "Referer".to_string(),
            format!("{DASHBOARD_ORIGIN}/dashboard"),
        ),
    ];
    if post {
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    let metadata = |failure_kind: &str| {
        json!({
            "source": session.source,
            "credentialSource": session.source,
            "authProvenance": account_fingerprint(&session.subject),
            "failureKind": failure_kind,
        })
    };
    let req = Request {
        url: url.to_string(),
        headers,
        body: post.then(|| "{}".to_string()),
        timeout_secs: 10,
    };
    let response = match request(&req) {
        Ok(response) => response,
        Err(_) => {
            let mut map = base(
                "cursor",
                "error",
                Some("Cursor usage request failed".to_string()),
            );
            with_metadata(&mut map, metadata("network"));
            return Outcome {
                data: None,
                failure: Some(map),
                http_status: 0,
            };
        }
    };
    let fail = |message: String, failure_kind: &str| {
        let mut map = base("cursor", "error", Some(message));
        with_metadata(&mut map, metadata(failure_kind));
        map
    };
    match response.status {
        200..=299 => Outcome {
            data: json_body(&response),
            failure: None,
            http_status: response.status,
        },
        401 => Outcome {
            data: None,
            failure: Some(fail(EXPIRED.to_string(), "stale-token")),
            http_status: 401,
        },
        429 => Outcome {
            data: None,
            failure: Some(fail(
                "Cursor usage is rate limited right now".to_string(),
                "rate-limited",
            )),
            http_status: 429,
        },
        status => Outcome {
            data: None,
            failure: Some(fail(
                format!("Cursor usage request failed (HTTP {status})"),
                "server",
            )),
            http_status: status,
        },
    }
}

struct Mapping {
    monthly: Option<Window>,
    buckets: Vec<(String, Window)>,
    plan_type: Option<String>,
    is_unlimited: bool,
}

fn clamp_percent(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}

fn window_minutes(start: Option<i64>, end: Option<i64>) -> i64 {
    match (start, end) {
        (Some(start), Some(end)) if end > start => ((end - start) / 60_000).max(1),
        _ => MONTHLY_WINDOW_MINUTES,
    }
}

/// On-demand reports a raw allowance; prefer it over the rounded percentage.
fn pool_percent(pool: &Value, percent_field: &str) -> Option<f64> {
    let used = finite_number(pool.get("used").unwrap_or(&Value::Null));
    let limit = finite_number(pool.get("limit").unwrap_or(&Value::Null));
    if let (Some(used), Some(limit)) = (used, limit) {
        if limit > 0.0 {
            return Some(used / limit * 100.0);
        }
    }
    finite_number(pool.get(percent_field).unwrap_or(&Value::Null))
}

fn enabled(pool: Option<&Value>) -> bool {
    pool.and_then(|pool| pool.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// A disabled primary pool must not hide the fallback pool Cursor actually meters.
fn prefer_enabled<'a>(
    primary: Option<&'a Value>,
    fallback: Option<&'a Value>,
) -> Option<&'a Value> {
    let primary_disabled = primary
        .and_then(|pool| pool.get("enabled"))
        .and_then(Value::as_bool)
        == Some(false);
    let fallback_enabled = fallback
        .and_then(|pool| pool.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true);
    if primary_disabled && fallback_enabled {
        fallback
    } else {
        primary.or(fallback)
    }
}

fn map_summary(summary: &Value) -> Mapping {
    let start = summary
        .get("billingCycleStart")
        .and_then(parse_timestamp_ms);
    let end = summary.get("billingCycleEnd").and_then(parse_timestamp_ms);
    let minutes = window_minutes(start, end);
    let to_window = |percent: f64| Window::new(clamp_percent(percent), minutes, end);

    let individual = summary.get("individualUsage");
    let plan = prefer_enabled(
        individual.and_then(|value| value.get("plan")),
        // Team-limited accounts report the member's included allowance as `overall`.
        individual.and_then(|value| value.get("overall")),
    );
    let plan_enabled = enabled(plan);
    let mut buckets = Vec::new();
    if plan_enabled {
        if let Some(percent) =
            plan.and_then(|pool| finite_number(pool.get("autoPercentUsed").unwrap_or(&Value::Null)))
        {
            buckets.push((MODELS_BUCKET.to_string(), to_window(percent)));
        }
        if let Some(percent) =
            plan.and_then(|pool| finite_number(pool.get("apiPercentUsed").unwrap_or(&Value::Null)))
        {
            buckets.push((OTHER_MODELS_BUCKET.to_string(), to_window(percent)));
        }
    }
    // teamUsage.onDemand is team-wide spend, not this member's allowance.
    let on_demand = individual.and_then(|value| value.get("onDemand"));
    if on_demand
        .and_then(|pool| pool.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        if let Some(percent) = on_demand.and_then(|pool| pool_percent(pool, "totalPercentUsed")) {
            buckets.push((ON_DEMAND_BUCKET.to_string(), to_window(percent)));
        }
    }

    let plan_percent = if plan_enabled {
        plan.and_then(|pool| {
            finite_number(pool.get("totalPercentUsed").unwrap_or(&Value::Null))
                .or_else(|| pool_percent(pool, "totalPercentUsed"))
        })
    } else {
        None
    };
    Mapping {
        monthly: plan_percent.map(to_window),
        buckets,
        plan_type: summary
            .get("membershipType")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        is_unlimited: summary.get("isUnlimited").and_then(Value::as_bool) == Some(true),
    }
}

fn current_period(payload: &Value) -> Option<(Mapping, i64)> {
    let start = payload
        .get("billingCycleStart")
        .and_then(parse_timestamp_ms)?;
    let end = payload
        .get("billingCycleEnd")
        .and_then(parse_timestamp_ms)?;
    if end <= start {
        return None;
    }
    let mapped = map_summary(&json!({
        "billingCycleStart": start,
        "billingCycleEnd": end,
        "individualUsage": { "plan": payload.get("planUsage") },
    }));
    let minutes = window_minutes(Some(start), Some(end));
    (mapped.monthly.is_some() || !mapped.buckets.is_empty()).then_some((mapped, minutes))
}

/// Clamps month-end in UTC so January 31 advances into February, not March.
fn add_one_month_utc(start_ms: i64) -> i64 {
    let seconds = start_ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    // Civil date, then advance a month with a clamped day.
    let (mut year, month, mut day) = civil_date(days);
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    year = next_year;
    day = day.min(days_in_month(next_year, next_month));
    let new_days = days_from_civil(year, next_month, day);
    (new_days * 86_400 + secs_of_day) * 1000
}

fn civil_date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 {
        month as i64 - 3
    } else {
        month as i64 + 9
    };
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 30,
    }
}

/// Older plans meter per-model requests instead of a currency allowance.
fn legacy_request_quota(payload: &Value) -> Option<Window> {
    let object = payload.as_object()?;
    let mut quotas: Vec<(String, f64)> = Vec::new();
    for (name, entry) in object {
        let Some(limit) = finite_number(entry.get("maxRequestUsage").unwrap_or(&Value::Null))
        else {
            continue;
        };
        let Some(used) = finite_number(entry.get("numRequests").unwrap_or(&Value::Null)) else {
            continue;
        };
        if limit > 0.0 {
            quotas.push((name.clone(), used / limit * 100.0));
        }
    }
    // Legacy premium quota is gpt-4; otherwise the largest reported ceiling.
    let chosen = quotas
        .iter()
        .find(|(name, _)| name == "gpt-4")
        .or_else(|| {
            quotas.iter().max_by(|left, right| {
                let left_limit = finite_number(
                    object
                        .get(&left.0)
                        .and_then(|entry| entry.get("maxRequestUsage"))
                        .unwrap_or(&Value::Null),
                )
                .unwrap_or(0.0);
                let right_limit = finite_number(
                    object
                        .get(&right.0)
                        .and_then(|entry| entry.get("maxRequestUsage"))
                        .unwrap_or(&Value::Null),
                )
                .unwrap_or(0.0);
                left_limit.total_cmp(&right_limit)
            })
        })?;
    let resets_at = object
        .get("startOfMonth")
        .and_then(parse_timestamp_ms)
        .map(add_one_month_utc);
    Some(Window::new(chosen.1, MONTHLY_WINDOW_MINUTES, resets_at))
}

fn ok_map(
    plan_type: Option<String>,
    unlimited: bool,
    windows: (Option<Window>, Vec<(String, Window)>),
    session: &Session,
) -> Map<String, Value> {
    let mut map = base("cursor", "ok", None);
    let (monthly, buckets) = windows;
    with_window(&mut map, "monthly", &monthly);
    if !buckets.is_empty() {
        let entries: Vec<Value> = buckets
            .iter()
            .map(|(name, window)| {
                let mut entry = window.to_json();
                entry["name"] = json!(name);
                entry
            })
            .collect();
        map.insert("buckets".into(), json!(entries));
    }
    if let Some(plan_type) = plan_type {
        map.insert("planType".into(), json!(plan_type));
    }
    let _ = unlimited;
    with_metadata(
        &mut map,
        json!({
            "source": session.source,
            "credentialSource": session.source,
            "authProvenance": account_fingerprint(&session.subject),
        }),
    );
    map
}

/// Reads the allowance without running a login or writing credentials.
pub fn fetch() -> Map<String, Value> {
    let session = match session() {
        Ok(session) => session,
        Err(map) => return map,
    };
    let summary = fetch_dashboard(&session, USAGE_SUMMARY_URL, false);
    if let Some(failure) = summary.failure {
        return failure;
    }
    let mapped = map_summary(&summary.data.unwrap_or(Value::Null));
    let unified = mapped
        .plan_type
        .as_deref()
        .is_some_and(|plan| plan.starts_with("unified_"));
    let plan_pools: Vec<&(String, Window)> = mapped
        .buckets
        .iter()
        .filter(|(name, _)| name != ON_DEMAND_BUCKET)
        .collect();
    let summary_pools_idle = !mapped.is_unlimited
        && !plan_pools.is_empty()
        && plan_pools
            .iter()
            .all(|(_, window)| window.used_percent == 0.0);
    if unified || summary_pools_idle {
        let current = fetch_dashboard(&session, CURRENT_PERIOD_USAGE_URL, true);
        // Only retired routes justify falling back; publish nothing from other failures when unified.
        let retired = matches!(current.http_status, 404 | 405 | 501);
        if let Some(failure) = current.failure {
            if unified && !retired {
                return failure;
            }
        } else if let Some(payload) = current.data {
            if let Some((period, period_minutes)) = current_period(&payload) {
                if unified || period_minutes < SUB_MONTHLY_PERIOD_MINUTES {
                    let mut buckets = period.buckets.clone();
                    buckets.extend(
                        mapped
                            .buckets
                            .iter()
                            .filter(|(name, _)| name == ON_DEMAND_BUCKET)
                            .cloned(),
                    );
                    return ok_map(mapped.plan_type, false, (period.monthly, buckets), &session);
                }
            }
        }
    }
    // Unlimited plans keep account/plan identity without a misleading quota bar.
    if mapped.is_unlimited {
        return ok_map(mapped.plan_type, true, (None, Vec::new()), &session);
    }
    if mapped.monthly.is_some() || !mapped.buckets.is_empty() {
        return ok_map(
            mapped.plan_type,
            false,
            (mapped.monthly, mapped.buckets),
            &session,
        );
    }
    // Older request-quota plans lack individualUsage; try per-model quotas before giving up.
    let legacy = fetch_dashboard(
        &session,
        &format!(
            "{LEGACY_USAGE_URL}?user={}",
            encode_component(&session.subject)
        ),
        false,
    );
    if let Some(failure) = legacy.failure {
        return failure;
    }
    if let Some(window) = legacy.data.as_ref().and_then(legacy_request_quota) {
        return ok_map(
            mapped.plan_type,
            false,
            (Some(window), Vec::new()),
            &session,
        );
    }
    // An allowance-free plan is unavailable, not permanently failing.
    let mut map = base(
        "cursor",
        "unavailable",
        Some("Cursor reported no usage allowance for this account".to_string()),
    );
    if let Some(plan_type) = mapped.plan_type {
        map.insert("planType".into(), json!(plan_type));
    }
    with_metadata(
        &mut map,
        json!({
            "source": session.source,
            "credentialSource": session.source,
            "authProvenance": account_fingerprint(&session.subject),
            "failureKind": "usage-unavailable",
        }),
    );
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_summary_pools_into_monthly_and_buckets() {
        let mapped = map_summary(&json!({
            "billingCycleStart": 1_796_000_000_000i64,
            "billingCycleEnd": 1_798_600_000_000i64,
            "membershipType": "pro",
            "individualUsage": {
                "plan": { "enabled": true, "totalPercentUsed": 25, "autoPercentUsed": 10,
                          "apiPercentUsed": 60 },
                "onDemand": { "enabled": true, "used": 2, "limit": 8 }
            }
        }));
        assert!((mapped.monthly.as_ref().unwrap().used_percent - 25.0).abs() < f64::EPSILON);
        assert_eq!(mapped.buckets.len(), 3);
        assert_eq!(mapped.buckets[0].0, MODELS_BUCKET);
        assert!((mapped.buckets[2].1.used_percent - 25.0).abs() < f64::EPSILON);
        assert_eq!(mapped.plan_type.as_deref(), Some("pro"));
    }

    #[test]
    fn prefers_enabled_fallback_pool() {
        let mapped = map_summary(&json!({
            "individualUsage": {
                "plan": { "enabled": false, "totalPercentUsed": 0 },
                "overall": { "enabled": true, "totalPercentUsed": 70 }
            }
        }));
        assert!((mapped.monthly.as_ref().unwrap().used_percent - 70.0).abs() < f64::EPSILON);
    }

    #[test]
    fn maps_legacy_request_quota_with_utc_month_end() {
        let window = legacy_request_quota(&json!({
            "gpt-4": { "numRequests": 30, "maxRequestUsage": 120 },
            "startOfMonth": "2026-01-31T00:00:00Z"
        }))
        .unwrap();
        assert!((window.used_percent - 25.0).abs() < f64::EPSILON);
        assert_eq!(window.window_minutes, MONTHLY_WINDOW_MINUTES);
        // 2026-01-31 + 1 month clamps to 2026-02-28, not March 3.
        assert_eq!(window.resets_at, Some(1_772_236_800_000));
    }

    #[test]
    fn encodes_the_dashboard_cookie() {
        assert_eq!(encode_component("auth0|user_1"), "auth0%7Cuser_1");
    }
}
