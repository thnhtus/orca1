use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::path::Path;
use tauri::Emitter;

const ALLOWED_PROJECT_UPDATE_FIELDS: &[&str] = &[
    "displayName",
    "badgeColor",
    "repoIcon",
    "projectGroupId",
    "projectGroupOrder",
    "hiddenAt",
    "upstream",
    "hookSettings",
    "editorFormatter",
    "worktreeBaseRef",
    "worktreeBasePath",
    "issueSourcePreference",
    "defaultJiraProject",
    "forkSyncMode",
    "agentWorkspaceTrust",
    "browserProfileId",
];

fn projects_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(catalog::read_rows(ctx.app, "projects")?))
}

pub fn apply_project_update(
    projects: &mut [Value],
    project_id: &str,
    updates: &serde_json::Map<String, Value>,
) -> Option<Value> {
    let target = projects
        .iter_mut()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(project_id))?;
    let obj = target.as_object_mut()?;
    for (key, value) in updates {
        if ALLOWED_PROJECT_UPDATE_FIELDS.contains(&key.as_str()) {
            obj.insert(key.clone(), value.clone());
        }
    }
    Some(Value::Object(obj.clone()))
}

fn projects_update(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projects.update")?;
    let project_id = catalog::required_text(map, "projectId", "projects.update")?;
    let updates = map
        .get("updates")
        .and_then(Value::as_object)
        .ok_or_else(|| "projects.update requires an updates object".to_string())?;
    let mut projects = catalog::read_rows(ctx.app, "projects")?;
    let Some(updated) = apply_project_update(&mut projects, &project_id, updates) else {
        return Ok(Value::Null);
    };
    storage::write_profile_state_domain(ctx.app, "projects", &Value::Array(projects), None)?;
    let _ = ctx.window.emit("host:repos:changed", ());
    Ok(updated)
}

fn projects_list_host_setups(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(catalog::read_rows(ctx.app, "projectHostSetups")?))
}

fn find_project_row(projects: &[Value], project_id: &str) -> Option<Value> {
    projects
        .iter()
        .find(|p| p.get("id").and_then(Value::as_str) == Some(project_id))
        .cloned()
}

fn find_setup_index(setups: &[Value], setup_id: Option<&str>, project_id: &str, host_id: &str) -> Option<usize> {
    if let Some(sid) = setup_id {
        if let Some(idx) = setups.iter().position(|s| s.get("id").and_then(Value::as_str) == Some(sid)) {
            return Some(idx);
        }
    }
    setups.iter().position(|s| {
        s.get("projectId").and_then(Value::as_str) == Some(project_id)
            && s.get("hostId").and_then(Value::as_str) == Some(host_id)
    })
}

fn projects_create_host_setup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projects.createHostSetup")?;
    let project_id = catalog::required_text(map, "projectId", "projects.createHostSetup")?;
    let host_id = catalog::required_text(map, "hostId", "projects.createHostSetup")?;
    if !catalog::is_execution_host_id(&host_id) {
        return Err(format!("Invalid host ID: {host_id}"));
    }
    let projects = catalog::read_rows(ctx.app, "projects")?;
    let project = find_project_row(&projects, &project_id)
        .ok_or_else(|| format!("Project '{project_id}' not found"))?;
    let mut setups = catalog::read_rows(ctx.app, "projectHostSetups")?;
    let now = catalog::now_ms();
    let setup_id = catalog::trimmed_text(map, "setupId")
        .unwrap_or(catalog::random_id()?);
    let repo_id = catalog::trimmed_text(map, "repoId")
        .unwrap_or(catalog::random_id()?);
    let path = catalog::trimmed_text(map, "path").unwrap_or_default();
    let display_name = catalog::trimmed_text(map, "displayName")
        .or_else(|| {
            project
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| project_id.clone());
    let setup = json!({
        "id": setup_id,
        "projectId": project_id,
        "hostId": host_id,
        "executionHostId": host_id,
        "repoId": repo_id,
        "path": path,
        "displayName": display_name,
        "kind": map.get("kind").cloned().unwrap_or_else(|| json!("git")),
        "worktreeBasePath": map.get("worktreeBasePath").cloned().unwrap_or(Value::Null),
        "gitUsername": map.get("gitUsername").cloned().unwrap_or(Value::Null),
        "setupState": map.get("setupState").cloned().unwrap_or_else(|| json!("not-set-up")),
        "setupMethod": map.get("setupMethod").cloned().unwrap_or_else(|| json!("provisioned")),
        "createdAt": now,
        "updatedAt": now,
    });
    setups.push(setup.clone());
    storage::write_profile_state_domain(ctx.app, "projectHostSetups", &Value::Array(setups), None)?;
    let _ = ctx.window.emit("host:repos:changed", ());
    Ok(json!({ "project": project, "setup": setup }))
}

fn projects_setup_existing_folder(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projects.setupExistingFolder")?;
    let project_id = catalog::required_text(map, "projectId", "projects.setupExistingFolder")?;
    let host_id = catalog::required_text(map, "hostId", "projects.setupExistingFolder")?;
    let raw_path = catalog::required_text(map, "path", "projects.setupExistingFolder")?;
    if !catalog::is_execution_host_id(&host_id) {
        return Err(format!("Invalid host ID: {host_id}"));
    }
    if host_id == catalog::LOCAL_EXECUTION_HOST_ID {
        let p = Path::new(&raw_path);
        if !p.is_dir() {
            return Err(format!("Folder does not exist: {raw_path}"));
        }
    }
    let now = catalog::now_ms();
    let kind_str = map
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| *k == "git" || *k == "folder")
        .unwrap_or_else(|| {
            if Path::new(&raw_path).join(".git").exists() {
                "git"
            } else {
                "folder"
            }
        });
    let display_name = catalog::trimmed_text(map, "displayName").unwrap_or_else(|| {
        Path::new(&raw_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| raw_path.clone())
    });

    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let mut projects = catalog::read_rows(ctx.app, "projects")?;
    let mut setups = catalog::read_rows(ctx.app, "projectHostSetups")?;

    let repo_id = catalog::random_id()?;
    let repo = json!({
        "id": repo_id,
        "path": raw_path,
        "displayName": display_name,
        "badgeColor": "#3b82f6",
        "addedAt": now,
        "kind": kind_str,
        "executionHostId": host_id,
        "projectHostSetupMethod": map.get("setupMethod").cloned().unwrap_or_else(|| json!("imported-existing-folder")),
    });
    repos.push(repo.clone());

    let project = if let Some(existing) = find_project_row(&projects, &project_id) {
        existing
    } else {
        let created = json!({
            "id": project_id,
            "displayName": display_name,
            "badgeColor": "#3b82f6",
            "kind": kind_str,
            "sourceRepoIds": [repo_id],
            "createdAt": now,
            "updatedAt": now,
        });
        projects.push(created.clone());
        created
    };

    let setup_id = catalog::random_id()?;
    let setup = json!({
        "id": setup_id,
        "projectId": project_id,
        "hostId": host_id,
        "executionHostId": host_id,
        "repoId": repo_id,
        "path": raw_path,
        "displayName": display_name,
        "kind": kind_str,
        "setupState": "ready",
        "setupMethod": map.get("setupMethod").cloned().unwrap_or_else(|| json!("imported-existing-folder")),
        "createdAt": now,
        "updatedAt": now,
    });
    setups.push(setup.clone());

    let repos_val = Value::Array(repos);
    let projects_val = Value::Array(projects);
    let setups_val = Value::Array(setups);
    storage::write_profile_state_domains(
        ctx.app,
        &[
            ("repos", &repos_val),
            ("projects", &projects_val),
            ("projectHostSetups", &setups_val),
        ],
    )?;
    let _ = ctx.window.emit("host:repos:changed", ());
    Ok(json!({ "project": project, "setup": setup, "repo": repo }))
}

fn projects_update_host_setup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projects.updateHostSetup")?;
    let project_id = catalog::required_text(map, "projectId", "projects.updateHostSetup")?;
    let host_id = catalog::required_text(map, "hostId", "projects.updateHostSetup")?;
    let setup_id = catalog::trimmed_text(map, "setupId");
    let updates = map
        .get("updates")
        .and_then(Value::as_object)
        .ok_or_else(|| "projects.updateHostSetup requires updates object".to_string())?;

    let projects = catalog::read_rows(ctx.app, "projects")?;
    let project = find_project_row(&projects, &project_id)
        .ok_or_else(|| format!("Project '{project_id}' not found"))?;
    let mut setups = catalog::read_rows(ctx.app, "projectHostSetups")?;
    let idx = find_setup_index(&setups, setup_id.as_deref(), &project_id, &host_id)
        .ok_or_else(|| format!("Host setup for project '{project_id}' on '{host_id}' not found"))?;

    let allowed = [
        "displayName",
        "path",
        "worktreeBasePath",
        "setupState",
        "setupMethod",
        "gitUsername",
        "kind",
    ];
    let now = catalog::now_ms();
    if let Some(obj) = setups[idx].as_object_mut() {
        for (k, v) in updates {
            if allowed.contains(&k.as_str()) {
                obj.insert(k.clone(), v.clone());
            }
        }
        obj.insert("updatedAt".to_string(), json!(now));
    }
    let updated_setup = setups[idx].clone();
    let repo_id = updated_setup.get("repoId").and_then(Value::as_str);
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let linked_repo = repo_id.and_then(|rid| {
        repos
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(rid))
            .cloned()
    });
    storage::write_profile_state_domain(ctx.app, "projectHostSetups", &Value::Array(setups), None)?;
    let _ = ctx.window.emit("host:repos:changed", ());
    let mut out = json!({ "project": project, "setup": updated_setup });
    if let Some(repo) = linked_repo {
        out.as_object_mut()
            .unwrap()
            .insert("repo".to_string(), repo);
    }
    Ok(out)
}

fn projects_delete_host_setup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = catalog::object_of(&params, "projects.deleteHostSetup")?;
    let project_id = catalog::required_text(map, "projectId", "projects.deleteHostSetup")?;
    let host_id = catalog::required_text(map, "hostId", "projects.deleteHostSetup")?;
    let setup_id = catalog::trimmed_text(map, "setupId");

    let projects = catalog::read_rows(ctx.app, "projects")?;
    let project = find_project_row(&projects, &project_id)
        .ok_or_else(|| format!("Project '{project_id}' not found"))?;
    let mut setups = catalog::read_rows(ctx.app, "projectHostSetups")?;
    let idx = find_setup_index(&setups, setup_id.as_deref(), &project_id, &host_id)
        .ok_or_else(|| format!("Host setup for project '{project_id}' on '{host_id}' not found"))?;
    let removed_setup = setups.remove(idx);
    let mut repos = catalog::read_rows(ctx.app, "repos")?;
    let mut removed_repo = None;
    if let Some(rid) = removed_setup.get("repoId").and_then(Value::as_str) {
        if let Some(ridx) = repos
            .iter()
            .position(|r| r.get("id").and_then(Value::as_str) == Some(rid))
        {
            removed_repo = Some(repos.remove(ridx));
        }
    }
    let setups_val = Value::Array(setups);
    let repos_val = Value::Array(repos);
    storage::write_profile_state_domains(
        ctx.app,
        &[("projectHostSetups", &setups_val), ("repos", &repos_val)],
    )?;
    let _ = ctx.window.emit("host:repos:changed", ());
    let mut out = json!({ "project": project, "setup": removed_setup });
    if let Some(repo) = removed_repo {
        out.as_object_mut()
            .unwrap()
            .insert("repo".to_string(), repo);
    }
    Ok(out)
}

pub const ROUTES: Routes = &[
    ("projects.list", projects_list),
    ("projects.update", projects_update),
    ("projects.listHostSetups", projects_list_host_setups),
    ("projects.createHostSetup", projects_create_host_setup),
    (
        "projects.setupExistingFolder",
        projects_setup_existing_folder,
    ),
    ("projects.updateHostSetup", projects_update_host_setup),
    ("projects.deleteHostSetup", projects_delete_host_setup),
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn updates_only_allowlisted_project_fields() {
        let mut projects = vec![json!({ "id": "p1", "displayName": "Old", "path": "/repo" })];
        let mut updates = serde_json::Map::new();
        updates.insert("displayName".into(), json!("New"));
        updates.insert("id".into(), json!("hijack"));
        updates.insert("path".into(), json!("/evil"));

        let updated = apply_project_update(&mut projects, "p1", &updates).unwrap();
        assert_eq!(updated["displayName"], "New");
        assert_eq!(updated["id"], "p1");
        assert_eq!(updated["path"], "/repo");
    }
}
