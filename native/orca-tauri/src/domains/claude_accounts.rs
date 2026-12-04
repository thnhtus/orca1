use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

fn pending_sign_in_link() -> &'static Mutex<Option<String>> {
    static LINK: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    LINK.get_or_init(|| Mutex::new(None))
}

fn claude_home() -> Option<String> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(|p| PathBuf::from(p).to_string_lossy().to_string())
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".claude").to_string_lossy().to_string())
        })
}

fn load_state(app: &tauri::AppHandle) -> Result<Value, String> {
    let stored = storage::read_optional_profile_state_domain(app, "claudeAccounts")?;
    let obj = stored.and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let accounts = obj
        .get("accounts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let active = obj
        .get("activeAccountId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let by_runtime = obj
        .get("activeAccountIdsByRuntime")
        .cloned()
        .unwrap_or_else(|| json!({ "host": active, "wsl": {} }));

    let mut out = json!({
        "accounts": accounts,
        "activeAccountId": active,
        "activeAccountIdsByRuntime": by_runtime,
    });
    if !accounts.is_empty() {
        if let Some(home) = claude_home() {
            out.as_object_mut()
                .unwrap()
                .insert("systemDefaultHome".to_string(), Value::String(home));
        }
    }
    Ok(out)
}

fn save_state(app: &tauri::AppHandle, state: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(app, "claudeAccounts", state, None)?;
    Ok(())
}

fn claude_accounts_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    load_state(ctx.app)
}

fn claude_accounts_add(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let runtime = params
        .as_ref()
        .and_then(|p| p.get("runtime"))
        .and_then(Value::as_str)
        .unwrap_or("host");
    let wsl_distro = params
        .as_ref()
        .and_then(|p| p.get("wslDistro"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut state = load_state(ctx.app)?;
    let now = catalog::now_ms();
    let id = catalog::random_id()?;
    let idx = state["accounts"].as_array().map(|a| a.len() + 1).unwrap_or(1);
    let entry = json!({
        "id": id,
        "email": format!("claude-account-{idx}@local"),
        "managedAuthRuntime": runtime,
        "wslDistro": wsl_distro,
        "authMethod": "subscription-oauth",
        "createdAt": now,
        "updatedAt": now,
        "lastAuthenticatedAt": now,
    });
    if let Some(arr) = state["accounts"].as_array_mut() {
        arr.push(entry);
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn claude_accounts_cancel_pending_login(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let had = if let Ok(mut guard) = pending_sign_in_link().lock() {
        guard.take().is_some()
    } else {
        false
    };
    Ok(Value::Bool(had))
}

fn claude_accounts_reauthenticate(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let account_id = params
        .as_ref()
        .and_then(|p| p.get("accountId"))
        .and_then(Value::as_str)
        .ok_or("accountId is required")?;
    let mut state = load_state(ctx.app)?;
    let now = catalog::now_ms();
    if let Some(arr) = state["accounts"].as_array_mut() {
        for acc in arr.iter_mut() {
            if acc.get("id").and_then(Value::as_str) == Some(account_id) {
                acc["updatedAt"] = json!(now);
                acc["lastAuthenticatedAt"] = json!(now);
                if let Some(obj) = acc.as_object_mut() {
                    obj.remove("needsSignIn");
                }
            }
        }
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn claude_accounts_wait_for_sign_in_link(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let link = pending_sign_in_link().lock().ok().and_then(|g| g.clone());
    Ok(link.map(Value::String).unwrap_or(Value::Null))
}

fn claude_accounts_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let account_id = params
        .as_ref()
        .and_then(|p| p.get("accountId"))
        .and_then(Value::as_str)
        .ok_or("accountId is required")?;
    let mut state = load_state(ctx.app)?;
    if let Some(arr) = state["accounts"].as_array_mut() {
        arr.retain(|a| a.get("id").and_then(Value::as_str) != Some(account_id));
    }
    if state["activeAccountId"].as_str() == Some(account_id) {
        state["activeAccountId"] = Value::Null;
        state["activeAccountIdsByRuntime"]["host"] = Value::Null;
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn claude_accounts_rename(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("claudeAccounts.rename requires args")?;
    let account_id = args
        .get("accountId")
        .and_then(Value::as_str)
        .ok_or("accountId is required")?;
    let display_name = args
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut state = load_state(ctx.app)?;
    let now = catalog::now_ms();
    if let Some(arr) = state["accounts"].as_array_mut() {
        for acc in arr.iter_mut() {
            if acc.get("id").and_then(Value::as_str) == Some(account_id) {
                if let Some(obj) = acc.as_object_mut() {
                    match display_name {
                        Some(ref n) => {
                            obj.insert("displayName".to_string(), Value::String(n.clone()));
                        }
                        None => {
                            obj.remove("displayName");
                        }
                    }
                    obj.insert("updatedAt".to_string(), json!(now));
                }
            }
        }
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn claude_accounts_select(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("claudeAccounts.select requires args")?;
    let account_id = args
        .get("accountId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let runtime = args
        .get("runtime")
        .and_then(Value::as_str)
        .unwrap_or("host");
    let wsl_distro = args.get("wslDistro").and_then(Value::as_str);

    let before_state = load_state(ctx.app)?;
    let before_id = before_state["activeAccountId"].clone();
    let mut after_state = before_state.clone();
    if runtime == "wsl" {
        if let Some(distro) = wsl_distro {
            after_state["activeAccountIdsByRuntime"]["wsl"][distro] =
                account_id.clone().map(Value::String).unwrap_or(Value::Null);
        }
    } else {
        after_state["activeAccountId"] =
            account_id.clone().map(Value::String).unwrap_or(Value::Null);
        after_state["activeAccountIdsByRuntime"]["host"] =
            account_id.clone().map(Value::String).unwrap_or(Value::Null);
    }
    save_state(ctx.app, &after_state)?;
    let target = if runtime == "wsl" {
        json!({ "runtime": "wsl", "wslDistro": wsl_distro })
    } else {
        json!({ "runtime": "host" })
    };
    let _ = ctx.window.emit(
        "host:claudeAccounts:selectedElsewhere",
        json!({
            "target": target,
            "before": { "state": before_state, "accountId": before_id },
            "after": { "state": after_state, "accountId": account_id },
        }),
    );
    Ok(after_state)
}

fn claude_accounts_move_unheld_running_sessions(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "restarting": 0, "notMoved": 0 }))
}

pub const ROUTES: Routes = &[
    ("claudeAccounts.list", claude_accounts_list),
    ("claudeAccounts.add", claude_accounts_add),
    (
        "claudeAccounts.cancelPendingLogin",
        claude_accounts_cancel_pending_login,
    ),
    (
        "claudeAccounts.reauthenticate",
        claude_accounts_reauthenticate,
    ),
    (
        "claudeAccounts.waitForSignInLink",
        claude_accounts_wait_for_sign_in_link,
    ),
    ("claudeAccounts.remove", claude_accounts_remove),
    ("claudeAccounts.rename", claude_accounts_rename),
    ("claudeAccounts.select", claude_accounts_select),
    (
        "claudeAccounts.moveUnheldRunningSessions",
        claude_accounts_move_unheld_running_sessions,
    ),
];
