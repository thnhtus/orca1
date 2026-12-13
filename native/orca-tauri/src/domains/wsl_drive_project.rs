//! `wslDriveProject` namespace: converting a WSL-runtime project living on a Windows drive to
//! Windows Git while its terminals stay in WSL (D1c).
//!
//! Ports `src/main/wsl/filesystem/wsl-drive-project-windows-git.ts` and the gating of
//! `src/main/ipc/wsl/wsl-drive-project-handlers.ts`. Windows-only by nature: elsewhere it answers
//! `not-wsl-runtime`, exactly what the old stub did everywhere.

use super::api::{Ctx, Routes};
use crate::domains::profile_catalog as catalog;
use serde_json::{json, Value};
use std::path::Path;

const WSL_HOSTS_GATE_SETTING: &str = "wslHostsEnabled";

fn is_windows_drive_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_wsl_unc_path(path: &str) -> bool {
    let lower = path.trim_start_matches('/').to_ascii_lowercase();
    lower.starts_with("wsl$/") || lower.starts_with("wsl.localhost/") || lower.starts_with("wsl$\\") || lower.starts_with("wsl.localhost\\")
}

fn is_folder_repo(repo: &Value) -> bool {
    repo.get("kind").and_then(Value::as_str) == Some("folder")
}

/// `resolveProjectExecutionRuntime` reduced to what the gate reads: the project preference first,
/// then the global Windows default.
fn project_runtime(project: &Value, global_default: &Value) -> (Option<String>, bool) {
    let preference = project.get("localWindowsRuntimePreference");
    let kind = preference.and_then(|value| value.get("kind")).and_then(Value::as_str);
    match kind {
        Some("windows-host") => (None, true),
        Some("wsl") => {
            let distro = preference
                .and_then(|value| value.get("distro"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let git = preference.and_then(|value| value.get("git")).and_then(Value::as_str);
            (distro, git == Some("windows-host"))
        }
        _ => {
            let global = global_default;
            if global.get("kind").and_then(Value::as_str) == Some("wsl") {
                (
                    global
                        .get("distro")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    false,
                )
            } else {
                (None, true)
            }
        }
    }
}

fn wsl_hosts_opted_in(ctx: &Ctx<'_>) -> bool {
    crate::storage::read_optional_profile_state_domain(ctx.app, "settings")
        .ok()
        .flatten()
        .and_then(|settings| settings.get(WSL_HOSTS_GATE_SETTING).and_then(Value::as_bool))
        .unwrap_or(false)
}

fn run_windows_git(args: &[&str], cwd: &Path) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|error| format!("spawn git: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn read_config(repo_path: &Path, scope: &[&str]) -> Option<String> {
    let mut args = vec!["config"];
    args.extend_from_slice(scope);
    args.extend_from_slice(&["--get", "core.autocrlf"]);
    let value = run_windows_git(&args, repo_path).ok()?.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// Linked worktrees whose recorded link is a Linux path, i.e. WSL Git wrote it.
fn wsl_authored_worktree_paths(repo_path: &Path) -> Vec<String> {
    let Ok(common_dir) = run_windows_git(&["rev-parse", "--git-common-dir"], repo_path) else {
        return Vec::new();
    };
    let common = repo_path.join(common_dir.trim());
    let Ok(entries) = std::fs::read_dir(common.join("worktrees")) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let Ok(link) = std::fs::read_to_string(entry.path().join("gitdir")) else {
            continue;
        };
        let link = link.trim();
        // A POSIX path written by WSL Git, not the `C:\…` a Windows Git writes.
        if link.starts_with('/') {
            paths.push(link.trim_end_matches("/.git").to_string());
        }
    }
    paths
}

fn preview(ctx: &Ctx<'_>, project_id: &str) -> Value {
    if !cfg!(windows) || !wsl_hosts_opted_in(ctx) {
        return json!({
            "projectId": project_id,
            "distro": null,
            "repos": [],
            "blockers": [{ "kind": "not-wsl-runtime" }],
        });
    }
    let Ok(projects) = catalog::read_rows(ctx.app, "projects") else {
        return json!({ "projectId": project_id, "distro": null, "repos": [], "blockers": [{ "kind": "not-wsl-runtime" }] });
    };
    let Some(project) = projects
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(project_id))
    else {
        return json!({
            "projectId": project_id,
            "distro": null,
            "repos": [],
            "blockers": [{ "kind": "missing" }],
        });
    };
    let global_default = crate::storage::read_optional_profile_state_domain(ctx.app, "settings")
        .ok()
        .flatten()
        .and_then(|settings| settings.get("localWindowsRuntimeDefault").cloned())
        .unwrap_or(Value::Null);
    let (distro, windows_git) = project_runtime(project, &global_default);
    if distro.is_none() {
        return json!({
            "projectId": project_id,
            "distro": null,
            "repos": [],
            "blockers": [{ "kind": "runtime-needs-repair" }],
        });
    }
    if windows_git {
        return json!({
            "projectId": project_id,
            "distro": null,
            "repos": [],
            "blockers": [{ "kind": "not-wsl-runtime" }],
        });
    }
    let source_ids: Vec<&str> = project
        .get("sourceRepoIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let repos: Vec<Value> = catalog::read_rows(ctx.app, "repos")
        .unwrap_or_default()
        .into_iter()
        .filter(|repo| {
            repo.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| source_ids.contains(&id))
                && !is_folder_repo(repo)
        })
        .collect();
    let mut blockers = Vec::new();
    for repo in &repos {
        let path = repo.get("path").and_then(Value::as_str).unwrap_or("");
        if catalog::repo_execution_host_id(repo) != catalog::LOCAL_EXECUTION_HOST_ID
            || !is_windows_drive_path(path)
        {
            blockers.push(json!({ "kind": "not-windows-drive", "repoId": repo["id"] }));
            continue;
        }
        if repo
            .get("worktreeBasePath")
            .and_then(Value::as_str)
            .is_some_and(is_wsl_unc_path)
        {
            blockers.push(json!({ "kind": "worktree-folder-in-distro", "repoId": repo["id"] }));
        }
    }
    if !blockers.is_empty() {
        return json!({ "projectId": project_id, "distro": distro, "repos": [], "blockers": blockers });
    }
    if let Some(first) = repos.first().and_then(|repo| repo.get("path")).and_then(Value::as_str) {
        if run_windows_git(&["--version"], Path::new(first)).is_err() {
            return json!({
                "projectId": project_id,
                "distro": distro,
                "repos": [],
                "blockers": [{ "kind": "windows-git-missing" }],
            });
        }
    }
    let mut previews = Vec::new();
    for repo in &repos {
        let path = repo.get("path").and_then(Value::as_str).unwrap_or("");
        let authored = wsl_authored_worktree_paths(Path::new(path));
        if !authored.is_empty() {
            blockers.push(json!({ "kind": "wsl-authored-worktrees", "repoId": repo["id"], "paths": authored }));
        }
        previews.push(json!({
            "repoId": repo["id"],
            "path": path,
            "windowsAutocrlf": read_config(Path::new(path), &[]),
            "localAutocrlf": read_config(Path::new(path), &["--local"]),
        }));
    }
    json!({ "projectId": project_id, "distro": distro, "repos": previews, "blockers": blockers })
}

fn wsl_drive_project_preview(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let project_id = params
        .as_ref()
        .and_then(|value| value.get("projectId").or_else(|| value.get("id")))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(preview(ctx, project_id))
}

fn wsl_drive_project_convert(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or(Value::Null);
    let project_id = args.get("projectId").and_then(Value::as_str).unwrap_or("");
    let align_line_endings = args
        .get("alignLineEndings")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let preview = preview(ctx, project_id);
    if preview
        .get("blockers")
        .and_then(Value::as_array)
        .is_some_and(|blockers| !blockers.is_empty())
        || preview.get("distro").is_none_or(Value::is_null)
    {
        return Ok(json!({ "ok": false, "blockers": preview["blockers"] }));
    }
    let mut aligned = Vec::new();
    if align_line_endings {
        if let Some(repos) = preview.get("repos").and_then(Value::as_array) {
            for repo in repos {
                let path = repo.get("path").and_then(Value::as_str).unwrap_or("");
                // Opt-in write to the user's repo: only when Windows Git defaults to CRLF and the
                // repo has no local override. Never `core.checkStat`, which hides edits.
                let needs_alignment =
                    repo.get("windowsAutocrlf").and_then(Value::as_str) == Some("true")
                        && repo.get("localAutocrlf").is_none_or(Value::is_null);
                if needs_alignment
                    && run_windows_git(&["config", "--local", "core.autocrlf", "true"], Path::new(path))
                        .is_ok()
                {
                    aligned.push(repo["repoId"].clone());
                }
            }
        }
    }
    Ok(json!({
        "ok": true,
        "preference": { "kind": "wsl", "distro": preview["distro"], "git": "windows-host" },
        "alignedLineEndingRepoIds": aligned,
    }))
}

pub const ROUTES: Routes = &[
    ("wslDriveProject.preview", wsl_drive_project_preview),
    ("wslDriveProject.convert", wsl_drive_project_convert),
];
