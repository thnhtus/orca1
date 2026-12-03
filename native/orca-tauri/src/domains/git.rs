use super::api::{to_host_value, Ctx, Routes};
use super::fs::authorize_path;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

const MAX_STATUS_ENTRIES: usize = 5_000;
const MAX_DIFF_BYTES: usize = 10 * 1024 * 1024;

fn reject_remote_connection(connection_id: Option<&str>) -> Result<(), String> {
    if connection_id.is_some_and(|s| !s.trim().is_empty()) {
        return Err("remote SSH git is not migrated to Tauri host yet".to_string());
    }
    Ok(())
}

/// Validates a worktree-relative file path passed to Git: must be relative, contain no NUL bytes,
/// no `..` parent traversal, and no leading `-` option injection.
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
        if matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!("git path escapes worktree: {raw}"));
        }
    }
    Ok(trimmed.to_string())
}

fn literal_pathspec(relative_path: &str) -> String {
    format!(":(literal){relative_path}")
}

fn run_git(worktree: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(args)
        .output()
        .map_err(|error| format!("spawn git: {error}"))
}

fn run_git_ok(worktree: &Path, args: &[&str]) -> Result<Output, String> {
    let output = run_git(worktree, args)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("git exited with status {}", output.status)
        } else {
            stderr
        });
    }
    Ok(output)
}

fn run_git_with_stdin(worktree: &Path, args: &[&str], input: &[u8]) -> Result<Output, String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("spawn git: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input)
            .map_err(|error| format!("write git stdin: {error}"))?;
    }
    child
        .wait_with_output()
        .map_err(|error| format!("wait git: {error}"))
}

fn has_head_commit(worktree: &Path) -> bool {
    run_git(worktree, &["rev-parse", "--verify", "HEAD"])
        .map(|output| output.status.success())
        .unwrap_or(false)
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GitStatusEntry {
    path: String,
    status: &'static str,
    area: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    old_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict_kind: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GitUpstreamStatus {
    has_upstream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    upstream_name: Option<String>,
    ahead: u64,
    behind: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GitStatusResult {
    entries: Vec<GitStatusEntry>,
    conflict_operation: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    upstream_status: Option<GitUpstreamStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ignored_paths: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    did_hit_limit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_error: Option<String>,
}

fn map_xy_status(ch: u8) -> Option<&'static str> {
    match ch {
        b'M' => Some("modified"),
        b'A' => Some("added"),
        b'D' => Some("deleted"),
        b'R' => Some("renamed"),
        b'C' => Some("copied"),
        b'T' => Some("modified"),
        _ => None,
    }
}

fn map_conflict_kind(xy: &str) -> &'static str {
    match xy {
        "UU" => "both_modified",
        "AA" => "both_added",
        "DD" => "both_deleted",
        "AU" => "added_by_us",
        "UA" => "added_by_them",
        "DU" => "deleted_by_us",
        "UD" => "deleted_by_them",
        _ => "both_modified",
    }
}

fn parse_porcelain_v2_z(
    stdout: &[u8],
    conflict_operation: &'static str,
    include_ignored: bool,
) -> GitStatusResult {
    let records: Vec<String> = stdout
        .split(|&byte| byte == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8_lossy(slice).into_owned())
        .collect();

    let mut head: Option<String> = None;
    let mut branch: Option<String> = None;
    let mut upstream_name: Option<String> = None;
    let mut ahead: u64 = 0;
    let mut behind: u64 = 0;
    let mut entries = Vec::new();
    let mut ignored_paths = Vec::new();
    let mut status_length: usize = 0;
    let mut did_hit_limit = false;

    let mut push_entry = |entry: GitStatusEntry| {
        status_length += 1;
        if entries.len() < MAX_STATUS_ENTRIES {
            entries.push(entry);
        } else {
            did_hit_limit = true;
        }
    };

    let mut index = 0;
    while index < records.len() {
        let record = &records[index];
        if let Some(rest) = record.strip_prefix("# branch.oid ") {
            if rest != "(initial)" {
                head = Some(rest.to_string());
            }
        } else if let Some(rest) = record.strip_prefix("# branch.head ") {
            if rest != "(detached)" {
                branch = Some(rest.to_string());
            }
        } else if let Some(rest) = record.strip_prefix("# branch.upstream ") {
            upstream_name = Some(rest.to_string());
        } else if let Some(rest) = record.strip_prefix("# branch.ab ") {
            let mut parts = rest.split_whitespace();
            if let Some(a) = parts.next().and_then(|s| s.strip_prefix('+')) {
                ahead = a.parse::<u64>().unwrap_or(0);
            }
            if let Some(b) = parts.next().and_then(|s| s.strip_prefix('-')) {
                behind = b.parse::<u64>().unwrap_or(0);
            }
        } else if let Some(rest) = record.strip_prefix("1 ") {
            // `1 XY sub mH mI mW hH hI <path>` (8 fixed space-delimited fields before path).
            let mut parts = rest.splitn(8, ' ');
            let xy = parts.next().unwrap_or("..");
            let path = parts.nth(6).unwrap_or_default().to_string();
            let bytes = xy.as_bytes();
            if bytes.len() >= 2 && !path.is_empty() {
                if let Some(staged) = map_xy_status(bytes[0]) {
                    push_entry(GitStatusEntry {
                        path: path.clone(),
                        status: staged,
                        area: "staged",
                        old_path: None,
                        conflict_kind: None,
                    });
                }
                if let Some(unstaged) = map_xy_status(bytes[1]) {
                    push_entry(GitStatusEntry {
                        path,
                        status: unstaged,
                        area: "unstaged",
                        old_path: None,
                        conflict_kind: None,
                    });
                }
            }
        } else if let Some(rest) = record.strip_prefix("2 ") {
            // `2 XY sub mH mI mW hH hI Xscore <path>` followed by next NUL token `<origPath>`.
            let mut parts = rest.splitn(9, ' ');
            let xy = parts.next().unwrap_or("..");
            let path = parts.nth(7).unwrap_or_default().to_string();
            let orig_path = records.get(index + 1).cloned();
            if orig_path.is_some() {
                index += 1;
            }
            let bytes = xy.as_bytes();
            if bytes.len() >= 2 && !path.is_empty() {
                if let Some(staged) = map_xy_status(bytes[0]) {
                    push_entry(GitStatusEntry {
                        path: path.clone(),
                        status: staged,
                        area: "staged",
                        old_path: orig_path.clone(),
                        conflict_kind: None,
                    });
                }
                if let Some(unstaged) = map_xy_status(bytes[1]) {
                    push_entry(GitStatusEntry {
                        path,
                        status: unstaged,
                        area: "unstaged",
                        old_path: orig_path,
                        conflict_kind: None,
                    });
                }
            }
        } else if let Some(rest) = record.strip_prefix("u ") {
            // `u XY sub m1 m2 m3 mW h1 h2 h3 <path>` (10 fixed fields before path).
            let mut parts = rest.splitn(10, ' ');
            let xy = parts.next().unwrap_or("UU");
            let path = parts.nth(8).unwrap_or_default().to_string();
            if !path.is_empty() {
                push_entry(GitStatusEntry {
                    path,
                    status: "modified",
                    area: "unstaged",
                    old_path: None,
                    conflict_kind: Some(map_conflict_kind(xy)),
                });
            }
        } else if let Some(path) = record.strip_prefix("? ") {
            if !path.is_empty() {
                push_entry(GitStatusEntry {
                    path: path.to_string(),
                    status: "untracked",
                    area: "untracked",
                    old_path: None,
                    conflict_kind: None,
                });
            }
        } else if let Some(path) = record.strip_prefix("! ") {
            if include_ignored && !path.is_empty() {
                ignored_paths.push(path.to_string());
            }
        }
        index += 1;
    }

    let upstream_status = Some(GitUpstreamStatus {
        has_upstream: upstream_name.is_some(),
        upstream_name,
        ahead,
        behind,
    });

    GitStatusResult {
        entries,
        conflict_operation,
        head,
        branch,
        upstream_status,
        ignored_paths: include_ignored.then_some(ignored_paths),
        did_hit_limit: did_hit_limit.then_some(true),
        status_length: Some(status_length),
        read_error: None,
    }
}

fn read_git_status_for_worktree(worktree: &Path, include_ignored: bool) -> GitStatusResult {
    let conflict_operation = detect_conflict_operation(worktree);
    let mut args = vec![
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
    ];
    if include_ignored {
        args.push("--ignored=matching");
    }
    match run_git(worktree, &args) {
        Ok(output) if output.status.success() => {
            parse_porcelain_v2_z(&output.stdout, conflict_operation, include_ignored)
        }
        Ok(output) => GitStatusResult {
            entries: Vec::new(),
            conflict_operation,
            head: None,
            branch: None,
            upstream_status: None,
            ignored_paths: None,
            did_hit_limit: None,
            status_length: None,
            read_error: Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        },
        Err(error) => GitStatusResult {
            entries: Vec::new(),
            conflict_operation,
            head: None,
            branch: None,
            upstream_status: None,
            ignored_paths: None,
            did_hit_limit: None,
            status_length: None,
            read_error: Some(error),
        },
    }
}

enum BlobSide {
    Text(String),
    Binary,
    TooLarge,
    Missing,
}

fn classify_bytes(bytes: &[u8]) -> BlobSide {
    if bytes.len() > MAX_DIFF_BYTES {
        return BlobSide::TooLarge;
    }
    let sample = bytes.len().min(8_192);
    if bytes[..sample].contains(&0) {
        return BlobSide::Binary;
    }
    BlobSide::Text(String::from_utf8_lossy(bytes).into_owned())
}

fn read_git_object_side(worktree: &Path, spec: &str) -> BlobSide {
    let Ok(output) = run_git(worktree, &["show", spec]) else {
        return BlobSide::Missing;
    };
    if !output.status.success() {
        return BlobSide::Missing;
    }
    classify_bytes(&output.stdout)
}

fn read_worktree_file_side(worktree: &Path, relative_path: &str) -> BlobSide {
    let path = worktree.join(relative_path);
    let Ok(meta) = std::fs::metadata(&path) else {
        return BlobSide::Missing;
    };
    if meta.len() as usize > MAX_DIFF_BYTES {
        return BlobSide::TooLarge;
    }
    match std::fs::read(&path) {
        Ok(bytes) => classify_bytes(&bytes),
        Err(_) => BlobSide::Missing,
    }
}

fn build_diff_result(
    worktree: &Path,
    file_path: &str,
    old_path: Option<&str>,
    staged: bool,
    compare_against_head: bool,
) -> Value {
    let orig_rel = old_path.unwrap_or(file_path);
    let original_side = if staged || compare_against_head {
        read_git_object_side(worktree, &format!("HEAD:{orig_rel}"))
    } else {
        let index_side = read_git_object_side(worktree, &format!(":{orig_rel}"));
        if matches!(index_side, BlobSide::Missing) {
            read_git_object_side(worktree, &format!("HEAD:{orig_rel}"))
        } else {
            index_side
        }
    };
    let modified_side = if staged {
        read_git_object_side(worktree, &format!(":{file_path}"))
    } else {
        read_worktree_file_side(worktree, file_path)
    };

    let orig_too_large = matches!(original_side, BlobSide::TooLarge);
    let mod_too_large = matches!(modified_side, BlobSide::TooLarge);
    let orig_binary = matches!(original_side, BlobSide::Binary | BlobSide::TooLarge);
    let mod_binary = matches!(modified_side, BlobSide::Binary | BlobSide::TooLarge);
    let modified_deleted = matches!(modified_side, BlobSide::Missing);

    if orig_binary || mod_binary {
        let mut obj = serde_json::json!({
            "kind": "binary",
            "originalContent": "",
            "modifiedContent": "",
            "originalIsBinary": orig_binary,
            "modifiedIsBinary": mod_binary,
        });
        if orig_too_large || mod_too_large {
            obj["tooLarge"] = Value::Bool(true);
        }
        if modified_deleted {
            obj["modifiedDeleted"] = Value::Bool(true);
        }
        return obj;
    }

    let original_content = match original_side {
        BlobSide::Text(text) => text,
        _ => String::new(),
    };
    let modified_content = match modified_side {
        BlobSide::Text(text) => text,
        _ => String::new(),
    };

    serde_json::json!({
        "kind": "text",
        "originalContent": original_content,
        "modifiedContent": modified_content,
        "originalIsBinary": false,
        "modifiedIsBinary": false,
    })
}

fn stage_paths(worktree: &Path, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut stdin_bytes = Vec::new();
    for entry in paths {
        let valid = validate_git_relative_path(entry)?;
        stdin_bytes.extend_from_slice(literal_pathspec(&valid).as_bytes());
        stdin_bytes.push(0);
    }
    let output = run_git_with_stdin(
        worktree,
        &["add", "--pathspec-from-file=-", "--pathspec-file-nul"],
        &stdin_bytes,
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

fn unstage_paths(worktree: &Path, paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let validated: Vec<String> = paths
        .iter()
        .map(|entry| validate_git_relative_path(entry).map(|p| literal_pathspec(&p)))
        .collect::<Result<Vec<_>, _>>()?;
    let head_exists = has_head_commit(worktree);
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(worktree);
    if head_exists {
        cmd.args(["restore", "--staged", "--"]);
    } else {
        cmd.args(["rm", "--cached", "-q", "--"]);
    }
    for spec in &validated {
        cmd.arg(spec);
    }
    let output = cmd
        .output()
        .map_err(|error| format!("spawn git unstage: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(())
}

fn discard_single_path(worktree: &Path, raw_file_path: &str) -> Result<(), String> {
    let valid = validate_git_relative_path(raw_file_path)?;
    let spec = literal_pathspec(&valid);
    let tracked = run_git(worktree, &["ls-files", "--error-unmatch", "--", &spec])
        .map(|output| output.status.success())
        .unwrap_or(false);
    if tracked {
        run_git_ok(worktree, &["restore", "--worktree", "--", &spec])?;
    } else {
        run_git_ok(worktree, &["clean", "-ffdx", "--", &spec])?;
    }
    Ok(())
}

fn commit_worktree(worktree: &Path, message: &str) -> Result<Value, String> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::json!({
            "success": false,
            "error": "Commit message cannot be empty."
        }));
    }
    let output = run_git_with_stdin(worktree, &["commit", "-F", "-"], trimmed.as_bytes())?;
    if output.status.success() {
        Ok(serde_json::json!({ "success": true }))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let error = if !stderr.is_empty() { stderr } else { stdout };
        Ok(serde_json::json!({
            "success": false,
            "error": error
        }))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorktreePathArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    include_ignored: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffArgs {
    worktree_path: String,
    file_path: String,
    staged: bool,
    #[serde(default)]
    compare_against_head: Option<bool>,
    #[serde(default)]
    old_path: Option<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SingleFileArgs {
    worktree_path: String,
    file_path: String,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BulkFileArgs {
    worktree_path: String,
    file_paths: Vec<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitArgs {
    worktree_path: String,
    message: String,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckIgnoredArgs {
    worktree_path: String,
    paths: Vec<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.status requires params".to_string())?;
    let args: StatusArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git.status params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    to_host_value(read_git_status_for_worktree(
        &worktree,
        args.include_ignored.unwrap_or(false),
    ))
}

fn git_diff(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.diff requires params".to_string())?;
    let args: DiffArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git.diff params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let valid_path = validate_git_relative_path(&args.file_path)?;
    let valid_old = args
        .old_path
        .as_deref()
        .map(validate_git_relative_path)
        .transpose()?;
    Ok(build_diff_result(
        &worktree,
        &valid_path,
        valid_old.as_deref(),
        args.staged,
        args.compare_against_head.unwrap_or(false),
    ))
}

fn git_stage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.stage requires params".to_string())?;
    let args: SingleFileArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git.stage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    stage_paths(&worktree, &[args.file_path])?;
    Ok(Value::Null)
}

fn git_unstage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.unstage requires params".to_string())?;
    let args: SingleFileArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git.unstage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    unstage_paths(&worktree, &[args.file_path])?;
    Ok(Value::Null)
}

fn git_bulk_stage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.bulkStage requires params".to_string())?;
    let args: BulkFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.bulkStage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    stage_paths(&worktree, &args.file_paths)?;
    Ok(Value::Null)
}

fn git_bulk_unstage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.bulkUnstage requires params".to_string())?;
    let args: BulkFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.bulkUnstage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    unstage_paths(&worktree, &args.file_paths)?;
    Ok(Value::Null)
}

fn git_discard(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.discard requires params".to_string())?;
    let args: SingleFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.discard params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    discard_single_path(&worktree, &args.file_path)?;
    Ok(Value::Null)
}

fn git_commit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.commit requires params".to_string())?;
    let args: CommitArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.commit params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    commit_worktree(&worktree, &args.message)
}

fn git_abort_merge(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.abortMerge requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    run_git_ok(&worktree, &["merge", "--abort"])?;
    Ok(Value::Null)
}

fn git_abort_rebase(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.abortRebase requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    run_git_ok(&worktree, &["rebase", "--abort"])?;
    Ok(Value::Null)
}

fn git_conflict_operation(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.conflictOperation requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    to_host_value(detect_conflict_operation(&worktree))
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
    let mut stdin_bytes = Vec::new();
    for entry in &args.paths {
        let valid = validate_git_relative_path(entry)?;
        stdin_bytes.extend_from_slice(valid.as_bytes());
        stdin_bytes.push(0);
    }
    let output = run_git_with_stdin(&worktree, &["check-ignore", "-z", "--stdin"], &stdin_bytes)?;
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
    ("git.status", git_status),
    ("git.diff", git_diff),
    ("git.stage", git_stage),
    ("git.unstage", git_unstage),
    ("git.bulkStage", git_bulk_stage),
    ("git.bulkUnstage", git_bulk_unstage),
    ("git.discard", git_discard),
    ("git.commit", git_commit),
    ("git.abortMerge", git_abort_merge),
    ("git.abortRebase", git_abort_rebase),
    ("git.conflictOperation", git_conflict_operation),
    ("git.checkIgnored", git_check_ignored),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_git_relative_paths() {
        assert_eq!(
            validate_git_relative_path("src/main.rs").as_deref(),
            Ok("src/main.rs")
        );
        assert!(validate_git_relative_path("../escape").is_err());
        assert!(validate_git_relative_path("/etc/passwd").is_err());
        assert!(validate_git_relative_path("--exec=whoami").is_err());
        assert!(validate_git_relative_path("").is_err());
    }

    #[test]
    fn detects_conflict_operations_for_normal_and_worktree_gitdirs() {
        let base = std::env::temp_dir().join("orca-git-conflict-test");
        let _ = std::fs::remove_dir_all(&base);

        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        assert_eq!(detect_conflict_operation(&repo), "unknown");
        std::fs::write(repo.join(".git/MERGE_HEAD"), "deadbeef\n").unwrap();
        assert_eq!(detect_conflict_operation(&repo), "merge");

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

    #[test]
    fn parses_porcelain_v2_z_with_branch_dual_area_rename_and_conflicts() {
        let raw = b"# branch.oid abcdef1234\0\
            # branch.head main\0\
            # branch.upstream origin/main\0\
            # branch.ab +2 -1\0\
            1 MM N... 100644 100644 100644 111 222 src/app.ts\0\
            2 R. N... 100644 100644 100644 111 222 R100 new.ts\0old.ts\0\
            u UU N... 100644 100644 100644 100644 111 222 333 conflict.ts\0\
            ? untracked.txt\0";
        let result = parse_porcelain_v2_z(raw, "merge", false);
        assert_eq!(result.branch.as_deref(), Some("main"));
        assert_eq!(result.head.as_deref(), Some("abcdef1234"));
        let upstream = result.upstream_status.as_ref().unwrap();
        assert!(upstream.has_upstream);
        assert_eq!(upstream.ahead, 2);
        assert_eq!(upstream.behind, 1);
        assert_eq!(result.entries.len(), 5);
        assert_eq!(result.entries[0].area, "staged");
        assert_eq!(result.entries[1].area, "unstaged");
        assert_eq!(result.entries[2].status, "renamed");
        assert_eq!(result.entries[2].old_path.as_deref(), Some("old.ts"));
        assert_eq!(result.entries[3].conflict_kind, Some("both_modified"));
        assert_eq!(result.entries[4].area, "untracked");
    }

    #[test]
    fn real_git_repo_stage_diff_commit_and_discard_round_trip() {
        let repo = std::env::temp_dir().join("orca-git-roundtrip-test");
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(&repo).unwrap();

        run_git_ok(&repo, &["init"]).unwrap();
        run_git_ok(&repo, &["config", "user.name", "Orca Test"]).unwrap();
        run_git_ok(&repo, &["config", "user.email", "test@onorca.dev"]).unwrap();

        std::fs::write(repo.join("hello.txt"), "v1\n").unwrap();
        let s1 = read_git_status_for_worktree(&repo, false);
        assert_eq!(s1.entries.len(), 1);
        assert_eq!(s1.entries[0].area, "untracked");

        stage_paths(&repo, &["hello.txt".to_string()]).unwrap();
        let s2 = read_git_status_for_worktree(&repo, false);
        assert_eq!(s2.entries[0].area, "staged");
        assert_eq!(s2.entries[0].status, "added");

        let d_staged = build_diff_result(&repo, "hello.txt", None, true, false);
        assert_eq!(d_staged["kind"], "text");
        assert_eq!(d_staged["originalContent"], "");
        assert_eq!(d_staged["modifiedContent"], "v1\n");

        let committed = commit_worktree(&repo, "initial commit").unwrap();
        assert_eq!(committed["success"], true);
        assert!(read_git_status_for_worktree(&repo, false).entries.is_empty());

        std::fs::write(repo.join("hello.txt"), "v2\n").unwrap();
        let d_unstaged = build_diff_result(&repo, "hello.txt", None, false, false);
        assert_eq!(d_unstaged["originalContent"], "v1\n");
        assert_eq!(d_unstaged["modifiedContent"], "v2\n");

        discard_single_path(&repo, "hello.txt").unwrap();
        assert!(read_git_status_for_worktree(&repo, false).entries.is_empty());

        let _ = std::fs::remove_dir_all(&repo);
    }
}
