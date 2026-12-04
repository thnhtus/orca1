use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_shell, storage};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const CLOUD_CONSOLE_ORIGIN: &str = "https://login.onorca.dev";

fn sign_in_progress_state() -> &'static Mutex<Option<Value>> {
    static STATE: OnceLock<Mutex<Option<Value>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

fn is_safe_profile_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric())
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn profile_dir_for_id(app: &tauri::AppHandle, profile_id: &str) -> Result<PathBuf, String> {
    if !is_safe_profile_id(profile_id) {
        return Err("invalid_orca_profile_id".to_string());
    }
    let active_dir = storage::profile_storage_dir(app)?;
    let profiles_root = active_dir
        .parent()
        .ok_or_else(|| "could not resolve profiles root directory".to_string())?;
    Ok(profiles_root.join(profile_id))
}

fn read_repos_from_profile_db(db_path: &Path) -> Result<Vec<Value>, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| format!("open {}: {e}", db_path.display()))?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(5_000));
    let mut stmt = match conn.prepare("SELECT payload FROM profile_state_documents WHERE domain = 'repos'") {
        Ok(s) => s,
        Err(_) => return Ok(Vec::new()),
    };
    let payload: String = match stmt.query_row([], |row| row.get(0)) {
        Ok(p) => p,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(Vec::new()),
        Err(e) => return Err(format!("query repos in {}: {e}", db_path.display())),
    };
    match serde_json::from_str::<Value>(&payload) {
        Ok(Value::Array(items)) => Ok(items),
        _ => Ok(Vec::new()),
    }
}

fn write_repos_to_profile_db(db_path: &Path, repos: &[Value]) -> Result<(), String> {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create profile directory {}: {e}", parent.display()))?;
    }
    let conn = Connection::open(db_path).map_err(|e| format!("open {}: {e}", db_path.display()))?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(5_000));
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS profile_state_documents (
            domain TEXT PRIMARY KEY,
            payload TEXT NOT NULL,
            revision INTEGER NOT NULL DEFAULT 0,
            updated_at INTEGER NOT NULL DEFAULT 0
        );",
    )
    .map_err(|e| format!("ensure profile_state_documents {}: {e}", db_path.display()))?;
    let payload = serde_json::to_string(repos)
        .map_err(|e| format!("serialize transferred repos: {e}"))?;
    let now = storage::now_millis() as i64;
    conn.execute(
        "INSERT INTO profile_state_documents (domain, payload, revision, updated_at)
         VALUES ('repos', ?1, 1, ?2)
         ON CONFLICT(domain) DO UPDATE SET
           payload = excluded.payload,
           revision = profile_state_documents.revision + 1,
           updated_at = excluded.updated_at",
        rusqlite::params![payload, now],
    )
    .map_err(|e| format!("write repos in {}: {e}", db_path.display()))?;
    Ok(())
}

fn profiles_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_orca_profiles(ctx.app)
}

fn profiles_auth_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_orca_profile_auth_status(ctx.app)
}

fn profiles_create_local(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let name = params
        .as_ref()
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str);
    storage::create_local_orca_profile(ctx.app, name)
}

fn profiles_create_cloud_linked(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let auth = storage::read_orca_profile_auth_status(ctx.app)?;
    Ok(json!({
        "status": "unconfigured",
        "auth": auth,
    }))
}

fn profiles_switch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|value| value.get("profileId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "orcaProfiles.switchProfile requires profileId".to_string())?;
    let outcome = storage::switch_active_orca_profile(ctx.app, profile_id)?;
    if outcome.get("status").and_then(Value::as_str) == Some("relaunching") {
        let app = ctx.app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            app.restart();
        });
    }
    Ok(outcome)
}

fn profiles_transfer_project(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("orcaProfiles.transferProject requires args")?;
    let source_profile_id = args
        .get("sourceProfileId")
        .and_then(Value::as_str)
        .ok_or("sourceProfileId is required")?;
    let target_profile_id = args
        .get("targetProfileId")
        .and_then(Value::as_str)
        .ok_or("targetProfileId is required")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("copy");
    if mode != "move" && mode != "copy" {
        return Err(format!("Unsupported transfer mode: {mode}"));
    }

    let source_dir = profile_dir_for_id(ctx.app, source_profile_id)?;
    let target_dir = profile_dir_for_id(ctx.app, target_profile_id)?;
    let source_db = source_dir.join("profile-state.db");
    let target_db = target_dir.join("profile-state.db");

    let mut source_repos = read_repos_from_profile_db(&source_db)?;
    let source_idx = source_repos
        .iter()
        .position(|r| r.get("id").and_then(Value::as_str) == Some(repo_id))
        .ok_or_else(|| format!("Repository '{repo_id}' not found in profile '{source_profile_id}'"))?;
    let source_repo = source_repos[source_idx].clone();
    let source_path = source_repo
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    let mut target_repos = read_repos_from_profile_db(&target_db)?;
    if let Some(dup) = target_repos.iter().find(|r| {
        r.get("path")
            .and_then(Value::as_str)
            .map(|p| p.trim().eq_ignore_ascii_case(&source_path))
            .unwrap_or(false)
    }) {
        let dup_id = dup
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Ok(json!({
            "status": "duplicate-target",
            "sourceProfileId": source_profile_id,
            "targetProfileId": target_profile_id,
            "sourceRepoId": repo_id,
            "duplicateRepoId": dup_id,
        }));
    }

    let target_repo_id = catalog::random_id()?;
    let mut copied = source_repo;
    if let Some(obj) = copied.as_object_mut() {
        obj.insert("id".to_string(), Value::String(target_repo_id.clone()));
        obj.remove("projectGroupId");
        obj.remove("projectGroupOrder");
    }
    target_repos.push(copied);
    write_repos_to_profile_db(&target_db, &target_repos)?;

    if mode == "move" && source_profile_id != target_profile_id {
        source_repos.remove(source_idx);
        write_repos_to_profile_db(&source_db, &source_repos)?;
    }

    let _ = ctx.window.emit("host:repos:changed", ());
    Ok(json!({
        "status": "transferred",
        "mode": mode,
        "sourceProfileId": source_profile_id,
        "targetProfileId": target_profile_id,
        "sourceRepoId": repo_id,
        "targetRepoId": target_repo_id,
        "targetProjectId": Value::Null,
        "willRelaunch": false,
    }))
}

fn profiles_find_project_profiles(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "invalid_orca_profile_project_path".to_string())?;
    let path = params
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalid_orca_profile_project_path".to_string())?;
    let connection_id = params.get("connectionId").and_then(Value::as_str);
    let execution_host_id = params.get("executionHostId").and_then(Value::as_str);
    let exclude_profile_id = params.get("excludeProfileId").and_then(Value::as_str);
    storage::find_orca_profile_projects_by_path(
        ctx.app,
        path,
        connection_id,
        execution_host_id,
        exclude_profile_id,
    )
}

fn profiles_connect_current(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let auth = storage::read_orca_profile_auth_status(ctx.app)?;
    Ok(json!({ "status": "unconfigured", "auth": auth }))
}

fn profiles_sign_in_progress(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let val = sign_in_progress_state()
        .lock()
        .map(|g| g.clone())
        .unwrap_or(None);
    Ok(val.unwrap_or(Value::Null))
}

fn profiles_cancel_sign_in(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut guard) = sign_in_progress_state().lock() {
        *guard = None;
    }
    let _ = ctx
        .window
        .emit("host:orcaProfiles:signInProgressChanged", Value::Null);
    Ok(Value::Null)
}

fn profiles_refresh_auth(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let auth = storage::read_orca_profile_auth_status(ctx.app)?;
    let status = match auth.get("state").and_then(Value::as_str) {
        Some("local") => "local",
        Some("reconnect-required") => "reconnect-required",
        _ => "unconfigured",
    };
    Ok(json!({ "status": status, "auth": auth }))
}

fn profiles_sign_out_current(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let list = storage::read_orca_profiles(ctx.app)?;
    let auth = storage::read_orca_profile_auth_status(ctx.app)?;
    let _ = ctx
        .window
        .emit("host:orcaProfiles:authStatusChanged", ());
    Ok(json!({
        "status": "signed-out",
        "auth": auth,
        "activeProfileId": list["activeProfileId"],
        "profiles": list["profiles"],
    }))
}

fn profiles_select_org(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let auth = storage::read_orca_profile_auth_status(ctx.app)?;
    Ok(json!({ "status": "unconfigured", "auth": auth }))
}

fn profiles_org_members_list(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "unconfigured" }))
}

fn profiles_org_member_mutation(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "unconfigured" }))
}

fn profiles_open_cloud_console(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let path = params
        .as_ref()
        .and_then(|p| p.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("/");
    let clean_path = if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    };
    let url = format!("{CLOUD_CONSOLE_ORIGIN}{clean_path}");
    os_shell::open_external_url(&url)?;
    Ok(json!({ "status": "opened", "url": url }))
}

pub const ROUTES: Routes = &[
    ("orcaProfiles.list", profiles_list),
    ("orcaProfiles.authStatus", profiles_auth_status),
    ("orcaProfiles.createLocal", profiles_create_local),
    ("orcaProfiles.createCloudLinked", profiles_create_cloud_linked),
    ("orcaProfiles.switchProfile", profiles_switch),
    ("orcaProfiles.transferProject", profiles_transfer_project),
    (
        "orcaProfiles.findProjectProfiles",
        profiles_find_project_profiles,
    ),
    ("orcaProfiles.connectCurrent", profiles_connect_current),
    ("orcaProfiles.signInProgress", profiles_sign_in_progress),
    ("orcaProfiles.cancelSignIn", profiles_cancel_sign_in),
    ("orcaProfiles.refreshAuth", profiles_refresh_auth),
    ("orcaProfiles.signOutCurrent", profiles_sign_out_current),
    ("orcaProfiles.selectOrg", profiles_select_org),
    ("orcaProfiles.orgMembersList", profiles_org_members_list),
    ("orcaProfiles.orgMemberInvite", profiles_org_member_mutation),
    ("orcaProfiles.orgInviteRevoke", profiles_org_member_mutation),
    (
        "orcaProfiles.orgMemberChangeRole",
        profiles_org_member_mutation,
    ),
    ("orcaProfiles.orgMemberRemove", profiles_org_member_mutation),
    ("orcaProfiles.openCloudConsole", profiles_open_cloud_console),
];

#[cfg(test)]
mod tests {
    use super::is_safe_profile_id;

    #[test]
    fn rejects_traversal_profile_ids() {
        assert!(is_safe_profile_id("local-default"));
        assert!(is_safe_profile_id("profile_1"));
        assert!(!is_safe_profile_id("../escape"));
        assert!(!is_safe_profile_id("-leading-dash"));
        assert!(!is_safe_profile_id(""));
    }
}
