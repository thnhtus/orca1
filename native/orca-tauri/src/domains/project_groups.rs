use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use tauri::Emitter;

fn nested_scan_tokens() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

const DEFAULT_GROUP_NAME: &str = "Untitled group";

fn emit_repos_changed(ctx: &Ctx<'_>) {
    // Electron sends `repos:changed` with no payload; the renderer re-reads the catalog.
    let _ = ctx.window.emit("host:repos:changed", ());
}

fn project_groups_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(Value::Array(groups)) =
        storage::read_optional_profile_state_domain(ctx.app, "projectGroups")?
    else {
        return Ok(Value::Array(Vec::new()));
    };
    Ok(Value::Array(groups))
}

/// Mirrors `getProjectGroupSubtreeIds`: the root plus every descendant, cycle-safe.
fn subtree_ids(groups: &[Value], root_group_id: &str) -> Vec<String> {
    let mut collected: Vec<String> = Vec::new();
    let mut pending: Vec<String> = vec![root_group_id.to_string()];
    while let Some(group_id) = pending.pop() {
        if collected.contains(&group_id) {
            continue;
        }
        for group in groups {
            let parent = group.get("parentGroupId").and_then(Value::as_str);
            let id = group.get("id").and_then(Value::as_str);
            if parent == Some(group_id.as_str()) {
                if let Some(id) = id {
                    pending.push(id.to_string());
                }
            }
        }
        collected.push(group_id);
    }
    collected
}

/// Mirrors `getEffectiveProjectGroupManualRank` without the infinity fallback, which cannot be
/// persisted: an unordered repo ranks after every ordered one.
fn manual_rank(repo: &Value, repo_order: &[(String, f64)]) -> f64 {
    if let Some(order) = repo.get("projectGroupOrder").and_then(Value::as_f64) {
        return order;
    }
    let Some(id) = repo.get("id").and_then(Value::as_str) else {
        return f64::MAX;
    };
    repo_order
        .iter()
        .find(|(repo_id, _)| repo_id == id)
        .map(|(_, rank)| rank * 1000.0)
        .unwrap_or(f64::MAX)
}

/// Mirrors `getNextRootProjectOrder`: `None` until some group already carries a root order.
fn next_root_project_order(repos: &[Value], groups: &[Value]) -> Option<f64> {
    let has_root_order = groups.iter().any(|group| {
        group
            .get("rootProjectOrder")
            .and_then(Value::as_f64)
            .is_some()
    });
    if !has_root_order {
        return None;
    }
    let group_ids: Vec<&str> = groups
        .iter()
        .filter_map(|group| group.get("id").and_then(Value::as_str))
        .collect();
    let mut repo_order: Vec<(String, f64)> = Vec::new();
    for (index, repo) in repos.iter().enumerate() {
        let Some(id) = repo.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !repo_order.iter().any(|(seen, _)| seen == id) {
            repo_order.push((id.to_string(), index as f64));
        }
    }
    let mut maximum = -1000.0_f64;
    for group in groups {
        let parent = group.get("parentGroupId").and_then(Value::as_str);
        let is_root = match parent {
            None => true,
            Some(parent) => !group_ids.contains(&parent),
        };
        if is_root {
            maximum = maximum.max(
                group
                    .get("rootProjectOrder")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1000.0),
            );
        }
    }
    for repo in repos {
        let group_id = repo.get("projectGroupId").and_then(Value::as_str);
        let grouped = matches!(group_id, Some(id) if group_ids.contains(&id));
        if !grouped {
            maximum = maximum.max(manual_rank(repo, &repo_order));
        }
    }
    Some(maximum + 1000.0)
}

fn project_groups_create(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "projectGroups.create")?;
    let mut groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let max_order = groups
        .iter()
        .filter_map(|group| group.get("tabOrder").and_then(Value::as_f64))
        .fold(-1.0_f64, f64::max);
    let now = catalog::now_ms();
    let created_from = match params_map.get("createdFrom").and_then(Value::as_str) {
        Some("folder-scan") => "folder-scan",
        Some("migration") => "migration",
        _ => "manual",
    };
    let mut group = json!({
        "id": catalog::random_id()?,
        "name": catalog::normalize_name(
            params_map.get("name").and_then(Value::as_str),
            DEFAULT_GROUP_NAME,
        ),
        "parentPath": catalog::nullable_text(params_map, "parentPath"),
        "connectionId": catalog::nullable_text(params_map, "connectionId"),
        "parentGroupId": catalog::nullable_text(params_map, "parentGroupId"),
        "createdFrom": created_from,
        "tabOrder": max_order + 1.0,
        "isCollapsed": false,
        "color": Value::Null,
        "createdAt": now,
        "updatedAt": now,
    });
    let is_root = group
        .get("parentGroupId")
        .map(Value::is_null)
        .unwrap_or(true);
    if is_root {
        let repos = catalog::read_rows(ctx.app, "repos")?;
        if let Some(root_order) = next_root_project_order(&repos, &groups) {
            group["rootProjectOrder"] = Value::from(root_order);
        }
    }
    groups.push(group.clone());
    storage::write_profile_state_domain(ctx.app, "projectGroups", &Value::Array(groups), None)?;
    emit_repos_changed(ctx);
    Ok(group)
}

fn apply_group_update(group: &mut Value, updates: &Map<String, Value>) {
    if let Some(name) = updates.get("name").and_then(Value::as_str) {
        let current = group
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_GROUP_NAME);
        group["name"] = Value::from(catalog::normalize_name(Some(name), current));
    }
    if let Some(is_collapsed) = updates.get("isCollapsed") {
        group["isCollapsed"] = is_collapsed.clone();
    }
    if let Some(tab_order) = updates.get("tabOrder").and_then(Value::as_f64) {
        group["tabOrder"] = Value::from(tab_order);
    }
    match updates.get("rootProjectOrder") {
        Some(Value::Null) => {
            if let Some(group) = group.as_object_mut() {
                group.remove("rootProjectOrder");
            }
        }
        Some(order) if order.as_f64().is_some() => group["rootProjectOrder"] = order.clone(),
        _ => {}
    }
    if updates.contains_key("color") {
        group["color"] = match updates.get("color").and_then(Value::as_str) {
            Some(color) => Value::from(color),
            None => Value::Null,
        };
    }
    if let Some(hook_settings) = updates.get("hookSettings") {
        group["hookSettings"] = hook_settings.clone();
    }
    group["updatedAt"] = Value::from(catalog::now_ms());
}

fn find_group_index(groups: &[Value], group_id: &str) -> Option<usize> {
    groups
        .iter()
        .position(|group| group.get("id").and_then(Value::as_str) == Some(group_id))
}

fn project_groups_update(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "projectGroups.update")?;
    let group_id = catalog::required_text(params_map, "groupId", "projectGroups.update")?;
    let updates = params_map
        .get("updates")
        .and_then(Value::as_object)
        .ok_or_else(|| "projectGroups.update requires an 'updates' object".to_string())?;
    let mut groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let Some(index) = find_group_index(&groups, &group_id) else {
        return Ok(Value::Null);
    };
    apply_group_update(&mut groups[index], updates);
    let updated = groups[index].clone();
    storage::write_profile_state_domain(ctx.app, "projectGroups", &Value::Array(groups), None)?;
    emit_repos_changed(ctx);
    Ok(updated)
}

fn project_groups_update_many(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "projectGroups.updateMany")?;
    let mutations = params_map
        .get("mutations")
        .and_then(Value::as_array)
        .ok_or_else(|| "projectGroups.updateMany requires a 'mutations' array".to_string())?;
    let mut groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let mut targets: Vec<(usize, &Map<String, Value>)> = Vec::with_capacity(mutations.len());
    for mutation in mutations {
        let Some(mutation) = mutation.as_object() else {
            return Err("projectGroups.updateMany requires mutation objects".to_string());
        };
        let group_id = catalog::required_text(mutation, "groupId", "projectGroups.updateMany")?;
        let Some(index) = find_group_index(&groups, &group_id) else {
            // Electron rejects the whole batch instead of writing a partial update.
            return Ok(Value::Null);
        };
        let Some(updates) = mutation.get("updates").and_then(Value::as_object) else {
            return Err("projectGroups.updateMany requires an 'updates' object".to_string());
        };
        targets.push((index, updates));
    }
    let mut updated = Vec::with_capacity(targets.len());
    for (index, updates) in targets {
        apply_group_update(&mut groups[index], updates);
        updated.push(groups[index].clone());
    }
    if !updated.is_empty() {
        storage::write_profile_state_domain(ctx.app, "projectGroups", &Value::Array(groups), None)?;
        emit_repos_changed(ctx);
    }
    Ok(Value::Array(updated))
}

/// Ungroups the subtree's repos and drops its folder workspaces in one transaction.
/// Known gap: workspace-session partitions and mobile tab selections are not pruned here yet.
fn project_groups_delete(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "projectGroups.delete")?;
    let group_id = catalog::required_text(params_map, "groupId", "projectGroups.delete")?;
    let groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let deleted_ids = subtree_ids(&groups, &group_id);
    let remaining: Vec<Value> = groups
        .iter()
        .filter(|group| {
            group
                .get("id")
                .and_then(Value::as_str)
                .map(|id| !deleted_ids.iter().any(|deleted| deleted == id))
                .unwrap_or(true)
        })
        .cloned()
        .collect();
    if remaining.len() == groups.len() {
        return Ok(Value::Bool(false));
    }
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let mut ungrouped = Vec::with_capacity(repos.len());
    let mut repos_changed = false;
    for mut repo in repos {
        let grouped_in_subtree = repo
            .get("projectGroupId")
            .and_then(Value::as_str)
            .map(|id| deleted_ids.iter().any(|deleted| deleted == id))
            .unwrap_or(false);
        if grouped_in_subtree {
            repo["projectGroupId"] = Value::Null;
            repos_changed = true;
        }
        ungrouped.push(repo);
    }
    let workspaces = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let kept_workspaces: Vec<Value> = workspaces
        .iter()
        .filter(|workspace| {
            !workspace
                .get("projectGroupId")
                .and_then(Value::as_str)
                .map(|id| deleted_ids.iter().any(|deleted| deleted == id))
                .unwrap_or(false)
        })
        .cloned()
        .collect();
    let workspaces_changed = kept_workspaces.len() != workspaces.len();
    let remaining_groups = Value::Array(remaining);
    let ungrouped_repos = Value::Array(ungrouped);
    let kept_workspaces = Value::Array(kept_workspaces);
    let mut documents: Vec<(&str, &Value)> = vec![("projectGroups", &remaining_groups)];
    if repos_changed {
        documents.push(("repos", &ungrouped_repos));
    }
    if workspaces_changed {
        documents.push(("folderWorkspaces", &kept_workspaces));
    }
    storage::write_profile_state_domains(ctx.app, &documents)?;
    emit_repos_changed(ctx);
    Ok(Value::Bool(true))
}

/// `null` order means "append after the run's last repo", as `getNextProjectGroupOrder` does.
fn next_project_group_order(repos: &[Value], group_id: Option<&str>) -> f64 {
    repos
        .iter()
        .filter(|repo| repo.get("projectGroupId").and_then(Value::as_str) == group_id)
        .filter_map(|repo| repo.get("projectGroupOrder").and_then(Value::as_f64))
        .fold(-1.0_f64, f64::max)
        + 1.0
}

fn project_groups_move_project(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "projectGroups.moveProject")?;
    let project_id = catalog::required_text(params_map, "projectId", "projectGroups.moveProject")?;
    let host_id = catalog::nullable_text(params_map, "hostId");
    let requested_group = params_map
        .get("groupId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let groups = catalog::read_rows(ctx.app, "projectGroups")?;
    // An unknown group id ungroups the repo instead of failing the move.
    let group_id = requested_group.filter(|id| find_group_index(&groups, id).is_some());
    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let Some(index) = repos.iter().position(|repo| {
        let id_matches = repo.get("id").and_then(Value::as_str) == Some(project_id.as_str());
        let host_matches = match host_id.as_deref() {
            Some(host_id) => catalog::repo_execution_host_id(repo) == host_id,
            None => true,
        };
        id_matches && host_matches
    }) else {
        return Ok(Value::Null);
    };
    let siblings: Vec<Value> = repos
        .iter()
        .enumerate()
        .filter(|(sibling_index, _)| *sibling_index != index)
        .map(|(_, repo)| repo.clone())
        .collect();
    let order = params_map
        .get("order")
        .and_then(Value::as_f64)
        .unwrap_or_else(|| next_project_group_order(&siblings, group_id.as_deref()));
    repos[index]["projectGroupId"] = match group_id {
        Some(group_id) => Value::from(group_id),
        None => Value::Null,
    };
    repos[index]["projectGroupOrder"] = Value::from(order);
    let moved = repos[index].clone();
    storage::write_profile_state_domain(ctx.app, "repos", &Value::Array(repos), None)?;
    emit_repos_changed(ctx);
    Ok(moved)
}

fn project_groups_check_hooks(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projectGroups.checkHooks")?;
    let group_id = catalog::required_text(map, "groupId", "projectGroups.checkHooks")?;
    let groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let group = groups
        .into_iter()
        .find(|g| g.get("id").and_then(Value::as_str) == Some(group_id.as_str()));
    let Some(group) = group else {
        return Ok(json!({
            "status": "ok",
            "hasHooks": false,
            "hooks": Value::Null,
            "mayNeedUpdate": false,
            "setupRunPolicy": "ask",
            "setupConfig": Value::Null,
        }));
    };

    let hook_settings = group.get("hookSettings").cloned();
    let parent_path = group.get("parentPath").and_then(Value::as_str);
    let has_orca_yaml = parent_path
        .map(|p| Path::new(p).join("orca.yaml").is_file())
        .unwrap_or(false);
    let setup_run_policy = hook_settings
        .as_ref()
        .and_then(|s| s.get("setupRunPolicy"))
        .and_then(Value::as_str)
        .unwrap_or("ask");

    let mut out = json!({
        "status": "ok",
        "hasHooks": has_orca_yaml,
        "hooks": Value::Null,
        "mayNeedUpdate": false,
        "setupRunPolicy": setup_run_policy,
        "setupConfig": Value::Null,
    });
    if let Some(hs) = hook_settings {
        out.as_object_mut()
            .unwrap()
            .insert("hookSettings".to_string(), hs);
    }
    Ok(out)
}

struct NestedScanCtx<'a> {
    max_depth: usize,
    max_repos: usize,
    repos: &'a mut Vec<Value>,
    truncated: bool,
    timed_out: bool,
    cancel: &'a AtomicBool,
    deadline: Option<Instant>,
}

fn scan_nested_dir(dir: &Path, depth: usize, state: &mut NestedScanCtx<'_>) {
    if state.cancel.load(Ordering::Relaxed) {
        return;
    }
    if let Some(end) = state.deadline {
        if Instant::now() >= end {
            state.timed_out = true;
            return;
        }
    }
    if state.repos.len() >= state.max_repos {
        state.truncated = true;
        return;
    }
    if depth > 0 && dir.join(".git").exists() {
        let display = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| dir.to_string_lossy().to_string());
        state.repos.push(json!({
            "path": dir.to_string_lossy().to_string(),
            "displayName": display,
            "depth": depth,
        }));
        return;
    }
    if depth >= state.max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') || name_str == "node_modules" || name_str == "target" {
            continue;
        }
        scan_nested_dir(&path, depth + 1, state);
        if state.truncated || state.timed_out || state.cancel.load(Ordering::Relaxed) {
            return;
        }
    }
}

fn project_groups_scan_nested(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projectGroups.scanNested")?;
    let selected_path = catalog::required_text(map, "path", "projectGroups.scanNested")?;
    let scan_id = catalog::trimmed_text(map, "scanId");
    let options = map.get("options").and_then(Value::as_object);
    let max_depth = options
        .and_then(|o| o.get("maxDepth"))
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 10) as usize)
        .unwrap_or(4);
    let max_repos = options
        .and_then(|o| o.get("maxRepos"))
        .and_then(Value::as_u64)
        .map(|n| n.clamp(1, 500) as usize)
        .unwrap_or(100);
    let timeout_ms = options
        .and_then(|o| o.get("timeoutMs"))
        .and_then(Value::as_u64);

    let root = PathBuf::from(&selected_path);
    let selected_kind = if root.join(".git").exists() {
        "git_repo"
    } else {
        "non_git_folder"
    };

    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Some(ref sid) = scan_id {
        if let Ok(mut tokens) = nested_scan_tokens().lock() {
            if let Some(prev) = tokens.insert(sid.clone(), cancel_flag.clone()) {
                prev.store(true, Ordering::Relaxed);
            }
        }
    }

    let started = Instant::now();
    let deadline = timeout_ms.map(|ms| started + std::time::Duration::from_millis(ms));
    let mut repos = Vec::new();
    let mut scan_state = NestedScanCtx {
        max_depth,
        max_repos,
        repos: &mut repos,
        truncated: false,
        timed_out: false,
        cancel: &cancel_flag,
        deadline,
    };
    if root.is_dir() {
        scan_nested_dir(&root, 0, &mut scan_state);
    }
    let truncated = scan_state.truncated;
    let timed_out = scan_state.timed_out;
    let stopped = cancel_flag.load(Ordering::Relaxed);

    if let Some(ref sid) = scan_id {
        if let Ok(mut tokens) = nested_scan_tokens().lock() {
            if tokens
                .get(sid)
                .map(|f| Arc::ptr_eq(f, &cancel_flag))
                .unwrap_or(false)
            {
                tokens.remove(sid);
            }
        }
    }

    let result = json!({
        "selectedPath": selected_path,
        "selectedPathKind": selected_kind,
        "repos": repos,
        "truncated": truncated,
        "timedOut": timed_out,
        "stopped": stopped,
        "durationMs": started.elapsed().as_millis() as u64,
        "maxDepth": max_depth,
        "maxRepos": max_repos,
        "timeoutMs": timeout_ms,
    });
    if let Some(sid) = scan_id {
        let _ = ctx.window.emit(
            "host:projectGroups:nestedScanProgress",
            json!({ "scanId": sid, "scan": result }),
        );
    }
    Ok(result)
}

fn project_groups_cancel_nested_scan(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let scan_id = params
        .as_ref()
        .and_then(|p| p.get("scanId"))
        .and_then(Value::as_str);
    let Some(sid) = scan_id else {
        return Ok(Value::Bool(false));
    };
    let cancelled = if let Ok(mut tokens) = nested_scan_tokens().lock() {
        if let Some(flag) = tokens.remove(sid) {
            flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    } else {
        false
    };
    Ok(Value::Bool(cancelled))
}

fn project_groups_import_nested(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projectGroups.importNested")?;
    let parent_path = catalog::required_text(map, "parentPath", "projectGroups.importNested")?;
    let group_name = catalog::required_text(map, "groupName", "projectGroups.importNested")?;
    let mode = catalog::trimmed_text(map, "mode").unwrap_or_else(|| "group".to_string());
    let project_paths: Vec<String> = map
        .get("projectPaths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let now = catalog::now_ms();

    let created_group = if mode == "group" {
        let group_id = catalog::random_id()?;
        let next_tab = groups
            .iter()
            .filter_map(|g| g.get("tabOrder").and_then(Value::as_f64))
            .fold(-1.0_f64, f64::max)
            + 1.0;
        let group = json!({
            "id": group_id,
            "name": group_name,
            "parentPath": parent_path,
            "connectionId": map.get("connectionId").cloned().unwrap_or(Value::Null),
            "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
            "parentGroupId": Value::Null,
            "createdFrom": "folder-scan",
            "tabOrder": next_tab,
            "isCollapsed": false,
            "color": Value::Null,
            "createdAt": now,
            "updatedAt": now,
        });
        groups.push(group.clone());
        Some(group)
    } else {
        None
    };

    let known_paths: HashSet<String> = repos
        .iter()
        .filter_map(|r| r.get("path").and_then(Value::as_str).map(str::to_string))
        .collect();
    let group_id_for_repos = created_group
        .as_ref()
        .and_then(|g| g.get("id").and_then(Value::as_str))
        .map(str::to_string);

    let mut results = Vec::new();
    let mut imported_count = 0_u64;
    let mut already_known_count = 0_u64;
    let mut failed_count = 0_u64;

    for raw_path in project_paths {
        let p = Path::new(&raw_path);
        if !p.join(".git").exists() {
            failed_count += 1;
            results.push(json!({
                "path": raw_path,
                "status": "failed",
                "error": "Not a git repository",
                "errorCode": "not_git_repository",
            }));
            continue;
        }
        if known_paths.contains(&raw_path) {
            already_known_count += 1;
            let existing_id = repos
                .iter()
                .find(|r| r.get("path").and_then(Value::as_str) == Some(raw_path.as_str()))
                .and_then(|r| r.get("id").and_then(Value::as_str))
                .map(str::to_string);
            results.push(json!({
                "path": raw_path,
                "projectId": existing_id,
                "status": "already-known",
            }));
            continue;
        }
        let repo_id = catalog::random_id()?;
        let display_name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| raw_path.clone());
        let mut row = json!({
            "id": repo_id,
            "path": raw_path,
            "displayName": display_name,
            "badgeColor": "#3b82f6",
            "addedAt": now,
            "kind": "git",
            "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
        });
        if let Some(ref gid) = group_id_for_repos {
            row.as_object_mut()
                .unwrap()
                .insert("projectGroupId".to_string(), Value::String(gid.clone()));
        }
        repos.push(row);
        imported_count += 1;
        results.push(json!({
            "path": raw_path,
            "projectId": repo_id,
            "status": "imported",
        }));
    }

    let groups_val = Value::Array(groups);
    let repos_val = Value::Array(repos);
    storage::write_profile_state_domains(
        ctx.app,
        &[("projectGroups", &groups_val), ("repos", &repos_val)],
    )?;
    emit_repos_changed(ctx);

    let mut out = json!({
        "projects": results,
        "importedCount": imported_count,
        "alreadyKnownCount": already_known_count,
        "failedCount": failed_count,
    });
    if let Some(g) = created_group {
        out.as_object_mut()
            .unwrap()
            .insert("group".to_string(), g);
    }
    Ok(out)
}

pub const ROUTES: Routes = &[
    ("projectGroups.list", project_groups_list),
    ("projectGroups.create", project_groups_create),
    ("projectGroups.update", project_groups_update),
    ("projectGroups.updateMany", project_groups_update_many),
    ("projectGroups.delete", project_groups_delete),
    ("projectGroups.moveProject", project_groups_move_project),
    ("projectGroups.checkHooks", project_groups_check_hooks),
    ("projectGroups.scanNested", project_groups_scan_nested),
    (
        "projectGroups.cancelNestedScan",
        project_groups_cancel_nested_scan,
    ),
    ("projectGroups.importNested", project_groups_import_nested),
];
