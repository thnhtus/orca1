use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn resolve_grok_auth_path() -> PathBuf {
    if let Some(raw) = std::env::var_os("GROK_HOME") {
        let trimmed = raw.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            let p = PathBuf::from(&trimmed);
            if p.is_absolute() {
                return p.join("auth.json");
            }
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".grok").join("auth.json")
}

fn is_preferred_grok_auth_key(key: &str) -> bool {
    key == "https://auth.x.ai" || key.starts_with("https://auth.x.ai::")
}

fn signed_out(error: Option<&str>) -> Value {
    json!({
        "signedIn": false,
        "email": null,
        "teamId": null,
        "tokenFresh": false,
        "error": error,
    })
}

pub fn parse_grok_auth_json(contents: &str) -> Value {
    let Ok(parsed) = serde_json::from_str::<Value>(contents) else {
        return signed_out(Some("Grok auth file is invalid"));
    };
    let Some(map) = parsed.as_object() else {
        return signed_out(Some("Grok auth file is invalid"));
    };

    let mut preferred_seen = false;
    let mut preferred_entry: Option<&serde_json::Map<String, Value>> = None;
    let mut fallback_entry: Option<&serde_json::Map<String, Value>> = None;

    for (key, value) in map {
        let is_preferred = is_preferred_grok_auth_key(key);
        if is_preferred {
            preferred_seen = true;
        }
        let Some(entry) = value.as_object() else {
            continue;
        };
        let Some(token) = entry.get("key").and_then(Value::as_str) else {
            continue;
        };
        if token.is_empty() {
            continue;
        }
        if is_preferred {
            preferred_entry.get_or_insert(entry);
        } else if fallback_entry.is_none() {
            fallback_entry = Some(entry);
        }
    }

    let selected = preferred_entry.or(if preferred_seen { None } else { fallback_entry });
    let Some(entry) = selected else {
        return signed_out(None);
    };

    let email = entry
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_string);
    let team_id = entry
        .get("team_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    let token_fresh = entry
        .get("expires_at")
        .and_then(Value::as_str)
        .is_none_or(|iso| !iso.trim().is_empty());

    json!({
        "signedIn": true,
        "email": email,
        "teamId": team_id,
        "tokenFresh": token_fresh,
        "error": null,
    })
}

fn grok_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let path = resolve_grok_auth_path();
    if !Path::new(&path).exists() {
        return Ok(signed_out(None));
    }
    let Ok(contents) = std::fs::read_to_string(&path) else {
        return Ok(signed_out(Some("Unable to read Grok auth file")));
    };
    Ok(parse_grok_auth_json(&contents))
}

pub const ROUTES: Routes = &[("grokAccounts.getStatus", grok_get_status)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_preferred_grok_issuer_and_handles_invalid_or_missing() {
        let valid = r#"{
            "https://alt.example": { "key": "alt-tok", "email": "alt@example.com" },
            "https://auth.x.ai::u1": { "key": "pref-tok", "email": "user@x.ai", "team_id": "t1" }
        }"#;
        assert_eq!(
            parse_grok_auth_json(valid),
            json!({
                "signedIn": true,
                "email": "user@x.ai",
                "teamId": "t1",
                "tokenFresh": true,
                "error": null
            })
        );
        assert_eq!(parse_grok_auth_json("{}"), signed_out(None));
        assert_eq!(
            parse_grok_auth_json("{not-json"),
            signed_out(Some("Grok auth file is invalid"))
        );
    }
}
