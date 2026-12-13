use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Emitter;

fn pending_checkouts() -> &'static Mutex<Vec<Value>> {
    static PENDING: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(Vec::new()))
}

fn provision_tokens() -> &'static Mutex<std::collections::HashMap<String, Arc<AtomicBool>>> {
    static TOKENS: OnceLock<Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>> =
        OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub fn filter_credential_env_names<I: IntoIterator<Item = String>>(keys: I) -> Vec<String> {
    let mut names: HashSet<String> = HashSet::new();
    for key in keys {
        let upper = key.to_ascii_uppercase();
        if upper.contains("TOKEN")
            || upper.contains("SECRET")
            || upper.contains("PASSWORD")
            || upper.contains("PASSWD")
            || upper.contains("API_KEY")
            || upper.contains("ACCESS_KEY")
            || upper.contains("CREDENTIAL")
            || upper.contains("_AUTH")
        {
            names.insert(key);
        }
    }
    let mut sorted: Vec<String> = names.into_iter().collect();
    sorted.sort();
    sorted
}

fn load_runtimes(app: &tauri::AppHandle) -> Result<Vec<Value>, String> {
    Ok(
        storage::read_optional_profile_state_domain(app, "ephemeralVmRuntimes")?
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default(),
    )
}

fn save_runtimes(app: &tauri::AppHandle, ctx: &Ctx<'_>, rows: Vec<Value>) -> Result<(), String> {
    storage::write_profile_state_domain(app, "ephemeralVmRuntimes", &Value::Array(rows), None)?;
    let _ = ctx.window.emit("host:ephemeralVm:runtimesChanged", ());
    Ok(())
}

fn read_recipes_for_repo_path(repo_path: &str) -> (Vec<Value>, Vec<Value>) {
    let yaml_path = PathBuf::from(repo_path).join("orca.yaml");
    let Ok(text) = fs::read_to_string(&yaml_path) else {
        return (Vec::new(), Vec::new());
    };
    let mut recipes = Vec::new();
    let diagnostics = Vec::new();
    let mut in_recipes = false;
    let mut current: Option<serde_json::Map<String, Value>> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some(prev) = current.take() {
                if prev.contains_key("id") && prev.contains_key("name") && prev.contains_key("create") {
                    recipes.push(Value::Object(prev));
                }
            }
            in_recipes = trimmed.starts_with("environmentRecipes:");
            continue;
        }
        if !in_recipes {
            continue;
        }
        if let Some(after_dash) = trimmed.strip_prefix('-') {
            if let Some(prev) = current.take() {
                if prev.contains_key("id") && prev.contains_key("name") && prev.contains_key("create") {
                    recipes.push(Value::Object(prev));
                }
            }
            let mut map = serde_json::Map::new();
            if let Some((k, v)) = after_dash.trim().split_once(':') {
                map.insert(
                    k.trim().to_string(),
                    Value::String(v.trim().trim_matches('"').trim_matches('\'').to_string()),
                );
            }
            current = Some(map);
        } else if let Some((k, v)) = trimmed.split_once(':') {
            if let Some(ref mut map) = current {
                map.insert(
                    k.trim().to_string(),
                    Value::String(v.trim().trim_matches('"').trim_matches('\'').to_string()),
                );
            }
        }
    }
    if let Some(prev) = current.take() {
        if prev.contains_key("id") && prev.contains_key("name") && prev.contains_key("create") {
            recipes.push(Value::Object(prev));
        }
    }
    (recipes, diagnostics)
}

fn ephemeral_vm_list_recipes(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let repo_id = params
        .as_ref()
        .and_then(|p| p.get("repoId"))
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let repo_path = repos
        .into_iter()
        .find(|r| r.get("id").and_then(Value::as_str) == Some(repo_id))
        .and_then(|r| r.get("path").and_then(Value::as_str).map(str::to_string));
    let Some(path) = repo_path else {
        return Ok(json!({
            "status": "error",
            "repoPath": Value::Null,
            "recipes": [],
            "diagnostics": [],
            "message": "Repository not found",
        }));
    };
    let (recipes, diagnostics) = read_recipes_for_repo_path(&path);
    Ok(json!({
        "status": "ok",
        "repoPath": path,
        "recipes": recipes,
        "diagnostics": diagnostics,
    }))
}

fn ephemeral_vm_list_recipe_catalog(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let mut entries = Vec::new();
    for repo in repos {
        let Some(repo_id) = repo.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(repo_path) = repo.get("path").and_then(Value::as_str) else {
            continue;
        };
        let repo_name = repo
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(repo_id);
        let (recipes, diagnostics) = read_recipes_for_repo_path(repo_path);
        if !recipes.is_empty() || !diagnostics.is_empty() {
            entries.push(json!({
                "repoId": repo_id,
                "repoName": repo_name,
                "repoPath": repo_path,
                "recipes": recipes,
                "diagnostics": diagnostics,
            }));
        }
    }
    Ok(Value::Array(entries))
}

fn ephemeral_vm_list_credential_env_names(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let names = filter_credential_env_names(std::env::vars().map(|(k, _)| k));
    Ok(json!(names))
}

fn ephemeral_vm_doctor(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": true, "checks": [] }))
}

fn ephemeral_vm_provision(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let provision_id = params
        .as_ref()
        .and_then(|p| p.get("provisionId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(pid) = provision_id {
        if let Ok(mut map) = provision_tokens().lock() {
            map.insert(pid, Arc::new(AtomicBool::new(false)));
        }
    }
    Ok(json!({
        "ok": false,
        "stderr": "",
        "stdout": "",
        "error": "Remote VM provisioning requires configuring an active environment host or SSH runner.",
        "errorCode": "runtimeUnavailable",
    }))
}

fn ephemeral_vm_cancel_provision(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let pid = params
        .as_ref()
        .and_then(|p| p.get("provisionId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let cancelled = if let Ok(mut map) = provision_tokens().lock() {
        if let Some(flag) = map.remove(pid) {
            flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    } else {
        false
    };
    Ok(json!({ "cancelled": cancelled }))
}

fn ephemeral_vm_list_runtimes(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(load_runtimes(ctx.app)?))
}

fn update_runtime_row(
    ctx: &Ctx<'_>,
    runtime_id: &str,
    mutate: impl FnOnce(&mut Value),
) -> Result<Value, String> {
    let mut rows = load_runtimes(ctx.app)?;
    let idx = rows
        .iter()
        .position(|r| r.get("id").and_then(Value::as_str) == Some(runtime_id))
        .ok_or_else(|| format!("VM runtime '{runtime_id}' not found"))?;
    mutate(&mut rows[idx]);
    rows[idx]["updatedAt"] = json!(catalog::now_ms());
    let updated = rows[idx].clone();
    save_runtimes(ctx.app, ctx, rows)?;
    Ok(updated)
}

fn ephemeral_vm_attach_workspace(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("ephemeralVm.attachWorkspace requires args")?;
    let runtime_id = args
        .get("runtimeId")
        .and_then(Value::as_str)
        .ok_or("runtimeId is required")?;
    let workspace_id = args
        .get("workspaceId")
        .and_then(Value::as_str)
        .ok_or("workspaceId is required")?
        .to_string();
    update_runtime_row(ctx, runtime_id, |row| {
        row["workspaceId"] = Value::String(workspace_id);
    })
}

fn ephemeral_vm_resume_workspace(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let workspace_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "ok": false,
        "workspaceId": workspace_id,
        "error": "No running VM attached to workspace",
    }))
}

fn ephemeral_vm_suspend_workspace(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let workspace_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "ok": false,
        "workspaceId": workspace_id,
        "error": "No running VM attached to workspace",
    }))
}

fn ephemeral_vm_cleanup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let runtime_id = params
        .as_ref()
        .and_then(|p| p.get("runtimeId"))
        .and_then(Value::as_str)
        .ok_or("runtimeId is required")?;
    update_runtime_row(ctx, runtime_id, |row| {
        row["status"] = json!("cleaned");
        row["cleanupStatus"] = json!("succeeded");
    })
}

fn ephemeral_vm_stop_cleanup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let runtime_id = params
        .as_ref()
        .and_then(|p| p.get("runtimeId"))
        .and_then(Value::as_str)
        .ok_or("runtimeId is required")?;
    update_runtime_row(ctx, runtime_id, |row| {
        row["cleanupStatus"] = json!("failed");
    })
}

fn ephemeral_vm_forget_runtime(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let runtime_id = params
        .as_ref()
        .and_then(|p| p.get("runtimeId"))
        .and_then(Value::as_str)
        .ok_or("runtimeId is required")?;
    let mut rows = load_runtimes(ctx.app)?;
    let before = rows.len();
    rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(runtime_id));
    if rows.len() < before {
        save_runtimes(ctx.app, ctx, rows)?;
    }
    Ok(Value::Null)
}

fn ephemeral_vm_get_cleanup_command(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let runtime_id = params
        .as_ref()
        .and_then(|p| p.get("runtimeId"))
        .and_then(Value::as_str)
        .ok_or("runtimeId is required")?;
    let rows = load_runtimes(ctx.app)?;
    let found = rows
        .into_iter()
        .find(|r| r.get("id").and_then(Value::as_str) == Some(runtime_id));
    let Some(row) = found else {
        return Ok(json!({
            "runtimeId": runtime_id,
            "command": Value::Null,
            "payloadJson": "{}",
            "cleanupDisabled": false,
            "message": "Runtime record not found",
        }));
    };
    let destroy_cmd = row
        .get("recipe")
        .and_then(|r| r.get("destroy"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let disabled = row
        .get("cleanupDisabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(json!({
        "runtimeId": runtime_id,
        "command": destroy_cmd,
        "payloadJson": serde_json::to_string(&row).unwrap_or_else(|_| "{}".to_string()),
        "cleanupDisabled": disabled,
    }))
}

fn ephemeral_vm_publish_pending_checkouts(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let list = params
        .as_ref()
        .and_then(|p| p.get("checkouts").and_then(Value::as_array).or_else(|| p.as_array()))
        .cloned()
        .unwrap_or_default();
    if let Ok(mut guard) = pending_checkouts().lock() {
        *guard = list.clone();
    }
    let _ = ctx
        .window
        .emit("host:ephemeralVm:pendingCheckoutsChanged", Value::Array(list));
    Ok(Value::Null)
}

fn ephemeral_vm_list_pending_checkouts(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let list = pending_checkouts()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    Ok(Value::Array(list))
}

pub const ROUTES: Routes = &[
    ("ephemeralVm.listRecipes", ephemeral_vm_list_recipes),
    (
        "ephemeralVm.listRecipeCatalog",
        ephemeral_vm_list_recipe_catalog,
    ),
    (
        "ephemeralVm.listCredentialEnvNames",
        ephemeral_vm_list_credential_env_names,
    ),
    ("ephemeralVm.doctor", ephemeral_vm_doctor),
    ("ephemeralVm.provision", ephemeral_vm_provision),
    ("ephemeralVm.cancelProvision", ephemeral_vm_cancel_provision),
    ("ephemeralVm.listRuntimes", ephemeral_vm_list_runtimes),
    ("ephemeralVm.attachWorkspace", ephemeral_vm_attach_workspace),
    ("ephemeralVm.resumeWorkspace", ephemeral_vm_resume_workspace),
    (
        "ephemeralVm.suspendWorkspace",
        ephemeral_vm_suspend_workspace,
    ),
    ("ephemeralVm.cleanup", ephemeral_vm_cleanup),
    ("ephemeralVm.stopCleanup", ephemeral_vm_stop_cleanup),
    ("ephemeralVm.forgetRuntime", ephemeral_vm_forget_runtime),
    (
        "ephemeralVm.getCleanupCommand",
        ephemeral_vm_get_cleanup_command,
    ),
    (
        "ephemeralVm.publishPendingCheckouts",
        ephemeral_vm_publish_pending_checkouts,
    ),
    (
        "ephemeralVm.listPendingCheckouts",
        ephemeral_vm_list_pending_checkouts,
    ),
];

#[cfg(test)]
mod tests {
    use super::filter_credential_env_names;

    #[test]
    fn exposes_only_credential_variable_names_never_non_secrets_or_values() {
        let filtered = filter_credential_env_names([
            "PATH".into(),
            "HOME".into(),
            "OPENAI_API_KEY".into(),
            "GITHUB_TOKEN".into(),
            "AWS_SECRET_ACCESS_KEY".into(),
        ]);
        assert_eq!(
            filtered,
            vec!["AWS_SECRET_ACCESS_KEY", "GITHUB_TOKEN", "OPENAI_API_KEY"]
        );
    }
}
