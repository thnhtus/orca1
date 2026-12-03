use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Map, Value};
use tauri::Emitter;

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

pub const ROUTES: Routes = &[
    ("projectGroups.list", project_groups_list),
    ("projectGroups.create", project_groups_create),
    ("projectGroups.update", project_groups_update),
    ("projectGroups.updateMany", project_groups_update_many),
    ("projectGroups.delete", project_groups_delete),
    ("projectGroups.moveProject", project_groups_move_project),
];
