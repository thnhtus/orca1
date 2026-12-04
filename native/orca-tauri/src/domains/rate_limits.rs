use super::api::{to_host_value, Ctx, Routes};
use crate::os_keychain;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::Emitter;

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub(crate) fn compute_rate_limit_state() -> Value {
    let home = home_dir();
    let minimax_api_key =
        os_keychain::has_secret("minimax-api-key", Some("minimax-api-key.enc")).unwrap_or(false);
    let minimax_cookie =
        os_keychain::has_secret("minimax-session-cookie", Some("minimax-session-cookie.enc"))
            .unwrap_or(false);
    let opencode_go = os_keychain::has_secret("opencode-go-api-key", Some("opencode-go-api-key"))
        .unwrap_or(false)
        || std::env::var_os("OPENCODE_API_KEY").is_some_and(|v| !v.is_empty());
    let zcode =
        os_keychain::has_secret("zcode-plan-api-key", Some("zcode-plan-api-key")).unwrap_or(false);
    let grok = home.join(".grok/auth.json").is_file()
        || std::env::var_os("XAI_API_KEY").is_some_and(|v| !v.is_empty());
    let cursor = super::cursor_accounts::is_cursor_auth_configured(
        &super::cursor_accounts::CursorAuthPaths::default(),
    );

    // Real provider readings (network calls; synchronous in the host's curl-based design).
    let claude_reading = crate::rate_limit_providers::claude::fetch();
    let codex_reading = crate::rate_limit_providers::codex::fetch();
    let kimi_reading = crate::rate_limit_providers::kimi::fetch();
    let grok_reading = crate::rate_limit_providers::grok::fetch();
    let cursor_reading = crate::rate_limit_providers::cursor::fetch();
    let minimax_reading = crate::rate_limit_providers::minimax::fetch(&json!(null));
    let zcode_reading = crate::rate_limit_providers::zcode::fetch();
    let opencode_go_reading = crate::rate_limit_providers::opencode_go::fetch();

    json!({
        "claude": claude_reading,
        "codex": codex_reading,
        "opencodeGo": opencode_go_reading,
        "kimi": kimi_reading,
        "minimax": minimax_reading,
        "grok": grok_reading,
        "cursor": cursor_reading,
        "zcode": zcode_reading,
        "muse": Value::Null,
        "minimaxCookieConfigured": minimax_cookie,
        "minimaxApiKeyConfigured": minimax_api_key,
        "opencodeGoApiKeyConfigured": opencode_go,
        "grokAuthConfigured": grok,
        "cursorAuthConfigured": cursor,
        "zcodePlanApiKeyConfigured": zcode,
        "claudeTarget": { "runtime": "host", "wslDistro": Value::Null },
        "codexTarget": { "runtime": "host", "wslDistro": Value::Null },
        "inactiveClaudeAccounts": [],
        "inactiveCodexAccounts": [],
        "antigravityAccounts": [],
    })
}

fn rate_limits_get(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(compute_rate_limit_state())
}

fn rate_limits_refresh(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let state = compute_rate_limit_state();
    let _ = ctx.app.emit("host:rateLimits:update", &state);
    Ok(state)
}

fn rate_limits_refresh_on_owner_return(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let state = compute_rate_limit_state();
    let _ = ctx.app.emit("host:rateLimits:update", &state);
    Ok(Value::Null)
}

fn rate_limits_refresh_target(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(compute_rate_limit_state())
}

fn rate_limits_consume_codex_credit(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    to_host_value(json!({
        "outcome": "noCredit",
        "state": compute_rate_limit_state(),
    }))
}

fn rate_limits_noop(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn rate_limits_read_target_usage(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("rateLimits.get", rate_limits_get),
    ("rateLimits.refresh", rate_limits_refresh),
    (
        "rateLimits.refreshOnOwnerReturn",
        rate_limits_refresh_on_owner_return,
    ),
    (
        "rateLimits.refreshCodexForTarget",
        rate_limits_refresh_target,
    ),
    (
        "rateLimits.consumeCodexResetCredit",
        rate_limits_consume_codex_credit,
    ),
    (
        "rateLimits.refreshClaudeForTarget",
        rate_limits_refresh_target,
    ),
    ("rateLimits.fetchInactiveClaudeAccounts", rate_limits_noop),
    ("rateLimits.fetchInactiveCodexAccounts", rate_limits_noop),
    ("rateLimits.refreshGrok", rate_limits_refresh),
    (
        "rateLimits.readUsageForRuntimeTarget",
        rate_limits_read_target_usage,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_complete_rate_limit_state_shape() {
        let state = compute_rate_limit_state();
        assert_eq!(state["claudeTarget"]["runtime"], "host");
        assert!(state["inactiveClaudeAccounts"].is_array());
        assert!(state["antigravityAccounts"].is_array());
    }
}
