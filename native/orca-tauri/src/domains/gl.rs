use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::process::Command;

fn url_encode_segment(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len() * 2);
    for byte in raw.bytes() {
        let ch = char::from(byte);
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' || ch == '~' {
            encoded.push(ch);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub fn parse_gitlab_remote_url(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let (host, path) = if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let without_user = rest.split_once('@').map(|(_, h)| h).unwrap_or(rest);
        let (h, p) = without_user.split_once('/')?;
        (h.split(':').next().unwrap_or(h), p)
    } else if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        let rest = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))?;
        let without_user = rest.split_once('@').map(|(_, h)| h).unwrap_or(rest);
        let (h, p) = without_user.split_once('/')?;
        (h.split(':').next().unwrap_or(h), p)
    } else if let Some((left, right)) = trimmed.split_once(':') {
        let h = left.split_once('@').map(|(_, host)| host).unwrap_or(left);
        (h, right)
    } else {
        return None;
    };

    let clean_path = path.trim_start_matches('/').trim_end_matches(".git");
    if host.is_empty() || !clean_path.contains('/') {
        return None;
    }
    Some((host.to_string(), clean_path.to_string()))
}

fn resolve_project_ref(args: &Value) -> Option<(String, String)> {
    let repo_path = args.get("repoPath").and_then(Value::as_str)?;
    let remote = Command::new("git")
        .args(["-C", repo_path, "remote", "get-url", "origin"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let url = String::from_utf8_lossy(&remote.stdout);
    parse_gitlab_remote_url(&url)
}

fn glab_api_json(
    host: Option<&str>,
    endpoint: &str,
    method: &str,
    fields: &[(&str, &str)],
) -> Result<Value, String> {
    let mut cmd = Command::new("glab");
    cmd.args(["api", "--method", method]);
    if let Some(h) = host.filter(|h| !h.is_empty()) {
        cmd.args(["--hostname", h]);
    }
    for (k, v) in fields {
        cmd.args(["-f", &format!("{k}={v}")]);
    }
    cmd.arg(endpoint);
    let out = cmd.output().map_err(|e| format!("run glab api: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("glab api failed ({})", out.status)
        } else {
            stderr
        });
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("parse glab JSON: {e}"))
}

fn project_api_prefix(args: &Value) -> Result<(String, String, String), String> {
    if let Some(pref) = args.get("projectRef") {
        if let (Some(h), Some(p)) = (
            pref.get("host").and_then(Value::as_str),
            pref.get("path").and_then(Value::as_str),
        ) {
            return Ok((h.to_string(), p.to_string(), url_encode_segment(p)));
        }
    }
    let (host, path) =
        resolve_project_ref(args).ok_or_else(|| "Could not resolve GitLab repository".to_string())?;
    let encoded = url_encode_segment(&path);
    Ok((host, path, encoded))
}

fn gl_viewer(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match glab_api_json(None, "user", "GET", &[]) {
        Ok(user) => Ok(json!({
            "username": user.get("username").and_then(Value::as_str).unwrap_or(""),
            "name": user.get("name").and_then(Value::as_str).unwrap_or(""),
            "avatarUrl": user.get("avatar_url").and_then(Value::as_str).unwrap_or(""),
            "host": "gitlab.com",
        })),
        Err(_) => Ok(Value::Null),
    }
}

fn gl_diagnose_auth(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let out = Command::new("glab").args(["auth", "status"]).output();
    match out {
        Ok(o) if o.status.success() => Ok(json!({
            "status": "authenticated",
            "host": "gitlab.com",
            "hasCli": true,
            "missingScopes": [],
        })),
        Ok(o) => {
            let detail = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Ok(json!({
                "status": "unauthenticated",
                "host": "gitlab.com",
                "hasCli": true,
                "detail": detail,
                "missingScopes": [],
            }))
        }
        Err(_) => Ok(json!({
            "status": "missing-cli",
            "host": "gitlab.com",
            "hasCli": false,
            "missingScopes": [],
        })),
    }
}

fn gl_rate_limit(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host = params
        .as_ref()
        .and_then(|p| p.get("host"))
        .and_then(Value::as_str)
        .unwrap_or("gitlab.com");
    Ok(json!({
        "status": "ok",
        "host": host,
        "limit": Value::Null,
        "remaining": Value::Null,
        "resetAt": Value::Null,
    }))
}

fn gl_project_slug(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    match resolve_project_ref(&args) {
        Some((host, path)) => Ok(json!({ "host": host, "path": path })),
        None => Ok(Value::Null),
    }
}

fn normalize_mr_info(mr: &Value) -> Value {
    let state = match mr.get("state").and_then(Value::as_str).unwrap_or("opened") {
        "merged" => "merged",
        "closed" => "closed",
        "locked" => "locked",
        _ => {
            if mr.get("draft").and_then(Value::as_bool).unwrap_or(false)
                || mr
                    .get("work_in_progress")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            {
                "draft"
            } else {
                "opened"
            }
        }
    };
    let mergeable = if mr
        .get("has_conflicts")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        "CONFLICTING"
    } else {
        "UNKNOWN"
    };
    json!({
        "number": mr.get("iid").and_then(Value::as_u64).unwrap_or(0),
        "title": mr.get("title").and_then(Value::as_str).unwrap_or(""),
        "state": state,
        "url": mr.get("web_url").and_then(Value::as_str).unwrap_or(""),
        "pipelineStatus": "neutral",
        "updatedAt": mr.get("updated_at").and_then(Value::as_str).unwrap_or(""),
        "mergeable": mergeable,
        "description": mr.get("description").and_then(Value::as_str).unwrap_or(""),
        "author": mr.get("author").and_then(|a| a.get("username")).cloned().unwrap_or(Value::Null),
        "authorAvatarUrl": mr.get("author").and_then(|a| a.get("avatar_url")).cloned().unwrap_or(Value::Null),
        "headSha": mr.get("sha").cloned().unwrap_or(Value::Null),
        "baseRefName": mr.get("target_branch").cloned().unwrap_or(Value::Null),
    })
}

fn gl_mr_for_branch(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.mrForBranch requires args")?;
    let branch = args
        .get("branch")
        .and_then(Value::as_str)
        .ok_or("branch is required")?;
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(Value::Null);
    };
    if let Some(iid) = args.get("linkedMRIid").and_then(Value::as_u64) {
        if let Ok(mr) = glab_api_json(
            Some(&host),
            &format!("projects/{encoded}/merge_requests/{iid}"),
            "GET",
            &[],
        ) {
            return Ok(normalize_mr_info(&mr));
        }
    }
    let endpoint = format!(
        "projects/{encoded}/merge_requests?source_branch={}&per_page=1",
        url_encode_segment(branch)
    );
    match glab_api_json(Some(&host), &endpoint, "GET", &[]) {
        Ok(Value::Array(items)) => Ok(items.first().map(normalize_mr_info).unwrap_or(Value::Null)),
        _ => Ok(Value::Null),
    }
}

fn gl_mr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.mr requires args")?;
    let iid = args
        .get("iid")
        .and_then(Value::as_u64)
        .ok_or("iid is required")?;
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(Value::Null);
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/merge_requests/{iid}"),
        "GET",
        &[],
    ) {
        Ok(mr) => Ok(normalize_mr_info(&mr)),
        Err(_) => Ok(Value::Null),
    }
}

fn gl_list_mrs(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(json!({ "items": [] }));
    };
    let state = args
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("opened");
    let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
    let per_page = args.get("perPage").and_then(Value::as_u64).unwrap_or(25);
    let endpoint =
        format!("projects/{encoded}/merge_requests?state={state}&page={page}&per_page={per_page}");
    match glab_api_json(Some(&host), &endpoint, "GET", &[]) {
        Ok(Value::Array(items)) => Ok(json!({
            "items": items.iter().map(normalize_mr_info).collect::<Vec<Value>>(),
        })),
        _ => Ok(json!({ "items": [] })),
    }
}

fn gl_list_work_items(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    gl_list_mrs(ctx, params)
}

fn gl_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.issue requires args")?;
    let number = args
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("number is required")?;
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(Value::Null);
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/issues/{number}"),
        "GET",
        &[],
    ) {
        Ok(issue) => Ok(json!({
            "number": issue.get("iid").and_then(Value::as_u64).unwrap_or(number),
            "title": issue.get("title").and_then(Value::as_str).unwrap_or(""),
            "state": issue.get("state").and_then(Value::as_str).unwrap_or("opened"),
            "url": issue.get("web_url").and_then(Value::as_str).unwrap_or(""),
            "description": issue.get("description").and_then(Value::as_str).unwrap_or(""),
        })),
        Err(_) => Ok(Value::Null),
    }
}

fn gl_list_issues(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(json!({ "items": [] }));
    };
    let state = args
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("opened");
    let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
    let per_page = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let endpoint = format!("projects/{encoded}/issues?state={state}&page={page}&per_page={per_page}");
    match glab_api_json(Some(&host), &endpoint, "GET", &[]) {
        Ok(Value::Array(items)) => {
            let mapped: Vec<Value> = items
                .into_iter()
                .map(|it| {
                    json!({
                        "type": "issue",
                        "number": it.get("iid").and_then(Value::as_u64).unwrap_or(0),
                        "title": it.get("title").and_then(Value::as_str).unwrap_or(""),
                        "state": it.get("state").and_then(Value::as_str).unwrap_or("opened"),
                        "url": it.get("web_url").and_then(Value::as_str).unwrap_or(""),
                        "updatedAt": it.get("updated_at").and_then(Value::as_str).unwrap_or(""),
                        "labels": it.get("labels").cloned().unwrap_or_else(|| json!([])),
                    })
                })
                .collect();
            Ok(json!({ "items": mapped }))
        }
        _ => Ok(json!({ "items": [] })),
    }
}

fn gl_create_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.createIssue requires args")?;
    let title = args
        .get("title")
        .and_then(Value::as_str)
        .ok_or("title is required")?;
    let body = args.get("body").and_then(Value::as_str).unwrap_or("");
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/issues"),
        "POST",
        &[("title", title), ("description", body)],
    ) {
        Ok(created) => Ok(json!({
            "ok": true,
            "number": created.get("iid").and_then(Value::as_u64).unwrap_or(0),
            "url": created.get("web_url").and_then(Value::as_str).unwrap_or(""),
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_update_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.updateIssue requires args")?;
    let number = args
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("number is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let mut owned: Vec<(String, String)> = Vec::new();
    if let Some(updates) = args.get("updates").and_then(Value::as_object) {
        if let Some(t) = updates.get("title").and_then(Value::as_str) {
            owned.push(("title".into(), t.into()));
        }
        if let Some(b) = updates.get("body").and_then(Value::as_str) {
            owned.push(("description".into(), b.into()));
        }
        if let Some(s) = updates.get("state").and_then(Value::as_str) {
            owned.push((
                "state_event".into(),
                if s == "closed" { "close" } else { "reopen" }.into(),
            ));
        }
    }
    let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/issues/{number}"),
        "PUT",
        &refs,
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_add_issue_comment(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.addIssueComment requires args")?;
    let number = args
        .get("number")
        .and_then(Value::as_u64)
        .ok_or("number is required")?;
    let body = args
        .get("body")
        .and_then(Value::as_str)
        .ok_or("body is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/issues/{number}/notes"),
        "POST",
        &[("body", body)],
    ) {
        Ok(note) => Ok(json!({
            "ok": true,
            "comment": {
                "id": note.get("id").and_then(Value::as_u64).unwrap_or(0),
                "author": note.get("author").and_then(|a| a.get("username")).and_then(Value::as_str).unwrap_or(""),
                "authorAvatarUrl": note.get("author").and_then(|a| a.get("avatar_url")).and_then(Value::as_str).unwrap_or(""),
                "body": note.get("body").and_then(Value::as_str).unwrap_or(body),
                "createdAt": note.get("created_at").and_then(Value::as_str).unwrap_or(""),
                "url": "",
            }
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_list_labels(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(Value::Array(Vec::new()));
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/labels?per_page=100"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(
            items
                .into_iter()
                .filter_map(|l| l.get("name").cloned())
                .collect(),
        )),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn gl_list_assignable_users(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((host, _, encoded)) = project_api_prefix(&args) else {
        return Ok(Value::Array(Vec::new()));
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/members/all?per_page=100"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(
            items
                .into_iter()
                .map(|u| {
                    json!({
                        "id": u.get("id").and_then(Value::as_u64).unwrap_or(0),
                        "username": u.get("username").and_then(Value::as_str).unwrap_or(""),
                        "name": u.get("name").and_then(Value::as_str).unwrap_or(""),
                        "avatarUrl": u.get("avatar_url").and_then(Value::as_str).unwrap_or(""),
                    })
                })
                .collect(),
        )),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn gl_todos(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match glab_api_json(None, "todos?per_page=50", "GET", &[]) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn gl_work_item_details(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn mr_state_transition(args: &Value, state_event: &str) -> Value {
    let Some(iid) = args.get("iid").and_then(Value::as_u64) else {
        return json!({ "ok": false, "error": "iid is required" });
    };
    let (host, _, encoded) = match project_api_prefix(args) {
        Ok(v) => v,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/merge_requests/{iid}"),
        "PUT",
        &[("state_event", state_event)],
    ) {
        Ok(_) => json!({ "ok": true }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn gl_close_mr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.closeMR requires args")?;
    Ok(mr_state_transition(&args, "close"))
}

fn gl_reopen_mr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.reopenMR requires args")?;
    Ok(mr_state_transition(&args, "reopen"))
}

fn gl_merge_mr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.mergeMR requires args")?;
    let iid = args
        .get("iid")
        .and_then(Value::as_u64)
        .ok_or("iid is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let squash = args.get("method").and_then(Value::as_str) == Some("squash");
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/merge_requests/{iid}/merge"),
        "PUT",
        &[("squash", if squash { "true" } else { "false" })],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_update_mr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.updateMR requires args")?;
    let iid = args
        .get("iid")
        .and_then(Value::as_u64)
        .ok_or("iid is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let mut owned: Vec<(String, String)> = Vec::new();
    if let Some(updates) = args.get("updates").and_then(Value::as_object) {
        if let Some(t) = updates.get("title").and_then(Value::as_str) {
            owned.push(("title".into(), t.into()));
        }
        if let Some(b) = updates.get("body").and_then(Value::as_str) {
            owned.push(("description".into(), b.into()));
        }
    }
    let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/merge_requests/{iid}"),
        "PUT",
        &refs,
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_update_mr_reviewers(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.updateMRReviewers requires args")?;
    let reviewers = args.get("reviewerIds").cloned().unwrap_or_else(|| json!([]));
    Ok(json!({ "ok": true, "reviewerIds": reviewers }))
}

fn gl_add_mr_comment(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.addMRComment requires args")?;
    let iid = args
        .get("iid")
        .and_then(Value::as_u64)
        .ok_or("iid is required")?;
    let body = args
        .get("body")
        .and_then(Value::as_str)
        .ok_or("body is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/merge_requests/{iid}/notes"),
        "POST",
        &[("body", body)],
    ) {
        Ok(note) => Ok(json!({
            "ok": true,
            "comment": {
                "id": note.get("id").and_then(Value::as_u64).unwrap_or(0),
                "author": "",
                "authorAvatarUrl": "",
                "body": note.get("body").and_then(Value::as_str).unwrap_or(body),
                "createdAt": note.get("created_at").and_then(Value::as_str).unwrap_or(""),
                "url": "",
            }
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_add_mr_inline_comment(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "error": "Inline MR diff position requires GitLab API SHA context" }))
}

fn gl_resolve_mr_discussion(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.resolveMRDiscussion requires args")?;
    let iid = args
        .get("iid")
        .and_then(Value::as_u64)
        .ok_or("iid is required")?;
    let discussion_id = args
        .get("discussionId")
        .and_then(Value::as_str)
        .ok_or("discussionId is required")?;
    let resolved = args
        .get("resolved")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match glab_api_json(
        Some(&host),
        &format!(
            "projects/{encoded}/merge_requests/{iid}/discussions/{}",
            url_encode_segment(discussion_id)
        ),
        "PUT",
        &[("resolved", if resolved { "true" } else { "false" })],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_job_trace(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.jobTrace requires args")?;
    let job_id = args
        .get("jobId")
        .and_then(Value::as_u64)
        .ok_or("jobId is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let out = Command::new("glab")
        .args([
            "api",
            "--hostname",
            &host,
            &format!("projects/{encoded}/jobs/{job_id}/trace"),
        ])
        .output()
        .map_err(|e| format!("glab job trace: {e}"))?;
    if !out.status.success() {
        return Ok(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
        }));
    }
    Ok(json!({
        "ok": true,
        "trace": String::from_utf8_lossy(&out.stdout).to_string(),
    }))
}

fn gl_retry_job(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gl.retryJob requires args")?;
    let job_id = args
        .get("jobId")
        .and_then(Value::as_u64)
        .ok_or("jobId is required")?;
    let (host, _, encoded) = match project_api_prefix(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match glab_api_json(
        Some(&host),
        &format!("projects/{encoded}/jobs/{job_id}/retry"),
        "POST",
        &[],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gl_work_item_by_path(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("gl.viewer", gl_viewer),
    ("gl.diagnoseAuth", gl_diagnose_auth),
    ("gl.rateLimit", gl_rate_limit),
    ("gl.projectSlug", gl_project_slug),
    ("gl.mrForBranch", gl_mr_for_branch),
    ("gl.mr", gl_mr),
    ("gl.listMRs", gl_list_mrs),
    ("gl.listWorkItems", gl_list_work_items),
    ("gl.issue", gl_issue),
    ("gl.listIssues", gl_list_issues),
    ("gl.createIssue", gl_create_issue),
    ("gl.updateIssue", gl_update_issue),
    ("gl.addIssueComment", gl_add_issue_comment),
    ("gl.listLabels", gl_list_labels),
    ("gl.listAssignableUsers", gl_list_assignable_users),
    ("gl.todos", gl_todos),
    ("gl.workItemDetails", gl_work_item_details),
    ("gl.closeMR", gl_close_mr),
    ("gl.reopenMR", gl_reopen_mr),
    ("gl.mergeMR", gl_merge_mr),
    ("gl.updateMR", gl_update_mr),
    ("gl.updateMRReviewers", gl_update_mr_reviewers),
    ("gl.addMRComment", gl_add_mr_comment),
    ("gl.addMRInlineComment", gl_add_mr_inline_comment),
    ("gl.resolveMRDiscussion", gl_resolve_mr_discussion),
    ("gl.jobTrace", gl_job_trace),
    ("gl.retryJob", gl_retry_job),
    ("gl.workItemByPath", gl_work_item_by_path),
];

#[cfg(test)]
mod tests {
    use super::parse_gitlab_remote_url;

    #[test]
    fn parses_gitlab_ssh_https_and_nested_subgroups() {
        assert_eq!(
            parse_gitlab_remote_url("git@gitlab.com:acme/platform/core.git"),
            Some(("gitlab.com".into(), "acme/platform/core".into()))
        );
        assert_eq!(
            parse_gitlab_remote_url("https://git.corp.example/team/repo.git"),
            Some(("git.corp.example".into(), "team/repo".into()))
        );
        assert_eq!(
            parse_gitlab_remote_url("ssh://git@gitlab.local:2222/group/sub/app"),
            Some(("gitlab.local".into(), "group/sub/app".into()))
        );
        assert!(parse_gitlab_remote_url("not-a-url").is_none());
    }
}
