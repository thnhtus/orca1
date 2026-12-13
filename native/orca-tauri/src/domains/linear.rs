use super::api::{Ctx, Routes};
use crate::{os_keychain, storage};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const LINEAR_GRAPHQL_URL: &str = "https://api.linear.app/graphql";
const KEYCHAIN_PREFIX: &str = "orca.linear.apiKey";

fn secret_account(workspace_id: &str) -> String {
    format!("{KEYCHAIN_PREFIX}.{workspace_id}")
}

pub fn format_curl_auth_config(token: &str) -> Result<String, String> {
    let trimmed = token.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b == b'\r' || b == b'\n' || b == 0 || b == b'"')
    {
        return Err("Invalid Linear API key format".to_string());
    }
    Ok(format!(
        "header = \"Authorization: {trimmed}\"\nheader = \"Content-Type: application/json\"\n"
    ))
}

fn linear_graphql(token: &str, query: &str, variables: Value) -> Result<Value, String> {
    let config = format_curl_auth_config(token)?;
    let body = json!({ "query": query, "variables": variables }).to_string();

    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--fail-with-body",
            "-K",
            "-",
            "-X",
            "POST",
            "--data-binary",
            &body,
            LINEAR_GRAPHQL_URL,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn curl: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|e| format!("write curl stdin: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait curl: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("Linear API HTTP error ({})", out.status)
        } else {
            stderr
        });
    }
    let parsed: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("parse Linear JSON: {e}"))?;
    if let Some(errors) = parsed.get("errors").and_then(Value::as_array) {
        if let Some(first) = errors
            .first()
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
        {
            return Err(first.to_string());
        }
    }
    Ok(parsed.get("data").cloned().unwrap_or(Value::Null))
}

fn load_state(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(
        storage::read_optional_profile_state_domain(app, "linearWorkspaces")?.unwrap_or_else(|| {
            json!({
                "workspaces": [],
                "activeWorkspaceId": Value::Null,
                "selectedWorkspaceId": Value::Null,
            })
        }),
    )
}

fn save_state(app: &tauri::AppHandle, state: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(app, "linearWorkspaces", state, None)?;
    Ok(())
}

fn resolve_workspace_token(app: &tauri::AppHandle, workspace_id: Option<&str>) -> Result<(String, String), String> {
    let state = load_state(app)?;
    let target_id = workspace_id
        .filter(|s| !s.is_empty() && *s != "all")
        .or_else(|| state.get("activeWorkspaceId").and_then(Value::as_str))
        .ok_or_else(|| "Linear is not connected".to_string())?
        .to_string();
    let acc = secret_account(&target_id);
    let token = os_keychain::read_secret(&acc, None, Some(KEYCHAIN_PREFIX))?
        .ok_or_else(|| "Missing Linear credential in keychain".to_string())?;
    Ok((target_id, token))
}

fn linear_connect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let api_key = params
        .as_ref()
        .and_then(|p| p.get("apiKey"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let query = r#"query { viewer { id name email organization { id name urlKey } } }"#;
    let data = match linear_graphql(&api_key, query, json!({})) {
        Ok(d) => d,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let viewer_obj = &data["viewer"];
    let org = &viewer_obj["organization"];
    let org_id = org
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    let viewer = json!({
        "displayName": viewer_obj.get("name").and_then(Value::as_str).unwrap_or(""),
        "email": viewer_obj.get("email").cloned().unwrap_or(Value::Null),
        "organizationId": org_id,
        "organizationName": org.get("name").and_then(Value::as_str).unwrap_or("Workspace"),
        "organizationUrlKey": org.get("urlKey").cloned().unwrap_or(Value::Null),
    });

    os_keychain::save_secret(&secret_account(&org_id), &api_key)?;
    let mut state = load_state(ctx.app)?;
    let mut ws = state["workspaces"].as_array().cloned().unwrap_or_default();
    ws.retain(|w| w.get("id").and_then(Value::as_str) != Some(org_id.as_str()));
    let mut ws_entry = viewer.clone();
    ws_entry["id"] = Value::String(org_id.clone());
    ws.push(ws_entry);
    state["workspaces"] = Value::Array(ws);
    state["activeWorkspaceId"] = Value::String(org_id.clone());
    state["selectedWorkspaceId"] = Value::String(org_id);
    save_state(ctx.app, &state)?;

    Ok(json!({ "ok": true, "viewer": viewer }))
}

fn build_connection_status(state: &Value) -> Value {
    let workspaces = state["workspaces"].as_array().cloned().unwrap_or_default();
    let active_id = state.get("activeWorkspaceId").and_then(Value::as_str);
    let viewer = active_id.and_then(|aid| {
        workspaces
            .iter()
            .find(|w| w.get("id").and_then(Value::as_str) == Some(aid))
            .cloned()
    });
    json!({
        "connected": viewer.is_some(),
        "viewer": viewer,
        "workspaces": workspaces,
        "activeWorkspaceId": state.get("activeWorkspaceId").cloned().unwrap_or(Value::Null),
        "selectedWorkspaceId": state.get("selectedWorkspaceId").cloned().unwrap_or(Value::Null),
    })
}

fn linear_disconnect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ws_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str);
    let mut state = load_state(ctx.app)?;
    if let Some(id) = ws_id {
        let _ = os_keychain::delete_secret(&secret_account(id), None);
        if let Some(arr) = state["workspaces"].as_array_mut() {
            arr.retain(|w| w.get("id").and_then(Value::as_str) != Some(id));
        }
        if state["activeWorkspaceId"].as_str() == Some(id) {
            state["activeWorkspaceId"] = state["workspaces"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|w| w.get("id"))
                .cloned()
                .unwrap_or(Value::Null);
            state["selectedWorkspaceId"] = state["activeWorkspaceId"].clone();
        }
    } else {
        if let Some(arr) = state["workspaces"].as_array() {
            for w in arr {
                if let Some(id) = w.get("id").and_then(Value::as_str) {
                    let _ = os_keychain::delete_secret(&secret_account(id), None);
                }
            }
        }
        state["workspaces"] = json!([]);
        state["activeWorkspaceId"] = Value::Null;
        state["selectedWorkspaceId"] = Value::Null;
    }
    save_state(ctx.app, &state)?;
    Ok(Value::Null)
}

fn linear_select_workspace(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ws_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str)
        .ok_or("workspaceId is required")?;
    let mut state = load_state(ctx.app)?;
    state["selectedWorkspaceId"] = Value::String(ws_id.to_string());
    if ws_id != "all" {
        state["activeWorkspaceId"] = Value::String(ws_id.to_string());
    }
    save_state(ctx.app, &state)?;
    Ok(build_connection_status(&state))
}

fn linear_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let state = load_state(ctx.app)?;
    Ok(build_connection_status(&state))
}

fn linear_test_connection(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ws_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!({ "ok": false, "error": "Not connected to Linear" }));
    };
    let query = r#"query { viewer { name email organization { id name urlKey } } }"#;
    match linear_graphql(&token, query, json!({})) {
        Ok(data) => Ok(json!({
            "ok": true,
            "viewer": {
                "displayName": data["viewer"]["name"].as_str().unwrap_or(""),
                "email": data["viewer"]["email"].clone(),
                "organizationId": data["viewer"]["organization"]["id"].clone(),
                "organizationName": data["viewer"]["organization"]["name"].as_str().unwrap_or(""),
            }
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn linear_search_issues(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(Value::Array(Vec::new()));
    };
    let query_text = args.get("query").and_then(Value::as_str).unwrap_or("");
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let gql = r#"query($term: String!, $first: Int!) { searchIssues(term: $term, first: $first) { nodes { id identifier title url priority description state { id name type color } } } }"#;
    match linear_graphql(&token, gql, json!({ "term": query_text, "first": limit })) {
        Ok(data) => Ok(data["searchIssues"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn linear_list_issues(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!({ "items": [] }));
    };
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let gql = r#"query($first: Int!) { issues(first: $first) { nodes { id identifier title url priority description state { id name type color } } } }"#;
    match linear_graphql(&token, gql, json!({ "first": limit })) {
        Ok(data) => Ok(json!({
            "items": data["issues"]["nodes"].as_array().cloned().unwrap_or_default(),
        })),
        Err(_) => Ok(json!({ "items": [] })),
    }
}

fn linear_create_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.createIssue requires args")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let (_, token) = match resolve_workspace_token(ctx.app, ws_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let gql = r#"mutation($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { id identifier title url } } }"#;
    match linear_graphql(&token, gql, json!({ "input": args })) {
        Ok(data) => {
            let issue = &data["issueCreate"]["issue"];
            Ok(json!({
                "ok": true,
                "id": issue["id"].as_str().unwrap_or(""),
                "identifier": issue["identifier"].as_str().unwrap_or(""),
                "title": issue["title"].as_str().unwrap_or(""),
                "url": issue["url"].as_str().unwrap_or(""),
            }))
        }
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn linear_get_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.getIssue requires args")?;
    let id = args.get("id").and_then(Value::as_str).ok_or("id is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(Value::Null);
    };
    let gql = r#"query($id: String!) { issue(id: $id) { id identifier title description url priority state { id name type color } } }"#;
    match linear_graphql(&token, gql, json!({ "id": id })) {
        Ok(data) => Ok(data.get("issue").cloned().unwrap_or(Value::Null)),
        Err(_) => Ok(Value::Null),
    }
}

fn linear_update_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.updateIssue requires args")?;
    let id = args.get("id").and_then(Value::as_str).ok_or("id is required")?;
    let updates = args.get("updates").cloned().unwrap_or_else(|| json!({}));
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let (_, token) = match resolve_workspace_token(ctx.app, ws_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let gql = r#"mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }"#;
    match linear_graphql(&token, gql, json!({ "id": id, "input": updates })) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn linear_add_issue_comment(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.addIssueComment requires args")?;
    let issue_id = args
        .get("issueId")
        .and_then(Value::as_str)
        .ok_or("issueId is required")?;
    let body = args
        .get("body")
        .and_then(Value::as_str)
        .ok_or("body is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let (_, token) = match resolve_workspace_token(ctx.app, ws_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let gql = r#"mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success comment { id } } }"#;
    match linear_graphql(
        &token,
        gql,
        json!({ "input": { "issueId": issue_id, "body": body } }),
    ) {
        Ok(data) => Ok(json!({
            "ok": true,
            "id": data["commentCreate"]["comment"]["id"].as_str().unwrap_or(""),
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn linear_issue_comments(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.issueComments requires args")?;
    let issue_id = args
        .get("issueId")
        .and_then(Value::as_str)
        .ok_or("issueId is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!([]));
    };
    let gql = r#"query($id: String!) { issue(id: $id) { comments { nodes { id body createdAt user { name } } } } }"#;
    match linear_graphql(&token, gql, json!({ "id": issue_id })) {
        Ok(data) => Ok(data["issue"]["comments"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn linear_list_teams(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ws_id = params
        .as_ref()
        .and_then(|p| p.get("workspaceId"))
        .and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!([]));
    };
    let gql = r#"query { teams { nodes { id key name } } }"#;
    match linear_graphql(&token, gql, json!({})) {
        Ok(data) => Ok(data["teams"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn linear_list_projects(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!({ "items": [] }));
    };
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let gql = r#"query($first: Int!) { projects(first: $first) { nodes { id name state url } } }"#;
    match linear_graphql(&token, gql, json!({ "first": limit })) {
        Ok(data) => Ok(json!({
            "items": data["projects"]["nodes"].as_array().cloned().unwrap_or_default(),
        })),
        Err(_) => Ok(json!({ "items": [] })),
    }
}

fn linear_create_project(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.createProject requires args")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let (_, token) = match resolve_workspace_token(ctx.app, ws_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let gql = r#"mutation($input: ProjectCreateInput!) { projectCreate(input: $input) { success project { id name url state } } }"#;
    match linear_graphql(&token, gql, json!({ "input": args })) {
        Ok(data) => Ok(json!({
            "ok": true,
            "project": data["projectCreate"]["project"],
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn linear_get_project(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.getProject requires args")?;
    let id = args.get("id").and_then(Value::as_str).ok_or("id is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(Value::Null);
    };
    let gql = r#"query($id: String!) { project(id: $id) { id name description url state } }"#;
    match linear_graphql(&token, gql, json!({ "id": id })) {
        Ok(data) => Ok(data.get("project").cloned().unwrap_or(Value::Null)),
        Err(_) => Ok(Value::Null),
    }
}

fn linear_list_project_issues(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.listProjectIssues requires args")?;
    let project_id = args
        .get("projectId")
        .and_then(Value::as_str)
        .ok_or("projectId is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!({ "items": [] }));
    };
    let gql = r#"query($id: String!) { project(id: $id) { issues { nodes { id identifier title url state { id name type color } } } } }"#;
    match linear_graphql(&token, gql, json!({ "id": project_id })) {
        Ok(data) => Ok(json!({
            "items": data["project"]["issues"]["nodes"].as_array().cloned().unwrap_or_default(),
        })),
        Err(_) => Ok(json!({ "items": [] })),
    }
}

fn linear_list_custom_views(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "items": [] }))
}

fn linear_get_custom_view(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn linear_list_custom_view_issues(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "items": [] }))
}

fn linear_list_custom_view_projects(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "items": [] }))
}

fn linear_team_states(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.teamStates requires args")?;
    let team_id = args
        .get("teamId")
        .and_then(Value::as_str)
        .ok_or("teamId is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!([]));
    };
    let gql = r#"query($id: String!) { team(id: $id) { states { nodes { id name type color position } } } }"#;
    match linear_graphql(&token, gql, json!({ "id": team_id })) {
        Ok(data) => Ok(data["team"]["states"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn linear_team_labels(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.teamLabels requires args")?;
    let team_id = args
        .get("teamId")
        .and_then(Value::as_str)
        .ok_or("teamId is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!([]));
    };
    let gql = r#"query($id: String!) { team(id: $id) { labels { nodes { id name color } } } }"#;
    match linear_graphql(&token, gql, json!({ "id": team_id })) {
        Ok(data) => Ok(data["team"]["labels"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn linear_team_members(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("linear.teamMembers requires args")?;
    let team_id = args
        .get("teamId")
        .and_then(Value::as_str)
        .ok_or("teamId is required")?;
    let ws_id = args.get("workspaceId").and_then(Value::as_str);
    let Ok((_, token)) = resolve_workspace_token(ctx.app, ws_id) else {
        return Ok(json!([]));
    };
    let gql = r#"query($id: String!) { team(id: $id) { members { nodes { id displayName name email avatarUrl } } } }"#;
    match linear_graphql(&token, gql, json!({ "id": team_id })) {
        Ok(data) => Ok(data["team"]["members"]["nodes"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

pub const ROUTES: Routes = &[
    ("linear.connect", linear_connect),
    ("linear.disconnect", linear_disconnect),
    ("linear.selectWorkspace", linear_select_workspace),
    ("linear.status", linear_status),
    ("linear.testConnection", linear_test_connection),
    ("linear.searchIssues", linear_search_issues),
    ("linear.listIssues", linear_list_issues),
    ("linear.createIssue", linear_create_issue),
    ("linear.getIssue", linear_get_issue),
    ("linear.updateIssue", linear_update_issue),
    ("linear.addIssueComment", linear_add_issue_comment),
    ("linear.issueComments", linear_issue_comments),
    ("linear.listTeams", linear_list_teams),
    ("linear.listProjects", linear_list_projects),
    ("linear.createProject", linear_create_project),
    ("linear.getProject", linear_get_project),
    ("linear.listProjectIssues", linear_list_project_issues),
    ("linear.listCustomViews", linear_list_custom_views),
    ("linear.getCustomView", linear_get_custom_view),
    ("linear.listCustomViewIssues", linear_list_custom_view_issues),
    (
        "linear.listCustomViewProjects",
        linear_list_custom_view_projects,
    ),
    ("linear.teamStates", linear_team_states),
    ("linear.teamLabels", linear_team_labels),
    ("linear.teamMembers", linear_team_members),
];

#[cfg(test)]
mod tests {
    use super::format_curl_auth_config;

    #[test]
    fn rejects_header_injection_and_formats_curl_stdin_config() {
        let ok = format_curl_auth_config("lin_api_abc123").unwrap();
        assert!(ok.contains("Authorization: lin_api_abc123"));
        assert!(format_curl_auth_config("bad\nheader").is_err());
        assert!(format_curl_auth_config("bad\"quote").is_err());
        assert!(format_curl_auth_config("").is_err());
    }
}
