use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::path::PathBuf;

fn cursor_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".cursor")
}

pub fn parse_cursor_cli_config(contents: &str) -> (Option<String>, Option<String>) {
    let Ok(parsed) = serde_json::from_str::<Value>(contents) else {
        return (None, None);
    };
    let auth_info = parsed.get("authInfo").and_then(Value::as_object);
    let email = auth_info
        .and_then(|m| m.get("email"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let display_name = auth_info
        .and_then(|m| m.get("displayName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    (email, display_name)
}

fn has_cursor_cli_token(dir: &std::path::Path) -> bool {
    let auth_path = dir.join("auth.json");
    if let Ok(raw) = std::fs::read_to_string(&auth_path) {
        if let Ok(parsed) = serde_json::from_str::<Value>(&raw) {
            if parsed
                .get("accessToken")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
            {
                return true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                "cursor-access-token",
                "-a",
                "cursor-user",
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn cursor_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let dir = cursor_dir();
    let config_path = dir.join("cli-config.json");
    let (email, display_name) = std::fs::read_to_string(&config_path)
        .ok()
        .map(|raw| parse_cursor_cli_config(&raw))
        .unwrap_or((None, None));
    let has_token = has_cursor_cli_token(&dir);
    if !has_token {
        return Ok(json!({
            "signedIn": false,
            "email": null,
            "displayName": null,
            "credentialSource": null,
            "planType": null,
            "tokenFresh": false,
            "error": null,
        }));
    }
    Ok(json!({
        "signedIn": true,
        "email": email,
        "displayName": display_name,
        "credentialSource": "cursor-cli",
        "planType": null,
        "tokenFresh": true,
        "error": null,
    }))
}

pub const ROUTES: Routes = &[("cursorAccounts.getStatus", cursor_get_status)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cursor_cli_identity() {
        let raw = r#"{ "authInfo": { "email": "dev@orca.sh", "displayName": "Dev" } }"#;
        assert_eq!(
            parse_cursor_cli_config(raw),
            (Some("dev@orca.sh".to_string()), Some("Dev".to_string()))
        );
        assert_eq!(parse_cursor_cli_config("{bad"), (None, None));
    }
}
