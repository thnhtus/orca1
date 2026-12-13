//! Provider usage polling for `rateLimits`. Every request goes through `curl` so the host needs no
//! TLS/proxy stack of its own, and secrets travel on curl's stdin config, never in `argv`.

pub mod claude;
pub mod codex;
pub mod codex_reset_credit;
pub mod cursor;
pub mod grok;
pub mod kimi;
pub mod minimax;
pub mod muse;
pub mod opencode_go;
pub mod zcode;

use serde_json::{json, Map, Value};
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn home_dir() -> std::path::PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_secs: u64,
}

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

fn escape_config_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Runs one `curl` and returns the HTTP status plus body; transport failures surface as `Err`.
pub fn request(request: &Request) -> Result<HttpResponse, String> {
    crate::cancellation::current_token().check("usage request")?;
    let mut config = String::new();
    config.push_str("silent\nshow-error\n");
    config.push_str(&format!("max-time = {}\n", request.timeout_secs));
    config.push_str(&format!(
        "url = \"{}\"\n",
        escape_config_value(&request.url)
    ));
    for (name, value) in &request.headers {
        config.push_str(&format!(
            "header = \"{}: {}\"\n",
            escape_config_value(name),
            escape_config_value(value)
        ));
    }
    if let Some(body) = &request.body {
        config.push_str("request = \"POST\"\n");
        config.push_str("header = \"Content-Type: application/json\"\n");
        config.push_str(&format!("data = \"{}\"\n", escape_config_value(body)));
    }
    config.push_str("write-out = \"\\n%{http_code}\"\n");

    let mut command = Command::new("curl");
    command.args(["--config", "-"]);
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "curl is unavailable".to_string())?;
    let mut child = child;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|error| format!("curl config write failed: {error}"))?;
    }
    drop(child.stdin.take());
    let output = child
        .wait_with_output()
        .map_err(|error| format!("curl failed: {error}"))?;
    if !output.status.success() && output.stdout.is_empty() {
        return Err("network".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let (body, status) = match text.rsplit_once('\n') {
        Some((body, code)) => (body.to_string(), code.trim().parse::<u16>().unwrap_or(0)),
        None => (String::new(), 0),
    };
    if status == 0 {
        return Err("network".to_string());
    }
    Ok(HttpResponse { status, body })
}

pub fn json_body(response: &HttpResponse) -> Option<Value> {
    serde_json::from_str::<Value>(&response.body).ok()
}

#[derive(Clone, Copy)]
pub struct Window {
    pub used_percent: f64,
    pub window_minutes: i64,
    pub resets_at: Option<i64>,
}

impl Window {
    pub fn new(used_percent: f64, window_minutes: i64, resets_at: Option<i64>) -> Self {
        Self {
            used_percent: used_percent.clamp(0.0, 100.0),
            window_minutes,
            resets_at,
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "usedPercent": self.used_percent.round(),
            "windowMinutes": self.window_minutes,
            "resetsAt": self.resets_at,
            "resetDescription": self.resets_at.map(describe_reset),
        })
    }
}

/// `ProviderRateLimits` skeleton every provider starts from.
pub fn base(provider: &str, status: &str, error: Option<String>) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("provider".into(), json!(provider));
    map.insert("session".into(), Value::Null);
    map.insert("weekly".into(), Value::Null);
    map.insert("updatedAt".into(), json!(now_ms()));
    map.insert("error".into(), json!(error));
    map.insert("status".into(), json!(status));
    map
}

pub fn with_window(map: &mut Map<String, Value>, field: &str, window: &Option<Window>) {
    if let Some(window) = window {
        map.insert(field.into(), window.to_json());
    }
}

pub fn with_metadata(map: &mut Map<String, Value>, metadata: Value) {
    map.insert("usageMetadata".into(), metadata);
}

/// Civil date from a day count (Howard Hinnant's algorithm); avoids a timezone crate.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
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

/// `resetsAt` rendered in UTC: the host has no timezone database, and a wrong local hour is worse
/// than an explicitly-labelled UTC one.
pub fn describe_reset(resets_at_ms: i64) -> String {
    let seconds = resets_at_ms.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let today = civil_from_days(now_ms().div_euclid(1000).div_euclid(86_400));
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    if (year, month, day) == today {
        return format!("{hour:02}:{minute:02} UTC");
    }
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let weekday = WEEKDAYS[(days.rem_euclid(7)) as usize];
    format!("{weekday} {hour:02}:{minute:02} UTC")
}

/// Parses epoch seconds or milliseconds (and ISO-8601) into milliseconds.
pub fn parse_timestamp_ms(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_f64().and_then(|raw| {
            if !raw.is_finite() {
                None
            } else if raw > 10_000_000_000.0 {
                Some(raw as i64)
            } else {
                Some((raw * 1000.0) as i64)
            }
        }),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return None;
            }
            if let Ok(raw) = trimmed.parse::<f64>() {
                return if raw > 10_000_000_000.0 {
                    Some(raw as i64)
                } else {
                    Some((raw * 1000.0) as i64)
                };
            }
            parse_iso8601_ms(trimmed)
        }
        _ => None,
    }
}

/// Minimal ISO-8601 (`YYYY-MM-DDTHH:MM:SS[.fff][Z|±HH:MM]`) parser; host timestamps only.
fn parse_iso8601_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let hour: i64 = text.get(11..13)?.parse().ok()?;
    let minute: i64 = text.get(14..16)?.parse().ok()?;
    let second: i64 = text.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut millis = 0i64;
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
        millis = digits
            .chars()
            .take(3)
            .collect::<String>()
            .parse()
            .unwrap_or(0);
        let consumed = digits.len();
        rest = &rest[1 + consumed..];
    }
    let offset_seconds = match rest {
        "" | "Z" | "z" => 0,
        other => {
            let sign = match other.as_bytes().first() {
                Some(b'+') => 1i64,
                Some(b'-') => -1i64,
                _ => return None,
            };
            let digits: String = other
                .chars()
                .skip(1)
                .filter(|c| c.is_ascii_digit())
                .collect();
            let (hours, minutes) = match digits.len() {
                4 => (
                    digits[0..2].parse::<i64>().ok()?,
                    digits[2..4].parse::<i64>().ok()?,
                ),
                2 => (digits[0..2].parse::<i64>().ok()?, 0),
                _ => return None,
            };
            sign * (hours * 3600 + minutes * 60)
        }
    };
    // Days since epoch via the inverse of `civil_from_days`.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds;
    Some(seconds * 1000 + millis)
}

pub fn finite_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|n| n.is_finite()),
        Value::String(text) if !text.trim().is_empty() => {
            text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
        }
        _ => None,
    }
}

/// Truncated SHA-256 of the account subject: renderer snapshots only need equality.
pub fn account_fingerprint(subject: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(subject.as_bytes());
    let hex: String = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_epoch_and_iso_timestamps() {
        assert_eq!(
            parse_timestamp_ms(&json!(1_700_000_000)),
            Some(1_700_000_000_000)
        );
        assert_eq!(
            parse_timestamp_ms(&json!(1_700_000_000_000i64)),
            Some(1_700_000_000_000)
        );
        assert_eq!(
            parse_timestamp_ms(&json!("2026-12-04T10:00:00Z")),
            Some(1_796_378_400_000)
        );
        assert_eq!(
            parse_timestamp_ms(&json!("2026-12-04T10:00:00.500Z")),
            Some(1_796_378_400_500)
        );
        assert_eq!(parse_timestamp_ms(&json!("nope")), None);
        assert_eq!(parse_timestamp_ms(&Value::Null), None);
    }

    #[test]
    fn describes_resets_in_utc() {
        // 2026-12-04T10:00:00Z is a Friday.
        let description = describe_reset(1_796_378_400_000);
        assert!(description.ends_with("10:00 UTC"), "{description}");
    }

    #[test]
    fn clamps_window_percent() {
        let window = Window::new(140.0, 300, None);
        assert_eq!(window.to_json()["usedPercent"], json!(100.0));
        assert_eq!(window.to_json()["resetsAt"], Value::Null);
    }
}
