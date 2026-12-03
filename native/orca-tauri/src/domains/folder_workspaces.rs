use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Map, Value};
use tauri::Emitter;

/// Fields the renderer owns on an update; anything else is ignored rather than persisted blindly.
const PASSTHROUGH_UPDATE_FIELDS: [&str; 16] = [
    "linkedTask",
    "linkedItems",
    "linkedTaskSourceContext",
    "comment",
    "isArchived",
    "isUnread",
    "isPinned",
    "workspaceStatus",
    "createdWithAgent",
    "pendingFirstAgentMessageRename",
    "firstAgentMessageRenameError",
    "smartTier",
    "smartAt",
    "diffComments",
    "externalConversations",
    "creatorProvenance",
];

fn emit_repos_changed(ctx: &Ctx<'_>) {
    let _ = ctx.window.emit("host:repos:changed", ());
}

fn is_visible_folder_workspace(entry: &Value) -> bool {
    entry.get("wslMovedTo").map(Value::is_null).unwrap_or(true)
}

fn folder_workspaces_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let entries = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let visible: Vec<Value> = entries
        .into_iter()
        .filter(is_visible_folder_workspace)
        .collect();
    Ok(Value::Array(visible))
}

fn find_index(rows: &[Value], key: &str, value: &str) -> Option<usize> {
    rows.iter()
        .position(|row| row.get(key).and_then(Value::as_str) == Some(value))
}

fn folder_workspaces_create(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "folderWorkspaces.create")?;
    let group_id = catalog::required_text(params_map, "projectGroupId", "folderWorkspaces.create")?;
    let groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let Some(group_index) = find_index(&groups, "id", &group_id) else {
        return Err("Folder-backed project group not found.".to_string());
    };
    let group = groups[group_index].clone();
    let group_path = group
        .get("parentPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|path| !path.is_empty());
    let folder_path =
        catalog::nullable_text(params_map, "folderPath").or_else(|| group_path.map(str::to_string));
    let Some(folder_path) = folder_path else {
        return Err("Folder-backed project group not found.".to_string());
    };
    let group_name = group
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Untitled group");
    let connection_id = catalog::nullable_text(params_map, "connectionId").or_else(|| {
        group
            .get("connectionId")
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let created_with_agent = params_map
        .get("createdWithAgent")
        .cloned()
        .unwrap_or(Value::Null);
    let now = catalog::now_ms();
    let mut workspace = json!({
        "id": catalog::random_id()?,
        "projectGroupId": group_id,
        "name": catalog::normalize_name(
            params_map.get("name").and_then(Value::as_str),
            &format!("{group_name} workspace"),
        ),
        "folderPath": folder_path,
        "connectionId": connection_id,
        "linkedTask": params_map.get("linkedTask").cloned().unwrap_or(Value::Null),
        "linkedTaskSourceContext": params_map
            .get("linkedTaskSourceContext")
            .cloned()
            .unwrap_or(Value::Null),
        "comment": "",
        "isArchived": false,
        "isUnread": false,
        "isPinned": false,
        "sortOrder": now,
        "lastActivityAt": now,
        "createdAt": now,
        "updatedAt": now,
    });
    if let Some(linked_items) = params_map.get("linkedItems") {
        workspace["linkedItems"] = linked_items.clone();
    }
    if !created_with_agent.is_null() {
        workspace["createdWithAgent"] = created_with_agent.clone();
        let wants_rename = params_map
            .get("pendingFirstAgentMessageRename")
            .and_then(Value::as_bool)
            == Some(true);
        if wants_rename {
            workspace["pendingFirstAgentMessageRename"] = Value::Bool(true);
        }
    }
    let mut workspaces = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    // Creation prepends: a new workspace sits above the previous ones in the sidebar.
    workspaces.insert(0, workspace.clone());
    storage::write_profile_state_domain(
        ctx.app,
        "folderWorkspaces",
        &Value::Array(workspaces),
        None,
    )?;
    emit_repos_changed(ctx);
    Ok(workspace)
}

fn apply_workspace_update(workspace: &mut Value, updates: &Map<String, Value>) {
    if let Some(name) = updates.get("name").and_then(Value::as_str) {
        let current = workspace
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Untitled workspace");
        workspace["name"] = Value::from(catalog::normalize_name(Some(name), current));
    }
    // A blank path is not a move; the stored workspace keeps the folder it already had.
    if let Some(folder_path) = catalog::nullable_text(updates, "folderPath") {
        workspace["folderPath"] = Value::from(folder_path);
    }
    if let Some(sort_order) = updates.get("sortOrder").and_then(Value::as_f64) {
        workspace["sortOrder"] = Value::from(sort_order);
    }
    match updates.get("manualOrder") {
        Some(order) if order.as_f64().is_some() => workspace["manualOrder"] = order.clone(),
        Some(_) => {
            if let Some(workspace) = workspace.as_object_mut() {
                workspace.remove("manualOrder");
            }
        }
        None => {}
    }
    if let Some(last_activity_at) = updates.get("lastActivityAt").and_then(Value::as_f64) {
        workspace["lastActivityAt"] = Value::from(last_activity_at);
    }
    if let Some(last_terminal_use_at) = updates.get("lastTerminalUseAt").and_then(Value::as_f64) {
        workspace["lastTerminalUseAt"] = Value::from(last_terminal_use_at);
    }
    // Tier and its timestamp move together, so a cleared tier cannot keep a stale `smartAt`.
    if updates.contains_key("smartTier") {
        workspace["smartTier"] = updates.get("smartTier").cloned().unwrap_or(Value::Null);
        workspace["smartAt"] = updates.get("smartAt").cloned().unwrap_or(Value::Null);
    }
    for field in PASSTHROUGH_UPDATE_FIELDS {
        if let Some(value) = updates.get(field) {
            workspace[field] = value.clone();
        }
    }
    workspace["updatedAt"] = Value::from(catalog::now_ms());
}

/// Refuses a folder the host itself cannot see, using the shared refusal tokens.
fn assert_path_usable(workspace: &Value) -> Result<(), String> {
    let path = workspace
        .get("folderPath")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let status = catalog::local_folder_path_status(path);
    match catalog::path_refusal(&status) {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

fn folder_workspaces_update(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "folderWorkspaces.update")?;
    let workspace_id =
        catalog::required_text(params_map, "folderWorkspaceId", "folderWorkspaces.update")?;
    let updates = params_map
        .get("updates")
        .and_then(Value::as_object)
        .ok_or_else(|| "folderWorkspaces.update requires an 'updates' object".to_string())?;
    let mut workspaces = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let Some(index) = find_index(&workspaces, "id", &workspace_id) else {
        return Ok(Value::Null);
    };
    apply_workspace_update(&mut workspaces[index], updates);
    if updates.contains_key("folderPath") {
        assert_path_usable(&workspaces[index])?;
    }
    let updated = workspaces[index].clone();
    storage::write_profile_state_domain(
        ctx.app,
        "folderWorkspaces",
        &Value::Array(workspaces),
        None,
    )?;
    emit_repos_changed(ctx);
    Ok(updated)
}

/// Known gap: workspace-session partitions, lineage and mobile tab selections are not pruned yet.
fn folder_workspaces_delete(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "folderWorkspaces.delete")?;
    let workspace_id =
        catalog::required_text(params_map, "folderWorkspaceId", "folderWorkspaces.delete")?;
    let workspaces = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let remaining: Vec<Value> = workspaces
        .iter()
        .filter(|workspace| {
            workspace.get("id").and_then(Value::as_str) != Some(workspace_id.as_str())
        })
        .cloned()
        .collect();
    if remaining.len() == workspaces.len() {
        return Ok(Value::Bool(false));
    }
    storage::write_profile_state_domain(
        ctx.app,
        "folderWorkspaces",
        &Value::Array(remaining),
        None,
    )?;
    emit_repos_changed(ctx);
    Ok(Value::Bool(true))
}

/// Mirrors `getFolderWorkspacePathStatus`: a folder claimed by two hosts is ambiguous, and a
/// remote claim never falls back to the local filesystem.
fn folder_workspaces_get_path_status(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params_map = catalog::object_of(&params, "folderWorkspaces.getPathStatus")?;
    let scope = catalog::required_text(params_map, "scope", "folderWorkspaces.getPathStatus")?;
    let (path, group_id, explicit_connection) = match scope.as_str() {
        "folder-workspace" => {
            let workspace_id = catalog::required_text(
                params_map,
                "folderWorkspaceId",
                "folderWorkspaces.getPathStatus",
            )?;
            let workspaces = catalog::read_rows(ctx.app, "folderWorkspaces")?;
            let Some(index) = find_index(&workspaces, "id", &workspace_id) else {
                return Err("folder_workspace_path_scope_not_found".to_string());
            };
            let workspace = &workspaces[index];
            let path = workspace
                .get("folderPath")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let group_id = workspace
                .get("projectGroupId")
                .and_then(Value::as_str)
                .map(str::to_string);
            let connection = workspace
                .get("connectionId")
                .and_then(Value::as_str)
                .map(str::to_string);
            (path, group_id, connection)
        }
        "project-group" => {
            let group_id = catalog::required_text(
                params_map,
                "projectGroupId",
                "folderWorkspaces.getPathStatus",
            )?;
            let groups = catalog::read_rows(ctx.app, "projectGroups")?;
            let Some(index) = find_index(&groups, "id", &group_id) else {
                return Err("folder_workspace_path_scope_not_found".to_string());
            };
            let group = &groups[index];
            let Some(path) = group
                .get("parentPath")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|path| !path.is_empty())
            else {
                return Err("folder_workspace_path_scope_not_found".to_string());
            };
            let connection = group
                .get("connectionId")
                .and_then(Value::as_str)
                .map(str::to_string);
            (path.to_string(), Some(group_id), connection)
        }
        "path" => {
            let path =
                catalog::required_text(params_map, "path", "folderWorkspaces.getPathStatus")?;
            let connection = catalog::nullable_text(params_map, "connectionId");
            (path, None, connection)
        }
        other => return Err(format!("unknown folder workspace path scope: {other}")),
    };
    if explicit_connection.is_some() {
        // A legacy `connectionId` means remote: the local host must not stat that path.
        return Ok(catalog::status_value(&path, false, Some("unavailable")));
    }
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let hosts: Vec<String> = repos
        .iter()
        .filter(|repo| {
            let in_group = match (
                &group_id,
                repo.get("projectGroupId").and_then(Value::as_str),
            ) {
                (Some(group_id), Some(repo_group)) => repo_group == group_id,
                _ => false,
            };
            let contains_path = repo
                .get("path")
                .and_then(Value::as_str)
                .map(|repo_path| catalog::is_path_inside_or_equal(repo_path, &path))
                .unwrap_or(false);
            in_group || contains_path
        })
        .map(catalog::repo_execution_host_id)
        .collect();
    let mut distinct = hosts;
    distinct.sort();
    distinct.dedup();
    if distinct.len() > 1 {
        return Ok(catalog::status_value(
            &path,
            false,
            Some("ambiguous-connection"),
        ));
    }
    if let Some(host) = distinct.first() {
        if host != catalog::LOCAL_EXECUTION_HOST_ID {
            return Ok(catalog::status_value(&path, false, Some("unavailable")));
        }
    }
    Ok(catalog::local_folder_path_status(&path))
}

pub const ROUTES: Routes = &[
    ("folderWorkspaces.list", folder_workspaces_list),
    (
        "folderWorkspaces.getPathStatus",
        folder_workspaces_get_path_status,
    ),
    ("folderWorkspaces.create", folder_workspaces_create),
    ("folderWorkspaces.update", folder_workspaces_update),
    ("folderWorkspaces.delete", folder_workspaces_delete),
];
