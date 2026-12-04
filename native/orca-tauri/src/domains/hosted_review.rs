use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

pub(crate) fn classify_provider_from_remote_url(remote_url: &str) -> &'static str {
    let lower = remote_url.to_ascii_lowercase();
    if lower.contains("github.com") {
        "github"
    } else if lower.contains("gitlab") {
        "gitlab"
    } else if lower.contains("bitbucket") {
        "bitbucket"
    } else if lower.contains("dev.azure.com") || lower.contains("visualstudio.com") {
        "azure-devops"
    } else if lower.contains("gitea") || lower.contains("codeberg") {
        "gitea"
    } else {
        "unsupported"
    }
}

fn find_registered_repo(app: &tauri::AppHandle, repo_path: &str, repo_id: Option<&str>) -> Result<Value, String> {
    let Some(Value::Array(repos)) = storage::read_optional_profile_state_domain(app, "repos")? else {
        return Err("Access denied: unknown repository".to_string());
    };
    let needle_path = Path::new(repo_path);
    for repo in repos {
        if let Some(id) = repo_id {
            if repo.get("id").and_then(Value::as_str) == Some(id)
                && repo.get("path").and_then(Value::as_str) == Some(repo_path)
            {
                return Ok(repo);
            }
        } else if repo
            .get("path")
            .and_then(Value::as_str)
            .is_some_and(|p| Path::new(p) == needle_path)
        {
            return Ok(repo);
        }
    }
    Err("Access denied: unknown repository".to_string())
}

fn detect_repo_provider(repo_path: &str) -> &'static str {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["remote", "get-url", "origin"])
        .output()
    else {
        return "unsupported";
    };
    if !out.status.success() {
        return "unsupported";
    }
    classify_provider_from_remote_url(&String::from_utf8_lossy(&out.stdout))
}

fn query_github_pr_for_branch(repo_path: &str, branch: &str) -> Option<Value> {
    let out = Command::new("gh")
        .current_dir(repo_path)
        .args([
            "pr",
            "view",
            branch,
            "--json",
            "number,title,state,url,updatedAt,isDraft,mergeable,reviewDecision,headRefOid,baseRefName",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed = serde_json::from_slice::<Value>(&out.stdout).ok()?;
    let number = parsed.get("number").and_then(Value::as_i64)?;
    let title = parsed.get("title").and_then(Value::as_str).unwrap_or("");
    let url = parsed.get("url").and_then(Value::as_str).unwrap_or("");
    let updated_at = parsed.get("updatedAt").and_then(Value::as_str).unwrap_or("");
    let is_draft = parsed.get("isDraft").and_then(Value::as_bool).unwrap_or(false);
    let state_str = match parsed.get("state").and_then(Value::as_str) {
        _ if is_draft => "draft",
        Some("MERGED") => "merged",
        Some("CLOSED") => "closed",
        _ => "open",
    };
    let mergeable = match parsed.get("mergeable").and_then(Value::as_str) {
        Some("CONFLICTING") => "CONFLICTING",
        Some("MERGEABLE") => "MERGEABLE",
        _ => "UNKNOWN",
    };
    Some(json!({
        "provider": "github",
        "number": number,
        "title": title,
        "state": state_str,
        "url": url,
        "status": "unknown",
        "updatedAt": updated_at,
        "mergeable": mergeable,
        "reviewDecision": parsed.get("reviewDecision").cloned().unwrap_or(Value::Null),
        "headSha": parsed.get("headRefOid").cloned().unwrap_or(Value::Null),
        "baseRefName": parsed.get("baseRefName").cloned().unwrap_or(Value::Null),
    }))
}

fn hosted_review_for_branch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "hostedReview.forBranch requires params".to_string())?;
    let repo_path = params
        .get("repoPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "hostedReview.forBranch requires repoPath".to_string())?;
    let repo_id = params.get("repoId").and_then(Value::as_str);
    let branch = params
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or("");
    let report_outcome = params
        .get("reportReadOutcome")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let repo = find_registered_repo(ctx.app, repo_path, repo_id)?;
    let is_remote = repo
        .get("connectionId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty());
    let review = if !is_remote && detect_repo_provider(repo_path) == "github" && !branch.is_empty() {
        query_github_pr_for_branch(repo_path, branch)
    } else {
        None
    };

    if report_outcome {
        to_host_value(json!({
            "review": review,
            "readOutcome": "provider",
        }))
    } else {
        to_host_value(review)
    }
}

fn hosted_review_get_creation_eligibility(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "hostedReview.getCreationEligibility requires params".to_string())?;
    let repo_path = params
        .get("repoPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "hostedReview.getCreationEligibility requires repoPath".to_string())?;
    let repo_id = params.get("repoId").and_then(Value::as_str);
    let _ = find_registered_repo(ctx.app, repo_path, repo_id)?;
    let provider = detect_repo_provider(repo_path);
    let eligible = provider == "github";
    to_host_value(json!({
        "eligible": eligible,
        "provider": provider,
        "reason": if eligible { Value::Null } else { Value::String("unsupported_provider".to_string()) },
    }))
}

fn hosted_review_create(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "hostedReview.create requires params".to_string())?;
    let repo_path = params
        .get("repoPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "hostedReview.create requires repoPath".to_string())?;
    let repo_id = params.get("repoId").and_then(Value::as_str);
    let _ = find_registered_repo(ctx.app, repo_path, repo_id)?;
    let title = params.get("title").and_then(Value::as_str).unwrap_or("");
    let body = params.get("body").and_then(Value::as_str).unwrap_or("");
    let base = params.get("baseBranch").and_then(Value::as_str);
    let draft = params.get("draft").and_then(Value::as_bool).unwrap_or(false);

    if detect_repo_provider(repo_path) != "github" {
        return Ok(json!({
            "ok": false,
            "error": "Hosted review creation on Tauri host currently supports GitHub repositories via gh CLI."
        }));
    }

    let mut cmd = Command::new("gh");
    cmd.current_dir(repo_path).args(["pr", "create", "--title", title, "--body", body]);
    if let Some(b) = base.filter(|s| !s.trim().is_empty()) {
        cmd.args(["--base", b]);
    }
    if draft {
        cmd.arg("--draft");
    }
    let out = cmd.output().map_err(|e| format!("run gh pr create: {e}"))?;
    if out.status.success() {
        let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(json!({ "ok": true, "url": url }))
    } else {
        Ok(json!({
            "ok": false,
            "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
        }))
    }
}

fn hosted_review_create_stacked(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(json!({
        "ok": false,
        "reason": "unsupported",
        "error": "Stacked hosted review creation is not supported for this remote yet."
    }))
}

pub const ROUTES: Routes = &[
    ("hostedReview.forBranch", hosted_review_for_branch),
    (
        "hostedReview.getCreationEligibility",
        hosted_review_get_creation_eligibility,
    ),
    ("hostedReview.create", hosted_review_create),
    ("hostedReview.createStacked", hosted_review_create_stacked),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_git_remote_hosted_review_providers() {
        assert_eq!(
            classify_provider_from_remote_url("git@github.com:stablyai/orca.git"),
            "github"
        );
        assert_eq!(
            classify_provider_from_remote_url("https://gitlab.com/org/repo.git"),
            "gitlab"
        );
        assert_eq!(
            classify_provider_from_remote_url("https://bitbucket.org/org/repo.git"),
            "bitbucket"
        );
    }
}
