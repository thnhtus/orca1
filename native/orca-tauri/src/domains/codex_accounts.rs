use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

fn pending_login_url() -> &'static Mutex<Option<String>> {
    static PENDING: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

fn pane_launch_lanes() -> &'static Mutex<HashMap<String, String>> {
    static LANES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    LANES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn codex_system_default_identity() -> Value {
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".codex")));
    let auth_path = codex_home.map(|h| h.join("auth.json"));
    let Some(path) = auth_path.filter(|p| p.is_file()) else {
        let has_env_key = std::env::var("OPENAI_API_KEY")
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);
        return json!({
            "hasAuth": false,
            "authKind": if has_env_key { "api-key" } else { "none" },
            "email": Value::Null,
            "providerAccountId": Value::Null,
            "workspaceLabel": Value::Null,
        });
    };

    let Ok(content) = fs::read_to_string(&path) else {
        return json!({
            "hasAuth": true,
            "authKind": "none",
            "email": Value::Null,
            "providerAccountId": Value::Null,
            "workspaceLabel": Value::Null,
        });
    };
    let parsed: Value = serde_json::from_str(&content).unwrap_or_else(|_| json!({}));
    let has_tokens = parsed.get("tokens").is_some();
    let has_key = parsed
        .get("OPENAI_API_KEY")
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let auth_kind = if has_tokens {
        "oauth"
    } else if has_key {
        "api-key"
    } else {
        "none"
    };
    let account_id = parsed
        .get("tokens")
        .and_then(|t| t.get("account_id"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "hasAuth": true,
        "authKind": auth_kind,
        "email": Value::Null,
        "providerAccountId": account_id,
        "workspaceLabel": Value::Null,
    })
}

pub fn load_state(app: &tauri::AppHandle) -> Result<Value, String> {
    let stored = storage::read_optional_profile_state_domain(app, "codexAccounts")?;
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

    Ok(json!({
        "accounts": accounts,
        "activeAccountId": active,
        "activeAccountIdsByRuntime": by_runtime,
        "systemDefault": codex_system_default_identity(),
    }))
}

fn save_state(app: &tauri::AppHandle, state: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(app, "codexAccounts", state, None)?;
    Ok(())
}

fn set_pending_url(ctx: &Ctx<'_>, url: Option<String>) {
    if let Ok(mut guard) = pending_login_url().lock() {
        *guard = url.clone();
    }
    let _ = ctx.window.emit("host:codexAccounts:pendingLoginUrlChanged", url);
}

fn codex_accounts_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    load_state(ctx.app)
}

fn codex_accounts_add(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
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
        "email": format!("codex-account-{idx}@local"),
        "managedHomeRuntime": runtime,
        "wslDistro": wsl_distro,
        "createdAt": now,
        "updatedAt": now,
        "lastAuthenticatedAt": now,
    });
    if let Some(arr) = state["accounts"].as_array_mut() {
        arr.push(entry);
    }
    save_state(ctx.app, &state)?;
    set_pending_url(ctx, None);
    Ok(state)
}

fn codex_accounts_cancel_pending_login(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let had = pending_login_url()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .is_some();
    set_pending_url(ctx, None);
    Ok(Value::Bool(had))
}

fn codex_accounts_get_pending_login_url(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let url = pending_login_url().lock().ok().and_then(|g| g.clone());
    Ok(url.map(Value::String).unwrap_or(Value::Null))
}

fn codex_accounts_reauthenticate(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let account_id = params
        .as_ref()
        .and_then(|p| p.get("accountId"))
        .and_then(Value::as_str)
        .ok_or("accountId is required")?;
    let activate_if_empty = params
        .as_ref()
        .and_then(|p| p.get("activateIfSelectionWasEmpty"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut state = load_state(ctx.app)?;
    let now = catalog::now_ms();
    if let Some(arr) = state["accounts"].as_array_mut() {
        for acc in arr.iter_mut() {
            if acc.get("id").and_then(Value::as_str) == Some(account_id) {
                acc["updatedAt"] = json!(now);
                acc["lastAuthenticatedAt"] = json!(now);
            }
        }
    }
    if activate_if_empty && state["activeAccountId"].is_null() {
        state["activeAccountId"] = json!(account_id);
        state["activeAccountIdsByRuntime"]["host"] = json!(account_id);
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn codex_accounts_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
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

fn codex_accounts_rename(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("codexAccounts.rename requires args")?;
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

fn codex_accounts_select(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("codexAccounts.select requires args")?;
    let account_id = args
        .get("accountId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let runtime = args
        .get("runtime")
        .and_then(Value::as_str)
        .unwrap_or("host");
    let wsl_distro = args.get("wslDistro").and_then(Value::as_str);

    let mut state = load_state(ctx.app)?;
    if runtime == "wsl" {
        if let Some(distro) = wsl_distro {
            state["activeAccountIdsByRuntime"]["wsl"][distro] =
                account_id.clone().map(Value::String).unwrap_or(Value::Null);
        }
    } else {
        state["activeAccountId"] = account_id.clone().map(Value::String).unwrap_or(Value::Null);
        state["activeAccountIdsByRuntime"]["host"] =
            account_id.map(Value::String).unwrap_or(Value::Null);
    }
    save_state(ctx.app, &state)?;
    Ok(state)
}

fn codex_accounts_list_stale_panes(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let state = load_state(ctx.app)?;
    let active = state["activeAccountId"].as_str().map(str::to_string);
    let pty_ids: Vec<String> = params
        .as_ref()
        .and_then(|p| p.get("ptyIds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut stale = Vec::new();
    if let Ok(lanes) = pane_launch_lanes().lock() {
        for pty_id in pty_ids {
            if let Some(launch) = lanes.get(&pty_id) {
                let launch_opt = if launch.is_empty() {
                    None
                } else {
                    Some(launch.clone())
                };
                if launch_opt != active {
                    stale.push(json!({
                        "ptyId": pty_id,
                        "launchAccountId": launch_opt,
                        "activeAccountId": active,
                    }));
                }
            }
        }
    }
    Ok(Value::Array(stale))
}

fn codex_accounts_list_recorded_pane_lanes(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let pty_ids: Vec<String> = params
        .as_ref()
        .and_then(|p| p.get("ptyIds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut map = serde_json::Map::new();
    if let Ok(lanes) = pane_launch_lanes().lock() {
        for id in pty_ids {
            if let Some(val) = lanes.get(&id) {
                map.insert(id, Value::String(val.clone()));
            }
        }
    }
    Ok(Value::Object(map))
}

fn codex_accounts_forget_stale_panes(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let pty_ids: Vec<String> = params
        .as_ref()
        .and_then(|p| p.get("ptyIds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if let Ok(mut lanes) = pane_launch_lanes().lock() {
        for id in pty_ids {
            lanes.remove(&id);
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("codexAccounts.list", codex_accounts_list),
    ("codexAccounts.add", codex_accounts_add),
    (
        "codexAccounts.cancelPendingLogin",
        codex_accounts_cancel_pending_login,
    ),
    (
        "codexAccounts.getPendingLoginUrl",
        codex_accounts_get_pending_login_url,
    ),
    (
        "codexAccounts.reauthenticate",
        codex_accounts_reauthenticate,
    ),
    ("codexAccounts.remove", codex_accounts_remove),
    ("codexAccounts.rename", codex_accounts_rename),
    ("codexAccounts.select", codex_accounts_select),
    (
        "codexAccounts.listStalePanes",
        codex_accounts_list_stale_panes,
    ),
    (
        "codexAccounts.listRecordedPaneLanes",
        codex_accounts_list_recorded_pane_lanes,
    ),
    (
        "codexAccounts.forgetStalePanes",
        codex_accounts_forget_stale_panes,
    ),
];
