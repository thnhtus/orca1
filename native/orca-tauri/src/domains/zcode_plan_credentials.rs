use super::api::{Ctx, Routes};
use crate::os_keychain;
use serde_json::{json, Value};
use std::path::PathBuf;

const ACCOUNT: &str = "zcode-plan-api-key";
const LEGACY_FILE: &str = "zcode-plan-api-key.enc";
const ENVELOPE_PREFIX: &str = "orca-zcode-plan-api-key:v1:";

fn zcode_cli_config_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".zcode").join("cli").join("config.json"))
}

fn is_supported_zcode_base_url(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if !matches!(port, None | Some("443")) {
        return false;
    }
    matches!(
        host,
        "api.z.ai" | "open.bigmodel.cn" | "dev.bigmodel.cn"
    )
}

fn has_zcode_cli_plan_credentials_from_str(contents: &str) -> bool {
    let Ok(config) = serde_json::from_str::<Value>(contents) else {
        return false;
    };
    let main_provider = match config.get("model") {
        Some(Value::String(s)) => s.as_str(),
        Some(Value::Object(map)) => map.get("main").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    let Some((provider, model_name)) = main_provider.split_once('/') else {
        return false;
    };
    if provider.is_empty() || model_name.is_empty() {
        return false;
    }
    let Some(options) = config
        .get("provider")
        .and_then(|p| p.get(provider))
        .and_then(|p| p.get("options"))
    else {
        return false;
    };
    let Some(api_key) = options.get("apiKey").and_then(Value::as_str) else {
        return false;
    };
    if api_key.trim().is_empty() || api_key.contains(['\r', '\n']) {
        return false;
    }
    let Some(base_url) = options.get("baseURL").and_then(Value::as_str) else {
        return false;
    };
    is_supported_zcode_base_url(base_url)
}

fn has_zcode_cli_plan_credentials() -> bool {
    let Some(path) = zcode_cli_config_path() else {
        return false;
    };
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    has_zcode_cli_plan_credentials_from_str(&contents)
}

fn validate_single_line_key(params: &Option<Value>) -> Result<String, String> {
    let raw = params
        .as_ref()
        .and_then(|value| value.get("key"))
        .and_then(Value::as_str)
        .ok_or_else(|| "GLM Coding Plan API key must be a string".to_string())?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("GLM Coding Plan API key is required".to_string());
    }
    if trimmed.contains(['\r', '\n']) {
        return Err("GLM Coding Plan API key must be a single line".to_string());
    }
    Ok(trimmed.to_string())
}

fn build_status() -> Result<Value, String> {
    let api_key_configured = os_keychain::has_secret(ACCOUNT, Some(LEGACY_FILE))?;
    let api_key_protection =
        os_keychain::secret_protection(ACCOUNT, Some(LEGACY_FILE), Some(ENVELOPE_PREFIX))?;
    Ok(json!({
        "apiKeyConfigured": api_key_configured,
        "zcodeCliConfigured": has_zcode_cli_plan_credentials(),
        "apiKeyProtection": api_key_protection,
    }))
}

fn zcode_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    build_status()
}

fn zcode_save_api_key(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let key = validate_single_line_key(&params)?;
    os_keychain::save_secret(ACCOUNT, &key)?;
    build_status()
}

fn zcode_clear_api_key(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(ACCOUNT, Some(LEGACY_FILE))?;
    build_status()
}

pub const ROUTES: Routes = &[
    ("zcodePlanCredentials.getStatus", zcode_get_status),
    ("zcodePlanCredentials.saveApiKey", zcode_save_api_key),
    ("zcodePlanCredentials.clearApiKey", zcode_clear_api_key),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_single_line_zcode_api_key() {
        assert_eq!(
            validate_single_line_key(&Some(json!({ "key": "  sk-zcode-123  " }))).unwrap(),
            "sk-zcode-123"
        );
        assert!(validate_single_line_key(&Some(json!({ "key": "   " }))).is_err());
        assert!(validate_single_line_key(&Some(json!({ "key": "a\nb" }))).is_err());
        assert!(validate_single_line_key(&Some(json!({ "key": 123 }))).is_err());
    }

    #[test]
    fn detects_valid_zcode_cli_config() {
        let valid = r#"{
            "model": "zai/glm-4.5",
            "provider": {
                "zai": {
                    "options": {
                        "apiKey": "sk-test",
                        "baseURL": "https://api.z.ai/api/paas/v4"
                    }
                }
            }
        }"#;
        assert!(has_zcode_cli_plan_credentials_from_str(valid));

        let wrong_host = r#"{
            "model": "zai/glm-4.5",
            "provider": {
                "zai": {
                    "options": {
                        "apiKey": "sk-test",
                        "baseURL": "https://example.com"
                    }
                }
            }
        }"#;
        assert!(!has_zcode_cli_plan_credentials_from_str(wrong_host));
    }
}
