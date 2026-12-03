use super::api::{to_host_value, Ctx, Routes};
use super::fs::authorize_path;
use serde::Deserialize;
use serde_json::Value;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

fn reject_remote_connection(connection_id: Option<&str>) -> Result<(), String> {
    if connection_id.is_some_and(|s| !s.trim().is_empty()) {
        return Err("remote SSH git is not migrated to Tauri host yet".to_string());
    }
    Ok(())
}

/// Validates a worktree-relative file path passed to Git (`check-ignore`, etc.): must be relative,
/// contain no NUL bytes, no `..` parent traversal, and no leading `-` option injection.
fn validate_git_relative_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.contains('\0') {
        return Err("invalid git relative path".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(format!("invalid git relative path: {raw}"));
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return Err(format!("git path must be relative: {raw}"));
    }
    for component in path.components() {
        if matches!(component, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(format!("git path escapes worktree: {raw}"));
        }
    }
    Ok(trimmed.to_string())
}

/// Resolves the actual `.git` directory for both normal repositories and linked worktrees
/// (where `.git` is a file containing `gitdir: <path>`).
fn resolve_git_dir(worktree_path: &Path) -> Option<PathBuf> {
    let dot_git = worktree_path.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let contents = std::fs::read_to_string(&dot_git).ok()?;
    let target = contents.lines().next()?.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    let candidate = Path::new(target);
    Some(if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        worktree_path.join(candidate)
    })
}

fn detect_conflict_operation(worktree_path: &Path) -> &'static str {
    let Some(git_dir) = resolve_git_dir(worktree_path) else {
        return "unknown";
    };
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        "rebase"
    } else if git_dir.join("MERGE_HEAD").exists() {
        "merge"
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        "cherry-pick"
    } else if git_dir.join("REVERT_HEAD").exists() {
        "revert"
    } else {
        "unknown"
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorktreePathArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_conflict_operation(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.conflictOperation requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    to_host_value(detect_conflict_operation(&worktree))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckIgnoredArgs {
    worktree_path: String,
    paths: Vec<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_check_ignored(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.checkIgnored requires params".to_string())?;
    let args: CheckIgnoredArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    if args.paths.is_empty() {
        return to_host_value(Vec::<String>::new());
    }
    let validated: Vec<String> = args
        .paths
        .iter()
        .map(|entry| validate_git_relative_path(entry))
        .collect::<Result<Vec<_>, _>>()?;

    let mut child = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["check-ignore", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("spawn git check-ignore: {error}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        for entry in &validated {
            let _ = stdin.write_all(entry.as_bytes());
            let _ = stdin.write_all(&[0]);
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("wait git check-ignore: {error}"))?;
    // Exit code 0 = at least one ignored, 1 = none ignored, 128 = real git error.
    let code = output.status.code().unwrap_or(128);
    if code != 0 && code != 1 {
        return Err(format!(
            "git check-ignore failed ({code}): {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let ignored: Vec<String> = output
        .stdout
        .split(|&byte| byte == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8_lossy(slice).into_owned())
        .collect();
    to_host_value(ignored)
}

pub const ROUTES: Routes = &[
    ("git.conflictOperation", git_conflict_operation),
    ("git.checkIgnored", git_check_ignored),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_git_relative_paths() {
        assert_eq!(validate_git_relative_path("src/main.rs").as_deref(), Ok("src/main.rs"));
        assert!(validate_git_relative_path("../escape").is_err());
        assert!(validate_git_relative_path("/etc/passwd").is_err());
        assert!(validate_git_relative_path("--exec=whoami").is_err());
        assert!(validate_git_relative_path("").is_err());
    }

    #[test]
    fn detects_conflict_operations_for_normal_and_worktree_gitdirs() {
        let base = std::env::temp_dir().join("orca-git-conflict-test");
        let _ = std::fs::remove_dir_all(&base);

        // Normal repo with MERGE_HEAD
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        assert_eq!(detect_conflict_operation(&repo), "unknown");
        std::fs::write(repo.join(".git/MERGE_HEAD"), "deadbeef\n").unwrap();
        assert_eq!(detect_conflict_operation(&repo), "merge");

        // Linked worktree with rebase-merge
        let linked = base.join("linked");
        let real_gitdir = base.join("real-gitdir");
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::create_dir_all(real_gitdir.join("rebase-merge")).unwrap();
        std::fs::write(
            linked.join(".git"),
            format!("gitdir: {}\n", real_gitdir.display()),
        )
        .unwrap();
        assert_eq!(detect_conflict_operation(&linked), "rebase");

        let _ = std::fs::remove_dir_all(&base);
    }
}
