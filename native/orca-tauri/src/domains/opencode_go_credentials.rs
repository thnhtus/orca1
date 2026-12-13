use super::api::{Ctx, Routes};
use crate::os_keychain;
use serde_json::Value;

const ACCOUNT: &str = "opencode-go-api-key";
const LEGACY_FILE: &str = "opencode-go-api-key.enc";

fn opencode_go_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let configured = os_keychain::has_secret(ACCOUNT, Some(LEGACY_FILE))?;
    Ok(serde_json::json!({ "apiKeyConfigured": configured }))
}

fn opencode_go_save_api_key(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let key = params
        .as_ref()
        .and_then(|value| value.get("key"))
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode Go API key must be a string".to_string())?;
    os_keychain::save_secret(ACCOUNT, key)?;
    let configured = os_keychain::has_secret(ACCOUNT, Some(LEGACY_FILE))?;
    Ok(serde_json::json!({ "apiKeyConfigured": configured }))
}

fn opencode_go_clear_api_key(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(ACCOUNT, Some(LEGACY_FILE))?;
    let configured = os_keychain::has_secret(ACCOUNT, Some(LEGACY_FILE))?;
    Ok(serde_json::json!({ "apiKeyConfigured": configured }))
}

pub const ROUTES: Routes = &[
    ("opencodeGoCredentials.getStatus", opencode_go_get_status),
    ("opencodeGoCredentials.saveApiKey", opencode_go_save_api_key),
    ("opencodeGoCredentials.clearApiKey", opencode_go_clear_api_key),
];
