use super::api::{to_host_value, Ctx, Routes};
use crate::os_keychain;
use crate::rate_limit_providers::codex_reset_credit::{self, ConsumePorts, Ledger, Scope, Target};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

/// The host spends one credit at a time, so the ledger stays in step with the provider.
fn consume_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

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
    let muse_reading = crate::rate_limit_providers::muse::fetch();

    json!({
        "claude": claude_reading,
        "codex": codex_reading,
        "opencodeGo": opencode_go_reading,
        "kimi": kimi_reading,
        "minimax": minimax_reading,
        "grok": grok_reading,
        "cursor": cursor_reading,
        "zcode": zcode_reading,
        "muse": muse_reading,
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
    // TS store treats this as a side-effect refresh; return null for API compat.
    Ok(Value::Null)
}

fn rate_limits_refresh_target(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(compute_rate_limit_state())
}

fn rate_limits_consume_codex_credit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let _guard = consume_lock()
        .lock()
        .map_err(|_| "Codex reset queue is unavailable.".to_string())?;
    let idempotency_key = params
        .as_ref()
        .and_then(|value| value.get("idempotencyKey"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| super::profile_catalog::random_id().unwrap_or_default());
    let outcome = consume_codex_reset_credit(ctx, &idempotency_key)?;
    let state = compute_rate_limit_state();
    let _ = ctx.app.emit("host:rateLimits:update", &state);
    to_host_value(json!({ "outcome": outcome, "state": state }))
}

fn consume_codex_reset_credit(ctx: &Ctx<'_>, idempotency_key: &str) -> Result<String, String> {
    let mut ledger = Ledger::parse(
        crate::storage::read_optional_profile_state_domain(
            ctx.app,
            codex_reset_credit::LEDGER_DOMAIN,
        )?
        .as_ref(),
    )?;
    let accounts = super::codex_accounts::load_state(ctx.app)?;
    let target = Target::host();
    let account = codex_reset_credit::selected_account(&accounts, &target);
    let scope: Scope = codex_reset_credit::build_scope(
        &target,
        account,
        &crate::rate_limit_providers::codex::fetch().into(),
    )?;
    let persist = |next: &Ledger| {
        crate::storage::write_profile_state_domain(
            ctx.app,
            codex_reset_credit::LEDGER_DOMAIN,
            &next.to_value(),
            None,
        )
        .map(|_| ())
    };
    let redeem = |key: &str| {
        codex_reset_credit::redeem_at_home(key, &crate::rate_limit_providers::codex::codex_home())
    };
    let ports = ConsumePorts {
        persist: &persist,
        redeem: &redeem,
    };
    codex_reset_credit::consume(&mut ledger, &ports, idempotency_key, scope)
}

fn rate_limits_noop(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn provider_reading(provider: &str) -> Value {
    match provider {
        "claude" => Value::Object(crate::rate_limit_providers::claude::fetch()),
        "codex" => Value::Object(crate::rate_limit_providers::codex::fetch()),
        "grok" => Value::Object(crate::rate_limit_providers::grok::fetch()),
        "kimi" => Value::Object(crate::rate_limit_providers::kimi::fetch()),
        "minimax" => Value::Object(crate::rate_limit_providers::minimax::fetch(&json!(null))),
        "opencodeGo" => Value::Object(crate::rate_limit_providers::opencode_go::fetch()),
        "zcode" => Value::Object(crate::rate_limit_providers::zcode::fetch()),
        "cursor" => Value::Object(crate::rate_limit_providers::cursor::fetch()),
        "muse" => Value::Object(crate::rate_limit_providers::muse::fetch()),
        _ => Value::Null,
    }
}

fn rate_limits_read_target_usage(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or(Value::Null);
    let runtime = params
        .get("target")
        .and_then(|t| t.get("runtime"))
        .and_then(Value::as_str)
        .unwrap_or("host");

    // Accept both shapes:
    // - { target, providers: ["claude","codex"] } (current renderer)
    // - { target, provider: "claude" } (legacy/single)
    let providers: Vec<String> = params
        .get("providers")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .or_else(|| {
            params
                .get("provider")
                .and_then(Value::as_str)
                .map(|p| vec![p.to_string()])
        })
        .unwrap_or_else(|| vec!["claude".into(), "codex".into()]);

    let mut out = serde_json::Map::new();
    for provider in providers {
        // ponytail: WSL target probing not wired; host-only to avoid fake data.
        let reading = if runtime == "host" {
            provider_reading(&provider)
        } else {
            Value::Null
        };
        if !reading.is_null() {
            out.insert(
                provider.clone(),
                json!({ "accountId": format!("{runtime}:default"), "reading": reading }),
            );
        }
    }
    to_host_value(Value::Object(out))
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
