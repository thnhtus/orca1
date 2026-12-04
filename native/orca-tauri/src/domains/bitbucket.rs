use super::api::{to_host_value, Ctx, Routes};
use crate::os_keychain;
use serde_json::{json, Value};
use std::process::Command;

const BITBUCKET_ACCOUNT: &str = "bitbucket-cloud";
const DEFAULT_BASE_URL: &str = "https://api.bitbucket.org/2.0";

fn clean_str(val: Option<&Value>) -> Option<String> {
    val.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn validate_bitbucket_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Invalid Bitbucket base URL.".to_string());
    }
    if trimmed.contains(char::is_whitespace) {
        return Err("Invalid Bitbucket base URL.".to_string());
    }
    Ok(trimmed.to_string())
}

fn verify_bitbucket_credentials(
    base_url: &str,
    auth_mode: &str,
    token: Option<&str>,
    email: Option<&str>,
    api_token: Option<&str>,
) -> Result<Option<String>, String> {
    let endpoint = format!("{}/user", base_url.trim_end_matches('/'));
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "10", "-w", "\n%{http_code}"]);
    match auth_mode {
        "token" => {
            let tok = token.ok_or_else(|| "accessTokenRequired".to_string())?;
            cmd.args(["-H", &format!("Authorization: Bearer {tok}")]);
        }
        "basic" => {
            let em = email.ok_or_else(|| "emailAndApiTokenRequired".to_string())?;
            let at = api_token.ok_or_else(|| "emailAndApiTokenRequired".to_string())?;
            cmd.args(["-u", &format!("{em}:{at}")]);
        }
        _ => return Err("invalidInput".to_string()),
    }
    cmd.arg(&endpoint);

    let output = cmd.output().map_err(|_| "unreachable".to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines: Vec<&str> = stdout.lines().collect();
    let status = lines
        .pop()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(0);
    if !output.status.success() || status == 0 {
        return Err("unreachable".to_string());
    }
    if status == 401 || status == 403 {
        return Err("rejected".to_string());
    }
    if !(200..300).contains(&status) {
        return Err("rejected".to_string());
    }
    let body = lines.join("\n");
    let account = serde_json::from_str::<Value>(&body).ok().and_then(|v| {
        clean_str(v.get("username"))
            .or_else(|| clean_str(v.get("display_name")))
            .or_else(|| clean_str(v.get("nickname")))
    });
    Ok(account)
}

fn bitbucket_connect(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(json!({
            "ok": false,
            "errorCode": "invalidInput",
            "error": "Invalid Bitbucket credentials"
        }));
    };
    let auth_mode = params
        .get("authMode")
        .and_then(Value::as_str)
        .unwrap_or("token");
    let access_token = clean_str(params.get("accessToken"));
    let email = clean_str(params.get("email"));
    let api_token = clean_str(params.get("apiToken"));
    let base_url = match clean_str(params.get("baseUrl")) {
        Some(raw) => match validate_bitbucket_base_url(&raw) {
            Ok(valid) => valid,
            Err(_) => {
                return Ok(json!({
                    "ok": false,
                    "errorCode": "invalidInput",
                    "error": "Invalid Bitbucket credentials"
                }))
            }
        },
        None => DEFAULT_BASE_URL.to_string(),
    };

    if auth_mode == "token" && access_token.is_none() {
        return Ok(json!({
            "ok": false,
            "errorCode": "accessTokenRequired",
            "error": "Enter an access token."
        }));
    }
    if auth_mode == "basic" && (email.is_none() || api_token.is_none()) {
        return Ok(json!({
            "ok": false,
            "errorCode": "emailAndApiTokenRequired",
            "error": "Enter both an email and an API token."
        }));
    }

    match verify_bitbucket_credentials(
        &base_url,
        auth_mode,
        access_token.as_deref(),
        email.as_deref(),
        api_token.as_deref(),
    ) {
        Ok(account) => {
            let record = json!({
                "authMode": auth_mode,
                "accessToken": access_token,
                "email": email,
                "apiToken": api_token,
                "baseUrl": base_url,
                "account": account,
            });
            os_keychain::save_secret(BITBUCKET_ACCOUNT, &record.to_string())?;
            to_host_value(json!({
                "ok": true,
                "account": account,
            }))
        }
        Err(code) => {
            let msg = match code.as_str() {
                "rejected" => "Bitbucket rejected these credentials. Check the email and token, then try again.",
                "unreachable" => "Could not reach Bitbucket. Check your connection or the API base URL, then try again.",
                _ => "Invalid Bitbucket credentials",
            };
            to_host_value(json!({
                "ok": false,
                "errorCode": code,
                "error": msg,
            }))
        }
    }
}

fn bitbucket_disconnect(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(BITBUCKET_ACCOUNT, None)?;
    Ok(Value::Null)
}

fn bitbucket_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(tok) = std::env::var("BITBUCKET_TOKEN") {
        if !tok.trim().is_empty() {
            return to_host_value(json!({
                "configured": true,
                "credentialProtection": Value::Null,
                "source": "environment",
                "account": Value::Null,
                "authMode": "token",
                "email": Value::Null,
                "baseUrl": DEFAULT_BASE_URL,
            }));
        }
    }

    let protection = os_keychain::secret_protection(BITBUCKET_ACCOUNT, None, None);
    let Ok(Some(raw)) = os_keychain::read_secret(BITBUCKET_ACCOUNT, None, None) else {
        return to_host_value(json!({
            "configured": false,
            "credentialProtection": protection,
            "source": "none",
            "account": Value::Null,
            "authMode": Value::Null,
            "email": Value::Null,
            "baseUrl": Value::Null,
        }));
    };

    let parsed = serde_json::from_str::<Value>(&raw).unwrap_or(Value::Null);
    to_host_value(json!({
        "configured": parsed.is_object(),
        "credentialProtection": protection,
        "source": "stored",
        "account": parsed.get("account").cloned().unwrap_or(Value::Null),
        "authMode": parsed.get("authMode").cloned().unwrap_or(Value::Null),
        "email": parsed.get("email").cloned().unwrap_or(Value::Null),
        "baseUrl": parsed.get("baseUrl").cloned().unwrap_or(Value::String(DEFAULT_BASE_URL.to_string())),
    }))
}

pub const ROUTES: Routes = &[
    ("bitbucket.connect", bitbucket_connect),
    ("bitbucket.disconnect", bitbucket_disconnect),
    ("bitbucket.status", bitbucket_status),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_bitbucket_base_url_schemes() {
        assert_eq!(
            validate_bitbucket_base_url("https://api.bitbucket.org/2.0/").unwrap(),
            "https://api.bitbucket.org/2.0"
        );
        assert!(validate_bitbucket_base_url("file:///tmp").is_err());
        assert!(validate_bitbucket_base_url("https://bad host.example").is_err());
    }
}
