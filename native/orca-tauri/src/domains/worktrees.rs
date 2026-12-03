use super::api::{to_host_value, Ctx, Routes};
use super::fs::authorize_path;
use crate::storage;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParsedWorktree {
    id: String,
    repo_id: String,
    path: String,
    head: String,
    branch: String,
    is_bare: bool,
    is_main_worktree: bool,
    display_name: String,
    ownership: &'static str,
    selected_checkout: bool,
    visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lock_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prunable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prunable_reason: Option<String>,
}

fn parse_worktree_list_porcelain(repo_id: &str, raw: &str) -> Vec<ParsedWorktree> {
    let mut results = Vec::new();
    let mut path: Option<String> = None;
    let mut head = String::new();
    let mut branch = String::new();
    let mut is_bare = false;
    let mut locked = false;
    let mut lock_reason: Option<String> = None;
    let mut prunable = false;
    let mut prunable_reason: Option<String> = None;

    let flush = |results: &mut Vec<ParsedWorktree>,
                 path: &mut Option<String>,
                 head: &mut String,
                 branch: &mut String,
                 is_bare: &mut bool,
                 locked: &mut bool,
                 lock_reason: &mut Option<String>,
                 prunable: &mut bool,
                 prunable_reason: &mut Option<String>| {
        if let Some(wt_path) = path.take() {
            let is_main = results.is_empty();
            let short_branch = branch
                .strip_prefix("refs/heads/")
                .unwrap_or(branch.as_str())
                .to_string();
            let display_name = if !short_branch.is_empty() {
                short_branch.clone()
            } else {
                Path::new(&wt_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| wt_path.clone())
            };
            results.push(ParsedWorktree {
                id: format!("{repo_id}::{wt_path}"),
                repo_id: repo_id.to_string(),
                path: wt_path,
                head: std::mem::take(head),
                branch: short_branch,
                is_bare: *is_bare,
                is_main_worktree: is_main,
                display_name,
                ownership: if is_main { "external" } else { "orca-managed" },
                selected_checkout: is_main,
                visible: true,
                locked: (*locked).then_some(true),
                lock_reason: lock_reason.take(),
                prunable: (*prunable).then_some(true),
                prunable_reason: prunable_reason.take(),
            });
            *is_bare = false;
            *locked = false;
            *prunable = false;
            branch.clear();
        }
    };

    for line in raw.lines() {
        if line.trim().is_empty() {
            flush(
                &mut results,
                &mut path,
                &mut head,
                &mut branch,
                &mut is_bare,
                &mut locked,
                &mut lock_reason,
                &mut prunable,
                &mut prunable_reason,
            );
            continue;
        }
        if let Some(rest) = line.strip_prefix("worktree ") {
            flush(
                &mut results,
                &mut path,
                &mut head,
                &mut branch,
                &mut is_bare,
                &mut locked,
                &mut lock_reason,
                &mut prunable,
                &mut prunable_reason,
            );
            path = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("HEAD ") {
            head = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("branch ") {
            branch = rest.trim().to_string();
        } else if line == "bare" {
            is_bare = true;
        } else if let Some(rest) = line.strip_prefix("locked") {
            locked = true;
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                lock_reason = Some(trimmed.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("prunable") {
            prunable = true;
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                prunable_reason = Some(trimmed.to_string());
            }
        }
    }
    flush(
        &mut results,
        &mut path,
        &mut head,
        &mut branch,
        &mut is_bare,
        &mut locked,
        &mut lock_reason,
        &mut prunable,
        &mut prunable_reason,
    );
    results
}

fn find_local_repo_path(app: &tauri::AppHandle, repo_id: &str) -> Result<Option<String>, String> {
    let Some(Value::Array(repos)) = storage::read_optional_profile_state_domain(app, "repos")?
    else {
        return Ok(None);
    };
    for repo in repos {
        if repo.get("id").and_then(Value::as_str) != Some(repo_id) {
            continue;
        }
        let is_remote = repo
            .get("connectionId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty());
        if is_remote {
            return Err("remote SSH worktree listing is not migrated to Tauri host yet".to_string());
        }
        return Ok(repo.get("path").and_then(Value::as_str).map(str::to_string));
    }
    Ok(None)
}

fn worktrees_list_detected(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "worktrees.listDetected requires params".to_string())?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "worktrees.listDetected requires repoId".to_string())?;

    let Some(repo_path) = find_local_repo_path(ctx.app, repo_id)? else {
        return Ok(serde_json::json!({
            "repoId": repo_id,
            "authoritative": false,
            "source": "metadata-fallback",
            "worktrees": [],
            "unavailableReason": "repo-not-found",
        }));
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    let output = Command::new("git")
        .arg("-C")
        .arg(&authorized_repo)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .map_err(|error| format!("spawn git worktree list: {error}"))?;
    if !output.status.success() {
        return Ok(serde_json::json!({
            "repoId": repo_id,
            "authoritative": false,
            "source": "metadata-fallback",
            "worktrees": [],
            "unavailableReason": String::from_utf8_lossy(&output.stderr).trim().to_string(),
        }));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let worktrees = parse_worktree_list_porcelain(repo_id, &raw);
    Ok(serde_json::json!({
        "repoId": repo_id,
        "authoritative": true,
        "source": "git",
        "worktrees": worktrees,
    }))
}

fn worktrees_list_lineage(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let lineage = storage::read_optional_profile_state_domain(ctx.app, "worktreeLineage")?
        .unwrap_or_else(|| serde_json::json!({}));
    let workspace_lineage =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceLineage")?
            .unwrap_or_else(|| serde_json::json!({}));
    let cross_store_lineage =
        storage::read_optional_profile_state_domain(ctx.app, "crossStoreWorkspaceLineage")?
            .unwrap_or_else(|| serde_json::json!({}));
    Ok(serde_json::json!({
        "lineage": lineage,
        "workspaceLineage": workspace_lineage,
        "crossStoreLineage": cross_store_lineage,
        "installationId": "local-tauri",
    }))
}

fn worktrees_list_retired_names(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let repo_id = params
        .as_ref()
        .and_then(|value| value.get("repoId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let stored = storage::read_optional_profile_state_domain(ctx.app, "retiredWorktreeNamesByRepo")?;
    if let Some(entry) = stored
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(repo_id))
    {
        return Ok(entry.clone());
    }
    to_host_value(serde_json::json!({
        "version": 1,
        "names": [],
        "exhaustedTierCount": 0,
    }))
}

pub const ROUTES: Routes = &[
    ("worktrees.listDetected", worktrees_list_detected),
    ("worktrees.listLineage", worktrees_list_lineage),
    ("worktrees.listRetiredNames", worktrees_list_retired_names),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_worktree_list_porcelain() {
        let raw = "\
worktree /repos/orca
HEAD 1111111111111111111111111111111111111111
branch refs/heads/main

worktree /workspaces/orca-feat
HEAD 2222222222222222222222222222222222222222
branch refs/heads/feat/tauri
locked migration in progress
";
        let list = parse_worktree_list_porcelain("repo-1", raw);
        assert_eq!(list.len(), 2);
        assert!(list[0].is_main_worktree);
        assert_eq!(list[0].branch, "main");
        assert_eq!(list[0].ownership, "external");
        assert!(!list[1].is_main_worktree);
        assert_eq!(list[1].branch, "feat/tauri");
        assert_eq!(list[1].locked, Some(true));
        assert_eq!(list[1].lock_reason.as_deref(), Some("migration in progress"));
    }
}
