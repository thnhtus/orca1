use super::api::{Ctx, Routes};
use crate::os_keychain;
use serde_json::{json, Value};

const API_KEY_ACCOUNT: &str = "minimax-api-key";
const API_KEY_LEGACY_FILE: &str = "minimax-api-key.enc";
const API_KEY_PREFIX: &str = "orca-minimax-api-key:v1:";

const COOKIE_ACCOUNT: &str = "minimax-session-cookie";
const COOKIE_LEGACY_FILE: &str = "minimax-session-cookie.enc";
const COOKIE_PREFIX: &str = "orca-minimax-cookie:v1:";

fn validate_single_line_secret(
    params: &Option<Value>,
    field: &str,
    label: &str,
) -> Result<String, String> {
    let raw = params
        .as_ref()
        .and_then(|value| value.get(field))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} must be a string"))?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{label} is required"));
    }
    if trimmed.contains(['\r', '\n']) {
        return Err(format!("{label} must be a single line"));
    }
    Ok(trimmed.to_string())
}

fn build_status() -> Result<Value, String> {
    let cookie_configured = os_keychain::has_secret(COOKIE_ACCOUNT, Some(COOKIE_LEGACY_FILE))?;
    let api_key_configured = os_keychain::has_secret(API_KEY_ACCOUNT, Some(API_KEY_LEGACY_FILE))?;
    let cookie_protection = if cookie_configured {
        os_keychain::secret_protection(
            COOKIE_ACCOUNT,
            Some(COOKIE_LEGACY_FILE),
            Some(COOKIE_PREFIX),
        )?
    } else {
        None
    };
    let api_key_protection = if api_key_configured {
        os_keychain::secret_protection(
            API_KEY_ACCOUNT,
            Some(API_KEY_LEGACY_FILE),
            Some(API_KEY_PREFIX),
        )?
    } else {
        None
    };
    Ok(json!({
        "configured": cookie_configured || api_key_configured,
        "cookieConfigured": cookie_configured,
        "apiKeyConfigured": api_key_configured,
        "cookieProtection": cookie_protection,
        "apiKeyProtection": api_key_protection,
        "sessionCookieSupported": true,
    }))
}

fn minimax_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    build_status()
}

fn minimax_save_cookie(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let cookie = validate_single_line_secret(&params, "cookie", "MiniMax session cookie")?;
    os_keychain::save_secret(COOKIE_ACCOUNT, &cookie)?;
    build_status()
}

fn minimax_clear_cookie(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(COOKIE_ACCOUNT, Some(COOKIE_LEGACY_FILE))?;
    build_status()
}

fn minimax_save_api_key(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let key = validate_single_line_secret(&params, "key", "MiniMax API key")?;
    os_keychain::save_secret(API_KEY_ACCOUNT, &key)?;
    build_status()
}

fn minimax_clear_api_key(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(API_KEY_ACCOUNT, Some(API_KEY_LEGACY_FILE))?;
    build_status()
}

pub const ROUTES: Routes = &[
    ("minimaxCredentials.getStatus", minimax_get_status),
    ("minimaxCredentials.saveCookie", minimax_save_cookie),
    ("minimaxCredentials.clearCookie", minimax_clear_cookie),
    ("minimaxCredentials.saveApiKey", minimax_save_api_key),
    ("minimaxCredentials.clearApiKey", minimax_clear_api_key),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_single_line_minimax_inputs() {
        assert_eq!(
            validate_single_line_secret(
                &Some(json!({ "cookie": "  session=abc  " })),
                "cookie",
                "MiniMax session cookie"
            )
            .unwrap(),
            "session=abc"
        );
        assert!(validate_single_line_secret(
            &Some(json!({ "key": "bad\nkey" })),
            "key",
            "MiniMax API key"
        )
        .is_err());
        assert!(validate_single_line_secret(
            &Some(json!({ "key": "   " })),
            "key",
            "MiniMax API key"
        )
        .is_err());
    }
}
