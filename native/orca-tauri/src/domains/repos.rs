use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_dialogs, storage};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Emitter;

fn active_clone_child() -> &'static Mutex<Option<Arc<Mutex<Child>>>> {
    static CLONE_CHILD: OnceLock<Mutex<Option<Arc<Mutex<Child>>>>> = OnceLock::new();
    CLONE_CHILD.get_or_init(|| Mutex::new(None))
}

fn emit_repos_changed(ctx: &Ctx<'_>) {
    let _ = ctx.window.emit("host:repos:changed", ());
}

/// Mirrors `withoutWslMovedRepos`: local rows moved to a WSL host are hidden from `repos.list`.
fn is_visible_repo(repo: &Value) -> bool {
    repo.get("wslMovedTo")
        .map(Value::is_null)
        .unwrap_or(true)
}

fn wsl_moved_distro(row: &Value) -> Option<String> {
    match row.get("wslMovedTo") {
        Some(Value::String(s)) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Some(Value::Object(map)) => map
            .get("distro")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    }
}

fn repos_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(Value::Array(repos)) = storage::read_optional_profile_state_domain(ctx.app, "repos")?
    else {
        return Ok(Value::Array(Vec::new()));
    };
    let visible: Vec<Value> = repos.into_iter().filter(is_visible_repo).collect();
    Ok(Value::Array(visible))
}

fn repos_list_wsl_moved(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let folders = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let mut moved = Vec::new();
    for repo in repos {
        if catalog::repo_execution_host_id(&repo) != catalog::LOCAL_EXECUTION_HOST_ID {
            continue;
        }
        if let Some(distro) = wsl_moved_distro(&repo) {
            moved.push(json!({
                "kind": "repo",
                "id": repo.get("id").cloned().unwrap_or(Value::Null),
                "displayName": repo.get("displayName").cloned().unwrap_or(Value::Null),
                "path": repo.get("path").cloned().unwrap_or(Value::Null),
                "distro": distro,
            }));
        }
    }
    for folder in folders {
        if catalog::repo_execution_host_id(&folder) != catalog::LOCAL_EXECUTION_HOST_ID {
            continue;
        }
        if let Some(distro) = wsl_moved_distro(&folder) {
            moved.push(json!({
                "kind": "folder",
                "id": folder.get("id").cloned().unwrap_or(Value::Null),
                "displayName": folder.get("name").cloned().unwrap_or(Value::Null),
                "path": folder.get("folderPath").cloned().unwrap_or(Value::Null),
                "distro": distro,
            }));
        }
    }
    Ok(Value::Array(moved))
}

fn repos_list_host_catalog_snapshots(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    match storage::read_optional_profile_state_domain(ctx.app, "hostRepoCatalogSnapshots")? {
        Some(Value::Object(map)) => Ok(Value::Object(map)),
        _ => Ok(json!({})),
    }
}

fn repos_is_git_available(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match Command::new("git").arg("--version").output() {
        Ok(output) => Ok(Value::Bool(output.status.success())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Value::Bool(false)),
        Err(error) => Err(format!("probe git availability: {error}")),
    }
}

fn normalize_path_key(raw: &str) -> String {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn resolve_default_create_project_parent(settings: &Value, home: &Path) -> String {
    let configured = settings
        .get("hostSettingOverrides")
        .and_then(|o| o.get("local"))
        .and_then(|l| l.get("defaultWorktreeLocation"))
        .and_then(Value::as_str)
        .or_else(|| settings.get("workspaceDir").and_then(Value::as_str))
        .map(str::trim)
        .unwrap_or("");

    let default_workspaces = home.join("orca").join("workspaces");
    let is_untouched_default =
        normalize_path_key(configured) == normalize_path_key(&default_workspaces.to_string_lossy());

    if !configured.is_empty() && Path::new(configured).is_absolute() && !is_untouched_default {
        return configured.to_string();
    }
    home.join("orca")
        .join("projects")
        .to_string_lossy()
        .into_owned()
}

fn repos_get_default_create_project_parent(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let settings =
        storage::read_optional_profile_state_domain(ctx.app, "settings")?.unwrap_or_else(|| json!({}));
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    Ok(Value::String(resolve_default_create_project_parent(
        &settings, &home,
    )))
}

pub fn reorder_repos_by_ids(repos: Vec<Value>, ordered_ids: &[String]) -> Option<Vec<Value>> {
    if repos.len() != ordered_ids.len() {
        return None;
    }
    let mut seen = HashSet::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if !seen.insert(id.as_str()) {
            return None;
        }
    }
    let mut by_id: HashMap<String, Value> = HashMap::with_capacity(repos.len());
    for repo in repos {
        let id = repo.get("id").and_then(Value::as_str)?.to_string();
        if by_id.insert(id, repo).is_some() {
            return None;
        }
    }
    let mut reordered = Vec::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        let repo = by_id.remove(id.as_str())?;
        reordered.push(repo);
    }
    Some(reordered)
}

pub fn reorder_repos_for_host_ids(
    repos: Vec<Value>,
    host_id: &str,
    ordered_ids: &[String],
) -> Option<Vec<Value>> {
    let matching_indices: Vec<usize> = repos
        .iter()
        .enumerate()
        .filter(|(_, r)| catalog::repo_execution_host_id(r) == host_id)
        .map(|(i, _)| i)
        .collect();
    if matching_indices.len() != ordered_ids.len() {
        return None;
    }
    let mut seen = HashSet::with_capacity(ordered_ids.len());
    for id in ordered_ids {
        if !seen.insert(id.as_str()) {
            return None;
        }
    }
    let mut slots: Vec<Option<Value>> = repos.into_iter().map(Some).collect();
    let mut matching_by_id: HashMap<String, Value> =
        HashMap::with_capacity(matching_indices.len());
    for &idx in &matching_indices {
        let repo = slots[idx].take()?;
        let id = repo.get("id").and_then(Value::as_str)?.to_string();
        if matching_by_id.insert(id, repo).is_some() {
            return None;
        }
    }
    for (slot_idx, id) in matching_indices.into_iter().zip(ordered_ids.iter()) {
        let repo = matching_by_id.remove(id.as_str())?;
        slots[slot_idx] = Some(repo);
    }
    Some(slots.into_iter().flatten().collect())
}

fn read_ordered_ids(params: &Option<Value>) -> Vec<String> {
    params
        .as_ref()
        .and_then(|v| v.get("orderedIds"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn repos_reorder(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ordered_ids = read_ordered_ids(&params);
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let Some(reordered) = reorder_repos_by_ids(repos, &ordered_ids) else {
        return Ok(json!({ "status": "rejected" }));
    };
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(reordered), None)?;
    emit_repos_changed(ctx);
    Ok(json!({ "status": "applied" }))
}

fn repos_reorder_for_host(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.reorderForHost")?;
    let host_id = catalog::trimmed_text(map, "hostId").unwrap_or_default();
    if !catalog::is_execution_host_id(&host_id) {
        return Ok(json!({ "status": "rejected" }));
    }
    let ordered_ids = read_ordered_ids(&params);
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let Some(reordered) = reorder_repos_for_host_ids(repos, &host_id, &ordered_ids) else {
        return Ok(json!({ "status": "rejected" }));
    };
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(reordered), None)?;
    emit_repos_changed(ctx);
    Ok(json!({ "status": "applied" }))
}

fn repos_remove_for_host(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.removeForHost")?;
    let repo_id = catalog::required_text(map, "repoId", "repos.removeForHost")?;
    let host_id = catalog::required_text(map, "hostId", "repos.removeForHost")?;
    if !catalog::is_execution_host_id(&host_id) {
        return Err(format!("Invalid host ID: {host_id}"));
    }
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let original_len = repos.len();
    let remaining: Vec<Value> = repos
        .into_iter()
        .filter(|repo| {
            !(repo.get("id").and_then(Value::as_str) == Some(repo_id.as_str())
                && catalog::repo_execution_host_id(repo) == host_id)
        })
        .collect();
    if remaining.len() != original_len {
        storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(remaining), None)?;
        emit_repos_changed(ctx);
    }
    Ok(Value::Null)
}

fn repos_pick_folder(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_directories("Choose repository folder", false, None)?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn repos_pick_folders(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_directories("Choose repository folders", true, None)?;
    Ok(Value::Array(picked.into_iter().map(Value::String).collect()))
}

fn repos_pick_directory(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_directories("Choose directory", false, None)?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn infer_repo_display_name(raw_path: &str, explicit: Option<String>) -> String {
    if let Some(name) = explicit {
        return name;
    }
    Path::new(raw_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| raw_path.to_string())
}

fn folder_name_from_git_url(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let last_segment = trimmed
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("repository")
        .trim_end_matches(".git")
        .trim();
    if last_segment.is_empty() {
        "repository".to_string()
    } else {
        last_segment.to_string()
    }
}

fn repos_add(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.add")?;
    let raw_path = catalog::required_text(map, "path", "repos.add")?;
    let canonical = fs::canonicalize(Path::new(&raw_path))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(raw_path);
    let path_obj = Path::new(&canonical);
    if !path_obj.is_dir() {
        return Ok(json!({ "error": format!("Directory does not exist: {canonical}") }));
    }

    let kind = map
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| *k == "git" || *k == "folder")
        .unwrap_or_else(|| {
            if path_obj.join(".git").exists() {
                "git"
            } else {
                "folder"
            }
        });
    if kind == "git" && !path_obj.join(".git").exists() {
        let is_inside = Command::new("git")
            .args(["-C", &canonical, "rev-parse", "--is-inside-work-tree"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !is_inside {
            return Ok(json!({ "error": format!("Not a git repository: {canonical}") }));
        }
    }

    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let norm = normalize_path_key(&canonical);
    if let Some(existing) = repos.iter().find(|r| {
        r.get("path")
            .and_then(Value::as_str)
            .map(normalize_path_key)
            .as_deref()
            == Some(norm.as_str())
    }) {
        return Ok(json!({ "repo": existing }));
    }

    let id = catalog::random_id()?;
    let now = catalog::now_ms();
    let display_name = infer_repo_display_name(&canonical, catalog::trimmed_text(map, "displayName"));
    let repo = json!({
        "id": id,
        "path": canonical,
        "displayName": display_name,
        "badgeColor": "#3b82f6",
        "addedAt": now,
        "kind": kind,
        "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
    });
    repos.push(repo.clone());
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(repos), None)?;
    emit_repos_changed(ctx);
    Ok(json!({ "repo": repo }))
}

const ALLOWED_REPO_UPDATE_FIELDS: &[&str] = &[
    "displayName",
    "badgeColor",
    "repoIcon",
    "upstream",
    "hookSettings",
    "editorFormatter",
    "worktreeBaseRef",
    "worktreeBasePath",
    "kind",
    "issueSourcePreference",
    "defaultJiraProject",
    "externalWorktreeVisibilityPromptDismissedAt",
    "externalWorktreeInboxBaselinePaths",
    "importedExternalWorktreePaths",
    "customWorktreeVisibilitySources",
    "worktreeVisibilitySourcePreferences",
    "projectGroupId",
    "forkSyncMode",
    "agentWorkspaceTrust",
    "projectGroupOrder",
    "externalWorktreeVisibility",
    "agentWorktreeVisibility",
    "sourceControlAi",
    "externalWorktreeDiscoverySuppressedAt",
    "hiddenAt",
    "ghAccount",
    "workspaceCleanupPolicy",
    "browserProfileId",
];

fn repos_update(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.update")?;
    let repo_id = catalog::required_text(map, "repoId", "repos.update")?;
    let host_id = catalog::trimmed_text(map, "hostId");
    let updates = map
        .get("updates")
        .and_then(Value::as_object)
        .ok_or_else(|| "repos.update requires updates object".to_string())?;

    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let idx = repos
        .iter()
        .position(|r| {
            r.get("id").and_then(Value::as_str) == Some(repo_id.as_str())
                && host_id
                    .as_deref()
                    .map(|h| catalog::repo_execution_host_id(r) == h)
                    .unwrap_or(true)
        })
        .ok_or_else(|| format!("Repository '{repo_id}' not found"))?;

    if let Some(obj) = repos[idx].as_object_mut() {
        for (k, v) in updates {
            if ALLOWED_REPO_UPDATE_FIELDS.contains(&k.as_str()) {
                obj.insert(k.clone(), v.clone());
            }
        }
    }
    let updated = repos[idx].clone();
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(repos), None)?;
    emit_repos_changed(ctx);
    Ok(updated)
}

fn suggest_free_folder_name(dest: &Path, base_name: &str) -> Option<String> {
    for suffix in 2..=50 {
        let candidate = format!("{base_name}-{suffix}");
        if !dest.join(&candidate).exists() {
            return Some(candidate);
        }
    }
    None
}

fn repos_check_clone_target(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.checkCloneTarget")?;
    let url = catalog::required_text(map, "url", "repos.checkCloneTarget")?;
    let destination = catalog::required_text(map, "destination", "repos.checkCloneTarget")?;
    let folder_name = catalog::trimmed_text(map, "folderName")
        .unwrap_or_else(|| folder_name_from_git_url(&url));

    let dest_root = Path::new(&destination);
    let target = dest_root.join(&folder_name);
    if !target.exists() {
        return Ok(json!({ "status": "free", "folderName": folder_name }));
    }
    let is_empty = fs::read_dir(&target)
        .map(|mut it| it.next().is_none())
        .unwrap_or(false);
    if is_empty {
        return Ok(json!({ "status": "free", "folderName": folder_name }));
    }

    let repos = catalog::read_rows(ctx.app, "repos").unwrap_or_default();
    let norm_target = normalize_path_key(&target.to_string_lossy());
    let is_known_other = repos.iter().any(|r| {
        r.get("path")
            .and_then(Value::as_str)
            .map(normalize_path_key)
            .as_deref()
            == Some(norm_target.as_str())
    });
    let reason = if is_known_other {
        "other-repository"
    } else {
        "not-empty"
    };
    let suggested = suggest_free_folder_name(dest_root, &folder_name);
    Ok(json!({
        "status": "taken",
        "folderName": folder_name,
        "reason": reason,
        "suggestedFolderName": suggested,
    }))
}

fn repos_clone(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.clone")?;
    let url = catalog::required_text(map, "url", "repos.clone")?;
    let destination = catalog::required_text(map, "destination", "repos.clone")?;
    let folder_name = catalog::trimmed_text(map, "folderName")
        .unwrap_or_else(|| folder_name_from_git_url(&url));

    let dest_root = PathBuf::from(&destination);
    fs::create_dir_all(&dest_root).map_err(|e| format!("create clone destination: {e}"))?;
    let target = dest_root.join(&folder_name);
    let target_str = target.to_string_lossy().to_string();

    let _ = ctx.window.emit(
        "host:repos:cloneProgress",
        json!({ "phase": "cloning", "percent": 10 }),
    );

    let child = Command::new("git")
        .args(["clone", "--progress", &url, &target_str])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn git clone: {e}"))?;

    let arc_child = Arc::new(Mutex::new(child));
    if let Ok(mut slot) = active_clone_child().lock() {
        *slot = Some(arc_child.clone());
    }

    let status = {
        let mut guard = arc_child.lock().map_err(|_| "clone process lock poisoned")?;
        guard.wait().map_err(|e| format!("wait git clone: {e}"))?
    };

    if let Ok(mut slot) = active_clone_child().lock() {
        *slot = None;
    }

    if !status.success() {
        return Err(format!("git clone exited with status {status}"));
    }

    let _ = ctx.window.emit(
        "host:repos:cloneProgress",
        json!({ "phase": "done", "percent": 100 }),
    );

    let canonical = fs::canonicalize(&target)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or(target_str);
    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let id = catalog::random_id()?;
    let now = catalog::now_ms();
    let repo = json!({
        "id": id,
        "path": canonical,
        "displayName": folder_name,
        "badgeColor": "#3b82f6",
        "addedAt": now,
        "kind": "git",
        "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
    });
    repos.push(repo.clone());
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(repos), None)?;
    emit_repos_changed(ctx);
    Ok(repo)
}

fn repos_clone_abort(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut slot) = active_clone_child().lock() {
        if let Some(child_arc) = slot.take() {
            if let Ok(mut child) = child_arc.lock() {
                let _ = child.kill();
            }
        }
    }
    Ok(Value::Null)
}

fn repos_create(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.create")?;
    let parent_path = catalog::trimmed_text(map, "parentPath").unwrap_or_default();
    let name = catalog::trimmed_text(map, "name").unwrap_or_default();
    let kind = catalog::trimmed_text(map, "kind").unwrap_or_else(|| "git".to_string());

    if name.is_empty() {
        return Ok(json!({ "error": "Name cannot be empty", "errorCode": "nameEmpty" }));
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Ok(json!({
            "error": "Name cannot contain slashes or be \".\" / \"..\"",
            "errorCode": "nameInvalid",
        }));
    }
    if parent_path.is_empty() {
        return Ok(json!({ "error": "Parent directory is required", "errorCode": "parentRequired" }));
    }
    let parent = Path::new(&parent_path);
    if !parent.is_absolute() {
        return Ok(json!({
            "error": "Parent directory must be an absolute path",
            "errorCode": "parentNotAbsolute",
        }));
    }
    if let Err(e) = fs::create_dir_all(parent) {
        return Ok(json!({
            "error": format!("Failed to prepare directory: {e}"),
            "errorCode": "prepareDirectoryFailed",
            "errorDetail": e.to_string(),
        }));
    }
    let target = parent.join(&name);
    if target.exists() {
        if !target.is_dir() {
            return Ok(json!({
                "error": format!("\"{name}\" already exists at this location and is not a folder."),
                "errorCode": "targetNotFolder",
                "errorParams": { "name": name },
            }));
        }
        let non_empty = fs::read_dir(&target)
            .map(|mut it| it.next().is_some())
            .unwrap_or(true);
        if non_empty {
            return Ok(json!({
                "error": format!("\"{name}\" already exists at this location and is not empty."),
                "errorCode": "targetNotEmpty",
                "errorParams": { "name": name },
            }));
        }
    } else if let Err(e) = fs::create_dir_all(&target) {
        return Ok(json!({
            "error": format!("Failed to create directory: {e}"),
            "errorCode": "createDirectoryFailed",
            "errorDetail": e.to_string(),
        }));
    }

    let target_str = fs::canonicalize(&target)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| target.to_string_lossy().to_string());

    if kind == "git" {
        let init_out = Command::new("git")
            .args(["-C", &target_str, "init"])
            .output()
            .map_err(|e| format!("git init: {e}"))?;
        if !init_out.status.success() {
            let detail = String::from_utf8_lossy(&init_out.stderr).trim().to_string();
            return Ok(json!({
                "error": format!("Failed to initialize git repository: {detail}"),
                "errorCode": "gitInitFailed",
                "errorDetail": detail,
            }));
        }
    }

    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let id = catalog::random_id()?;
    let now = catalog::now_ms();
    let repo = json!({
        "id": id,
        "path": target_str,
        "displayName": name,
        "badgeColor": "#3b82f6",
        "addedAt": now,
        "kind": if kind == "folder" { "folder" } else { "git" },
        "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
    });
    repos.push(repo.clone());
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(repos), None)?;
    emit_repos_changed(ctx);
    Ok(json!({ "repo": repo }))
}

fn resolve_repo_path_by_id(ctx: &Ctx<'_>, repo_id: &str, host_id: Option<&str>) -> Option<String> {
    let target_host = host_id.unwrap_or(catalog::LOCAL_EXECUTION_HOST_ID);
    catalog::read_rows(ctx.app, "repos")
        .ok()?
        .into_iter()
        .find(|r| {
            r.get("id").and_then(Value::as_str) == Some(repo_id)
                && catalog::repo_execution_host_id(r) == target_host
        })
        .and_then(|r| r.get("path").and_then(Value::as_str).map(str::to_string))
}

fn repos_get_base_ref_default(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.getBaseRefDefault")?;
    let repo_id = catalog::required_text(map, "repoId", "repos.getBaseRefDefault")?;
    let host_id = catalog::trimmed_text(map, "hostId");
    let Some(repo_path) = resolve_repo_path_by_id(ctx, &repo_id, host_id.as_deref()) else {
        return Ok(json!({ "defaultBaseRef": Value::Null, "remoteCount": 0 }));
    };

    let remotes_out = Command::new("git")
        .args(["-C", &repo_path, "remote"])
        .output();
    let remote_count = remotes_out
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        })
        .unwrap_or(0);

    let sym = Command::new("git")
        .args(["-C", &repo_path, "symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])
        .output();
    let origin_head = sym
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_start_matches("refs/remotes/")
                .to_string()
        })
        .filter(|s| !s.is_empty());

    let default_ref = origin_head.or_else(|| {
        Command::new("git")
            .args(["-C", &repo_path, "rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty() && s != "HEAD")
    });

    Ok(json!({
        "defaultBaseRef": default_ref,
        "remoteCount": remote_count,
    }))
}

fn list_repo_base_refs(repo_path: &str, query: &str, limit: usize) -> Vec<(String, String)> {
    let output = Command::new("git")
        .args([
            "-C",
            repo_path,
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes",
        ])
        .output();
    let Ok(out) = output else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let needle = query.trim().to_lowercase();
    let mut results = Vec::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let short = line.trim();
        if short.is_empty() || short.ends_with("/HEAD") {
            continue;
        }
        if !needle.is_empty() && !short.to_lowercase().contains(&needle) {
            continue;
        }
        let local_name = short
            .split_once('/')
            .map(|(_, rest)| rest)
            .unwrap_or(short)
            .to_string();
        results.push((short.to_string(), local_name));
        if results.len() >= limit {
            break;
        }
    }
    results
}

fn repos_search_base_refs(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.searchBaseRefs")?;
    let repo_id = catalog::required_text(map, "repoId", "repos.searchBaseRefs")?;
    let query = catalog::trimmed_text(map, "query").unwrap_or_default();
    let limit = map
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 100))
        .unwrap_or(20);
    let host_id = catalog::trimmed_text(map, "hostId");
    let Some(repo_path) = resolve_repo_path_by_id(ctx, &repo_id, host_id.as_deref()) else {
        return Ok(Value::Array(Vec::new()));
    };
    let refs: Vec<Value> = list_repo_base_refs(&repo_path, &query, limit)
        .into_iter()
        .map(|(ref_name, _)| Value::String(ref_name))
        .collect();
    Ok(Value::Array(refs))
}

fn repos_search_base_ref_details(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "repos.searchBaseRefDetails")?;
    let repo_id = catalog::required_text(map, "repoId", "repos.searchBaseRefDetails")?;
    let query = catalog::trimmed_text(map, "query").unwrap_or_default();
    let limit = map
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, 100))
        .unwrap_or(20);
    let host_id = catalog::trimmed_text(map, "hostId");
    let Some(repo_path) = resolve_repo_path_by_id(ctx, &repo_id, host_id.as_deref()) else {
        return Ok(Value::Array(Vec::new()));
    };
    let details: Vec<Value> = list_repo_base_refs(&repo_path, &query, limit)
        .into_iter()
        .map(|(ref_name, local_name)| {
            json!({
                "refName": ref_name,
                "localBranchName": local_name,
            })
        })
        .collect();
    Ok(Value::Array(details))
}

pub const ROUTES: Routes = &[
    ("repos.list", repos_list),
    ("repos.listWslMoved", repos_list_wsl_moved),
    (
        "repos.listHostCatalogSnapshots",
        repos_list_host_catalog_snapshots,
    ),
    ("repos.add", repos_add),
    ("repos.update", repos_update),
    ("repos.isGitAvailable", repos_is_git_available),
    (
        "repos.getDefaultCreateProjectParent",
        repos_get_default_create_project_parent,
    ),
    ("repos.reorder", repos_reorder),
    ("repos.reorderForHost", repos_reorder_for_host),
    ("repos.removeForHost", repos_remove_for_host),
    ("repos.pickFolder", repos_pick_folder),
    ("repos.pickFolders", repos_pick_folders),
    ("repos.pickDirectory", repos_pick_directory),
    ("repos.clone", repos_clone),
    ("repos.checkCloneTarget", repos_check_clone_target),
    ("repos.cloneAbort", repos_clone_abort),
    ("repos.create", repos_create),
    ("repos.getBaseRefDefault", repos_get_base_ref_default),
    ("repos.searchBaseRefs", repos_search_base_refs),
    ("repos.searchBaseRefDetails", repos_search_base_ref_details),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reorders_repos_by_ids_and_rejects_stale_or_duplicate_lists() {
        let repos = vec![json!({ "id": "a" }), json!({ "id": "b" })];
        let reordered =
            reorder_repos_by_ids(repos.clone(), &["b".into(), "a".into()]).unwrap();
        assert_eq!(reordered[0]["id"], "b");
        assert_eq!(reordered[1]["id"], "a");

        assert!(reorder_repos_by_ids(repos.clone(), &["a".into()]).is_none());
        assert!(reorder_repos_by_ids(repos.clone(), &["a".into(), "a".into()]).is_none());
        assert!(reorder_repos_by_ids(repos, &["a".into(), "missing".into()]).is_none());
    }

    #[test]
    fn reorders_only_matching_host_slots_preserving_other_hosts() {
        let repos = vec![
            json!({ "id": "l1", "executionHostId": "local" }),
            json!({ "id": "s1", "executionHostId": "ssh:prod" }),
            json!({ "id": "l2", "executionHostId": "local" }),
        ];
        let reordered =
            reorder_repos_for_host_ids(repos, "local", &["l2".into(), "l1".into()]).unwrap();
        assert_eq!(reordered[0]["id"], "l2");
        assert_eq!(reordered[1]["id"], "s1");
        assert_eq!(reordered[2]["id"], "l1");
    }

    #[test]
    fn resolves_default_create_project_parent() {
        let home = Path::new("/tmp/orca-home");
        let default_ws = home.join("orca").join("workspaces");
        let settings_default = json!({ "workspaceDir": default_ws.to_string_lossy() });
        assert_eq!(
            resolve_default_create_project_parent(&settings_default, home),
            "/tmp/orca-home/orca/projects"
        );

        let settings_custom = json!({
            "hostSettingOverrides": {
                "local": { "defaultWorktreeLocation": "/tmp/custom-worktrees" }
            }
        });
        assert_eq!(
            resolve_default_create_project_parent(&settings_custom, home),
            "/tmp/custom-worktrees"
        );
    }
}
