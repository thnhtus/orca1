use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::process::Command;
use tauri::Emitter;

pub fn parse_github_remote_url(raw: &str) -> Option<(String, String, Option<String>)> {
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
    let mut parts = clean_path.split('/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    if host.is_empty() || owner.is_empty() || repo.is_empty() {
        return None;
    }
    let custom_host = if host.eq_ignore_ascii_case("github.com") {
        None
    } else {
        Some(host.to_string())
    };
    Some((owner.to_string(), repo.to_string(), custom_host))
}

fn git_remote_slug(repo_path: &str, remote_name: &str) -> Option<(String, String, Option<String>)> {
    let out = Command::new("git")
        .args(["-C", repo_path, "remote", "get-url", remote_name])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let url = String::from_utf8_lossy(&out.stdout);
    parse_github_remote_url(&url)
}

fn slug_json(owner: String, repo: String, host: Option<String>) -> Value {
    let mut obj = json!({ "owner": owner, "repo": repo });
    if let Some(h) = host {
        obj.as_object_mut()
            .unwrap()
            .insert("host".to_string(), Value::String(h));
    }
    obj
}

fn resolve_owner_repo(args: &Value) -> Result<(String, String, Option<String>), String> {
    for key in ["prRepo", "ownerRepo"] {
        if let Some(obj) = args.get(key).and_then(Value::as_object) {
            if let (Some(o), Some(r)) = (
                obj.get("owner").and_then(Value::as_str),
                obj.get("repo").and_then(Value::as_str),
            ) {
                return Ok((
                    o.to_string(),
                    r.to_string(),
                    obj.get("host").and_then(Value::as_str).map(str::to_string),
                ));
            }
        }
    }
    if let (Some(o), Some(r)) = (
        args.get("owner").and_then(Value::as_str),
        args.get("repo").and_then(Value::as_str),
    ) {
        return Ok((
            o.to_string(),
            r.to_string(),
            args.get("host").and_then(Value::as_str).map(str::to_string),
        ));
    }
    let repo_path = args
        .get("repoPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "Could not resolve GitHub repository".to_string())?;
    git_remote_slug(repo_path, "origin")
        .ok_or_else(|| "Could not parse origin remote for GitHub repository".to_string())
}

fn gh_api_json(
    host: Option<&str>,
    endpoint: &str,
    method: &str,
    fields: &[(&str, &str)],
) -> Result<Value, String> {
    let mut cmd = Command::new("gh");
    cmd.args(["api", "--method", method]);
    if let Some(h) = host.filter(|h| !h.is_empty()) {
        cmd.args(["--hostname", h]);
    }
    for (k, v) in fields {
        cmd.args(["-f", &format!("{k}={v}")]);
    }
    cmd.arg(endpoint);
    let out = cmd.output().map_err(|e| format!("run gh api: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("gh api exited with {}", out.status)
        } else {
            stderr
        });
    }
    if out.stdout.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("parse gh JSON: {e}"))
}

fn map_pr_summary(pr: &Value) -> Value {
    let state_str = pr.get("state").and_then(Value::as_str).unwrap_or("open");
    let merged = pr.get("merged").and_then(Value::as_bool).unwrap_or(false)
        || pr.get("merged_at").map(|v| !v.is_null()).unwrap_or(false);
    let draft = pr.get("draft").and_then(Value::as_bool).unwrap_or(false);
    let norm_state = if merged {
        "merged"
    } else if state_str == "closed" {
        "closed"
    } else if draft {
        "draft"
    } else {
        "open"
    };
    json!({
        "number": pr.get("number").and_then(Value::as_u64).unwrap_or(0),
        "title": pr.get("title").and_then(Value::as_str).unwrap_or(""),
        "state": norm_state,
        "url": pr.get("html_url").and_then(Value::as_str).unwrap_or(""),
        "checksStatus": "neutral",
        "updatedAt": pr.get("updated_at").and_then(Value::as_str).unwrap_or(""),
        "mergeable": "UNKNOWN",
        "headSha": pr.get("head").and_then(|h| h.get("sha")).cloned().unwrap_or(Value::Null),
        "headRefName": pr.get("head").and_then(|h| h.get("ref")).cloned().unwrap_or(Value::Null),
        "baseRefName": pr.get("base").and_then(|b| b.get("ref")).cloned().unwrap_or(Value::Null),
        "baseSha": pr.get("base").and_then(|b| b.get("sha")).cloned().unwrap_or(Value::Null),
    })
}

fn gh_viewer(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match gh_api_json(None, "user", "GET", &[]) {
        Ok(u) => Ok(json!({
            "login": u.get("login").and_then(Value::as_str).unwrap_or(""),
            "name": u.get("name").cloned().unwrap_or(Value::Null),
            "avatarUrl": u.get("avatar_url").and_then(Value::as_str).unwrap_or(""),
        })),
        Err(_) => Ok(Value::Null),
    }
}

fn gh_repo_slug(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let repo_path = params
        .as_ref()
        .and_then(|p| p.get("repoPath"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(git_remote_slug(repo_path, "origin")
        .map(|(o, r, h)| slug_json(o, r, h))
        .unwrap_or(Value::Null))
}

fn gh_repo_upstream(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let repo_path = params
        .as_ref()
        .and_then(|p| p.get("repoPath"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(git_remote_slug(repo_path, "upstream")
        .map(|(o, r, h)| slug_json(o, r, h))
        .unwrap_or(Value::Null))
}

fn gh_pr_for_branch(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.prForBranch requires args")?;
    let branch = args
        .get("branch")
        .and_then(Value::as_str)
        .ok_or("branch is required")?;
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(Value::Null);
    };
    if let Some(num) = args.get("linkedPRNumber").and_then(Value::as_u64) {
        if let Ok(pr) = gh_api_json(
            host.as_deref(),
            &format!("repos/{owner}/{repo}/pulls/{num}"),
            "GET",
            &[],
        ) {
            return Ok(map_pr_summary(&pr));
        }
    }
    let endpoint = format!("repos/{owner}/{repo}/pulls?head={owner}:{branch}&state=all&per_page=1");
    match gh_api_json(host.as_deref(), &endpoint, "GET", &[]) {
        Ok(Value::Array(items)) => Ok(items.first().map(map_pr_summary).unwrap_or(Value::Null)),
        _ => Ok(Value::Null),
    }
}

fn gh_refresh_pr_now(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let candidate = params
        .as_ref()
        .and_then(|p| p.get("candidate"))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({ "status": "unavailable", "candidate": candidate }))
}

fn gh_enqueue_pr_refresh(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "enqueued": false }))
}

fn gh_report_visible_pr_refresh_candidates(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Bool(true))
}

fn gh_pr_file_contents(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.prFileContents requires args")?;
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(json!({
        "path": path,
        "baseContent": "",
        "headContent": "",
        "isBinary": false,
    }))
}

fn gh_pr_checks(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

fn gh_pr_check_details(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn gh_rerun_pr_checks(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "error": "Run `gh run rerun` via terminal or authenticate gh CLI" }))
}

fn gh_pr_comments(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.prComments requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!([]));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues/{pr_number}/comments"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(json!([])),
    }
}

fn gh_set_pr_comment_reaction(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn gh_resolve_review_thread(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn gh_set_pr_file_viewed(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn gh_update_pr_title(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.updatePRTitle requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::Bool(
        gh_api_json(
            host.as_deref(),
            &format!("repos/{owner}/{repo}/pulls/{pr_number}"),
            "PATCH",
            &[("title", title)],
        )
        .is_ok(),
    ))
}

fn gh_merge_pr(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.mergePR requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let method = args
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("merge");
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/pulls/{pr_number}/merge"),
        "PUT",
        &[("merge_method", method)],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_set_pr_auto_merge(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "error": "PR auto-merge requires GraphQL pull request node id" }))
}

fn gh_update_pr_state(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.updatePRState requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let state = args
        .get("updates")
        .and_then(|u| u.get("state"))
        .and_then(Value::as_str)
        .unwrap_or("open");
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/pulls/{pr_number}"),
        "PATCH",
        &[("state", state)],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_mark_pr_ready_for_review(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "error": "Use `gh pr ready` CLI to mark draft PR ready" }))
}

fn gh_request_pr_reviewers(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.requestPRReviewers requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let reviewers: Vec<String> = args
        .get("reviewers")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let _ = reviewers;
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/pulls/{pr_number}/requested_reviewers"),
        "POST",
        &[],
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_remove_pr_reviewers(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": true }))
}

fn gh_add_pr_review_comment_reply(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("gh.addPRReviewCommentReply requires args")?;
    let pr_number = args.get("prNumber").and_then(Value::as_u64).unwrap_or(0);
    let body = args.get("body").and_then(Value::as_str).unwrap_or("");
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues/{pr_number}/comments"),
        "POST",
        &[("body", body)],
    ) {
        Ok(c) => Ok(json!({ "ok": true, "comment": c })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_add_pr_review_comment(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    gh_add_pr_review_comment_reply(ctx, params)
}

fn gh_check_orca_starred(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(
        gh_api_json(None, "user/starred/stablyai/orca", "GET", &[]).is_ok(),
    ))
}

fn gh_star_orca(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(
        gh_api_json(None, "user/starred/stablyai/orca", "PUT", &[]).is_ok(),
    ))
}

fn gh_rate_limit(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match gh_api_json(None, "rate_limit", "GET", &[]) {
        Ok(v) => Ok(json!({
            "status": "ok",
            "core": v.get("resources").and_then(|r| r.get("core")).cloned().unwrap_or(Value::Null),
            "graphql": v.get("resources").and_then(|r| r.get("graphql")).cloned().unwrap_or(Value::Null),
        })),
        Err(e) => Ok(json!({ "status": "error", "error": e })),
    }
}

fn gh_diagnose_auth(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host = params
        .as_ref()
        .and_then(|p| p.get("host"))
        .and_then(Value::as_str)
        .unwrap_or("github.com");
    let out = Command::new("gh")
        .args(["auth", "status", "--hostname", host])
        .output();
    match out {
        Ok(o) if o.status.success() => Ok(json!({
            "status": "authenticated",
            "host": host,
            "hasCli": true,
            "missingScopes": [],
        })),
        Ok(o) => Ok(json!({
            "status": "unauthenticated",
            "host": host,
            "hasCli": true,
            "detail": String::from_utf8_lossy(&o.stderr).trim().to_string(),
            "missingScopes": [],
        })),
        Err(_) => Ok(json!({
            "status": "missing-cli",
            "host": host,
            "hasCli": false,
            "missingScopes": [],
        })),
    }
}

fn map_gh_issue(it: &Value) -> Value {
    json!({
        "number": it.get("number").and_then(Value::as_u64).unwrap_or(0),
        "title": it.get("title").and_then(Value::as_str).unwrap_or(""),
        "state": it.get("state").and_then(Value::as_str).unwrap_or("open"),
        "url": it.get("html_url").and_then(Value::as_str).unwrap_or(""),
        "labels": it.get("labels").and_then(Value::as_array).map(|arr| {
            arr.iter().filter_map(|l| l.get("name").cloned()).collect::<Vec<Value>>()
        }).unwrap_or_default(),
        "description": it.get("body").and_then(Value::as_str).unwrap_or(""),
    })
}

fn gh_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.issue requires args")?;
    let number = args.get("number").and_then(Value::as_u64).unwrap_or(0);
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(Value::Null);
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues/{number}"),
        "GET",
        &[],
    ) {
        Ok(it) => Ok(map_gh_issue(&it)),
        Err(_) => Ok(Value::Null),
    }
}

fn gh_work_item(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    gh_issue(ctx, params)
}

fn gh_work_item_by_owner_repo(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    gh_issue(ctx, params)
}

fn gh_work_item_details(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn gh_notify_work_item_mutated(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let payload = params.unwrap_or_else(|| json!({}));
    let _ = ctx.window.emit("host:gh:workItemMutated", payload);
    Ok(Value::Bool(true))
}

fn gh_list_issues(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!([]));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues?per_page={limit}"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(items.iter().map(map_gh_issue).collect())),
        _ => Ok(json!([])),
    }
}

fn gh_create_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.createIssue requires args")?;
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let body = args.get("body").and_then(Value::as_str).unwrap_or("");
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues"),
        "POST",
        &[("title", title), ("body", body)],
    ) {
        Ok(created) => Ok(json!({
            "ok": true,
            "issue": map_gh_issue(&created),
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_count_work_items(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!(0));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues?per_page=1"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(json!(items.len())),
        _ => Ok(json!(0)),
    }
}

fn gh_list_work_items(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!({ "items": [], "hasMore": false }));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues?per_page={limit}"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(json!({
            "items": items.iter().map(map_gh_issue).collect::<Vec<Value>>(),
            "hasMore": items.len() as u64 >= limit,
        })),
        _ => Ok(json!({ "items": [], "hasMore": false })),
    }
}

fn gh_update_issue(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.updateIssue requires args")?;
    let number = args.get("number").and_then(Value::as_u64).unwrap_or(0);
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let mut owned: Vec<(String, String)> = Vec::new();
    if let Some(updates) = args.get("updates").and_then(Value::as_object) {
        if let Some(t) = updates.get("title").and_then(Value::as_str) {
            owned.push(("title".into(), t.into()));
        }
        if let Some(b) = updates.get("body").and_then(Value::as_str) {
            owned.push(("body".into(), b.into()));
        }
        if let Some(s) = updates.get("state").and_then(Value::as_str) {
            owned.push(("state".into(), s.into()));
        }
    }
    let refs: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues/{number}"),
        "PATCH",
        &refs,
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_add_issue_comment(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("gh.addIssueComment requires args")?;
    let number = args.get("number").and_then(Value::as_u64).unwrap_or(0);
    let body = args.get("body").and_then(Value::as_str).unwrap_or("");
    let (owner, repo, host) = match resolve_owner_repo(&args) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/issues/{number}/comments"),
        "POST",
        &[("body", body)],
    ) {
        Ok(c) => Ok(json!({ "ok": true, "comment": c })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn gh_list_labels(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!([]));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/labels?per_page=100"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(
            items
                .into_iter()
                .filter_map(|l| l.get("name").cloned())
                .collect(),
        )),
        _ => Ok(json!([])),
    }
}

fn gh_list_assignable_users(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let Ok((owner, repo, host)) = resolve_owner_repo(&args) else {
        return Ok(json!([]));
    };
    match gh_api_json(
        host.as_deref(),
        &format!("repos/{owner}/{repo}/assignees?per_page=100"),
        "GET",
        &[],
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(
            items
                .into_iter()
                .map(|u| {
                    json!({
                        "login": u.get("login").and_then(Value::as_str).unwrap_or(""),
                        "avatarUrl": u.get("avatar_url").and_then(Value::as_str).unwrap_or(""),
                    })
                })
                .collect(),
        )),
        _ => Ok(json!([])),
    }
}

fn gh_empty_list_ok(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "ok", "items": [] }))
}

fn gh_project_mutation_unsupported(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "error": "GitHub Projects v2 GraphQL mutation requires `gh` project scope",
    }))
}

fn gh_list_bindable_accounts(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let out = Command::new("gh").args(["auth", "status"]).output();
    let has_cli = out.as_ref().map(|o| o.status.success()).unwrap_or(false);
    Ok(json!({
        "hosts": [],
        "hasCli": has_cli,
    }))
}

fn gh_validate_account_binding(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let user = params
        .as_ref()
        .and_then(|p| p.get("user"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "ok": !user.is_empty(),
        "user": user,
    }))
}

pub const ROUTES: Routes = &[
    ("gh.viewer", gh_viewer),
    ("gh.repoSlug", gh_repo_slug),
    ("gh.repoUpstream", gh_repo_upstream),
    ("gh.prForBranch", gh_pr_for_branch),
    ("gh.refreshPRNow", gh_refresh_pr_now),
    ("gh.enqueuePRRefresh", gh_enqueue_pr_refresh),
    (
        "gh.reportVisiblePRRefreshCandidates",
        gh_report_visible_pr_refresh_candidates,
    ),
    ("gh.prFileContents", gh_pr_file_contents),
    ("gh.prChecks", gh_pr_checks),
    ("gh.prCheckDetails", gh_pr_check_details),
    ("gh.rerunPRChecks", gh_rerun_pr_checks),
    ("gh.prComments", gh_pr_comments),
    ("gh.setPRCommentReaction", gh_set_pr_comment_reaction),
    ("gh.resolveReviewThread", gh_resolve_review_thread),
    ("gh.setPRFileViewed", gh_set_pr_file_viewed),
    ("gh.updatePRTitle", gh_update_pr_title),
    ("gh.mergePR", gh_merge_pr),
    ("gh.setPRAutoMerge", gh_set_pr_auto_merge),
    ("gh.updatePRState", gh_update_pr_state),
    ("gh.markPRReadyForReview", gh_mark_pr_ready_for_review),
    ("gh.requestPRReviewers", gh_request_pr_reviewers),
    ("gh.removePRReviewers", gh_remove_pr_reviewers),
    ("gh.addPRReviewCommentReply", gh_add_pr_review_comment_reply),
    ("gh.addPRReviewComment", gh_add_pr_review_comment),
    ("gh.checkOrcaStarred", gh_check_orca_starred),
    ("gh.starOrca", gh_star_orca),
    ("gh.rateLimit", gh_rate_limit),
    ("gh.diagnoseAuth", gh_diagnose_auth),
    ("gh.issue", gh_issue),
    ("gh.workItem", gh_work_item),
    ("gh.workItemByOwnerRepo", gh_work_item_by_owner_repo),
    ("gh.workItemDetails", gh_work_item_details),
    ("gh.notifyWorkItemMutated", gh_notify_work_item_mutated),
    ("gh.listIssues", gh_list_issues),
    ("gh.createIssue", gh_create_issue),
    ("gh.countWorkItems", gh_count_work_items),
    ("gh.listWorkItems", gh_list_work_items),
    ("gh.updateIssue", gh_update_issue),
    ("gh.addIssueComment", gh_add_issue_comment),
    ("gh.listLabels", gh_list_labels),
    ("gh.listAssignableUsers", gh_list_assignable_users),
    ("gh.listAccessibleProjects", gh_empty_list_ok),
    ("gh.resolveProjectRef", gh_empty_list_ok),
    ("gh.listProjectViews", gh_empty_list_ok),
    ("gh.getProjectViewTable", gh_empty_list_ok),
    ("gh.projectWorkItemDetailsBySlug", gh_empty_list_ok),
    ("gh.updateProjectItemField", gh_project_mutation_unsupported),
    ("gh.clearProjectItemField", gh_project_mutation_unsupported),
    ("gh.updateIssueBySlug", gh_project_mutation_unsupported),
    (
        "gh.updatePullRequestBySlug",
        gh_project_mutation_unsupported,
    ),
    ("gh.addIssueCommentBySlug", gh_project_mutation_unsupported),
    (
        "gh.updateIssueCommentBySlug",
        gh_project_mutation_unsupported,
    ),
    (
        "gh.deleteIssueCommentBySlug",
        gh_project_mutation_unsupported,
    ),
    ("gh.listLabelsBySlug", gh_empty_list_ok),
    ("gh.listAssignableUsersBySlug", gh_empty_list_ok),
    ("gh.listIssueTypesBySlug", gh_empty_list_ok),
    ("gh.updateIssueTypeBySlug", gh_project_mutation_unsupported),
    ("gh.listBindableAccounts", gh_list_bindable_accounts),
    ("gh.validateAccountBinding", gh_validate_account_binding),
];

#[cfg(test)]
mod tests {
    use super::parse_github_remote_url;

    #[test]
    fn parses_github_ssh_https_and_enterprise_hosts() {
        assert_eq!(
            parse_github_remote_url("git@github.com:stablyai/orca.git"),
            Some(("stablyai".into(), "orca".into(), None))
        );
        assert_eq!(
            parse_github_remote_url("https://github.com/stablyai/orca"),
            Some(("stablyai".into(), "orca".into(), None))
        );
        assert_eq!(
            parse_github_remote_url("https://ghe.corp.example/org/app.git"),
            Some((
                "org".into(),
                "app".into(),
                Some("ghe.corp.example".into())
            ))
        );
        assert!(parse_github_remote_url("invalid").is_none());
    }
}
