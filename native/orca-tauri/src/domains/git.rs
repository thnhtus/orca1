use super::api::{to_host_value, Ctx, Routes};
use super::fs::authorize_path;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, OnceLock};

const MAX_CANCELLED_GIT_TOKENS: usize = 256;

#[derive(Default)]
struct GitTrackingState {
    cancelled_token_order: VecDeque<String>,
    cancelled_tokens: HashSet<String>,
    upstream_ref_watches: HashMap<String, Value>,
}

static GIT_TRACKING: OnceLock<Mutex<GitTrackingState>> = OnceLock::new();

fn git_tracking() -> &'static Mutex<GitTrackingState> {
    GIT_TRACKING.get_or_init(|| Mutex::new(GitTrackingState::default()))
}

fn mark_token_cancelled(token: &str) {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut tracking) = git_tracking().lock() {
        if !tracking.cancelled_tokens.contains(trimmed) {
            if tracking.cancelled_token_order.len() >= MAX_CANCELLED_GIT_TOKENS {
                if let Some(evicted) = tracking.cancelled_token_order.pop_front() {
                    tracking.cancelled_tokens.remove(&evicted);
                }
            }
            tracking
                .cancelled_token_order
                .push_back(trimmed.to_string());
            tracking.cancelled_tokens.insert(trimmed.to_string());
        }
    }
}

fn consume_token_cancelled(token: Option<&str>) -> bool {
    let Some(trimmed) = token.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    git_tracking()
        .lock()
        .map(|mut tracking| tracking.cancelled_tokens.remove(trimmed))
        .unwrap_or(false)
}

const MAX_STATUS_ENTRIES: usize = 5_000;
const MAX_DIFF_BYTES: usize = 10 * 1024 * 1024;
const MAX_BLAME_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_HISTORY_LIMIT: usize = 50;
const MAX_HISTORY_LIMIT: usize = 200;
const MAX_REFS_LIST: usize = 500;
const EMPTY_TREE_OID: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn in_flight_mutations() -> &'static Mutex<HashMap<PathBuf, usize>> {
    static MAP: OnceLock<Mutex<HashMap<PathBuf, usize>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

struct MutationGuard {
    key: PathBuf,
}

impl MutationGuard {
    fn enter(worktree: &Path) -> Self {
        let key = std::fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf());
        if let Ok(mut map) = in_flight_mutations().lock() {
            *map.entry(key.clone()).or_insert(0) += 1;
        }
        Self { key }
    }
}

impl Drop for MutationGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = in_flight_mutations().lock() {
            if let Some(count) = map.get_mut(&self.key) {
                if *count <= 1 {
                    map.remove(&self.key);
                } else {
                    *count -= 1;
                }
            }
        }
    }
}

fn validate_git_ref_arg(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
        || trimmed.contains(char::is_whitespace)
    {
        return Err(format!("invalid git ref argument: {raw}"));
    }
    Ok(trimmed.to_string())
}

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

fn run_git_with_env(
    worktree: &Path,
    args: &[&str],
    envs: &[(&str, &str)],
) -> Result<Output, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(worktree).args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    crate::cancellation::run_command(&mut cmd, &crate::cancellation::current_token(), "git")
        .map_err(|error| error.replace("git failed to spawn: ", "spawn git: "))
}

fn run_git(worktree: &Path, args: &[&str]) -> Result<Output, String> {
    run_git_with_env(worktree, args, &[])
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
    #[serde(skip_serializing_if = "Option::is_none")]
    submodule_root: Option<String>,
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
                        submodule_root: None,
                    });
                }
                if let Some(unstaged) = map_xy_status(bytes[1]) {
                    push_entry(GitStatusEntry {
                        path,
                        status: unstaged,
                        area: "unstaged",
                        old_path: None,
                        conflict_kind: None,
                        submodule_root: None,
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
                        submodule_root: None,
                    });
                }
                if let Some(unstaged) = map_xy_status(bytes[1]) {
                    push_entry(GitStatusEntry {
                        path,
                        status: unstaged,
                        area: "unstaged",
                        old_path: orig_path,
                        conflict_kind: None,
                        submodule_root: None,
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
                    submodule_root: None,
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
                    submodule_root: None,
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

fn build_diff_from_sides(original_side: BlobSide, modified_side: BlobSide) -> Value {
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

    build_diff_from_sides(original_side, modified_side)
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
    let output = crate::cancellation::run_command(
        &mut cmd,
        &crate::cancellation::current_token(),
        "git unstage",
    )
    .map_err(|error| error.replace("git unstage failed to spawn: ", "spawn git unstage: "))?;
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
    let args: StatusArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.status params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    to_host_value(read_git_status_for_worktree(
        &worktree,
        args.include_ignored.unwrap_or(false),
    ))
}

fn git_diff(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.diff requires params".to_string())?;
    let args: DiffArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.diff params: {error}"))?;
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
    let args: SingleFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.stage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    stage_paths(&worktree, &[args.file_path])?;
    Ok(Value::Null)
}

fn git_unstage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.unstage requires params".to_string())?;
    let args: SingleFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.unstage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    unstage_paths(&worktree, &[args.file_path])?;
    Ok(Value::Null)
}

fn git_bulk_stage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.bulkStage requires params".to_string())?;
    let args: BulkFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.bulkStage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    stage_paths(&worktree, &args.file_paths)?;
    Ok(Value::Null)
}

fn git_bulk_unstage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.bulkUnstage requires params".to_string())?;
    let args: BulkFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.bulkUnstage params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    unstage_paths(&worktree, &args.file_paths)?;
    Ok(Value::Null)
}

fn git_discard(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.discard requires params".to_string())?;
    let args: SingleFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.discard params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    discard_single_path(&worktree, &args.file_path)?;
    Ok(Value::Null)
}

fn git_bulk_discard(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.bulkDiscard requires params".to_string())?;
    let args: BulkFileArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.bulkDiscard params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    for file_path in &args.file_paths {
        discard_single_path(&worktree, file_path)?;
    }
    Ok(Value::Null)
}

fn git_commit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.commit requires params".to_string())?;
    let args: CommitArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.commit params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    commit_worktree(&worktree, &args.message)
}

fn git_abort_merge(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.abortMerge requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    run_git_ok(&worktree, &["merge", "--abort"])?;
    Ok(Value::Null)
}

fn git_abort_rebase(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.abortRebase requires params".to_string())?;
    let args: WorktreePathArgs =
        serde_json::from_value(value).map_err(|error| format!("invalid git params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushTarget {
    remote_name: String,
    branch_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteOpArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    push_target: Option<PushTarget>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushArgs {
    worktree_path: String,
    #[serde(default)]
    publish: Option<bool>,
    #[serde(default)]
    force_with_lease: Option<bool>,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    push_target: Option<PushTarget>,
}

fn git_fetch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.fetch requires params".to_string())?;
    let args: RemoteOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.fetch params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    if let Some(target) = args.push_target {
        let remote = validate_git_ref_arg(&target.remote_name)?;
        let branch = validate_git_ref_arg(&target.branch_name)?;
        run_git_ok(&worktree, &["fetch", "--", &remote, &branch])?;
    } else {
        run_git_ok(&worktree, &["fetch", "--prune"])?;
    }
    Ok(Value::Null)
}

fn git_push(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.push requires params".to_string())?;
    let args: PushArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.push params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    let mut owned_args: Vec<String> = vec!["push".to_string()];
    if args.publish.unwrap_or(false) {
        owned_args.push("--set-upstream".to_string());
    }
    if args.force_with_lease.unwrap_or(false) {
        owned_args.push("--force-with-lease".to_string());
    }
    if let Some(target) = args.push_target {
        owned_args.push(validate_git_ref_arg(&target.remote_name)?);
        owned_args.push(validate_git_ref_arg(&target.branch_name)?);
    }
    let refs: Vec<&str> = owned_args.iter().map(String::as_str).collect();
    run_git_ok(&worktree, &refs)?;
    Ok(Value::Null)
}

fn git_pull(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.pull requires params".to_string())?;
    let args: RemoteOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.pull params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    if let Some(target) = args.push_target {
        let remote = validate_git_ref_arg(&target.remote_name)?;
        let branch = validate_git_ref_arg(&target.branch_name)?;
        run_git_ok(&worktree, &["pull", "--", &remote, &branch])?;
    } else {
        run_git_ok(&worktree, &["pull"])?;
    }
    Ok(Value::Null)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBranchArgs {
    worktree_path: String,
    name: String,
    start_point: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn create_branch_in_worktree(
    worktree: &Path,
    name: &str,
    start_point: &str,
) -> Result<Value, String> {
    let valid_name = validate_git_ref_arg(name)?;
    let valid_start = validate_git_ref_arg(start_point)?;
    let check = run_git(worktree, &["check-ref-format", "--branch", &valid_name])?;
    if !check.status.success() {
        return Ok(serde_json::json!({
            "outcome": "refused",
            "message": format!("Invalid branch name: {valid_name}")
        }));
    }
    let output = run_git(worktree, &["branch", "--", &valid_name, &valid_start])?;
    if output.status.success() {
        let commit_id = run_git(worktree, &["rev-parse", "--verify", &valid_name])
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        Ok(serde_json::json!({
            "outcome": "landed",
            "branch": valid_name,
            "commitId": commit_id,
        }))
    } else {
        Ok(serde_json::json!({
            "outcome": "refused",
            "message": String::from_utf8_lossy(&output.stderr).trim().to_string(),
        }))
    }
}

fn git_create_branch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.createBranch requires params".to_string())?;
    let args: CreateBranchArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.createBranch params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    create_branch_in_worktree(&worktree, &args.name, &args.start_point)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefsArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    query: Option<String>,
}

fn list_refs_in_worktree(worktree: &Path, query: Option<&str>) -> Result<Value, String> {
    let count_arg = format!("--count={MAX_REFS_LIST}");
    let output = run_git_ok(
        worktree,
        &[
            "for-each-ref",
            &count_arg,
            "--sort=-committerdate",
            "--format=%(refname)\x1f%(refname:short)\x1f%(objectname)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let filter = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let mut items = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut parts = line.split('\x1f');
        let full = parts.next().unwrap_or_default();
        let short = parts.next().unwrap_or_default();
        let oid = parts.next().unwrap_or_default();
        if full.is_empty() || short.is_empty() || full.ends_with("/HEAD") {
            continue;
        }
        if let Some(q) = filter.as_deref() {
            if !short.to_ascii_lowercase().contains(q) {
                continue;
            }
        }
        let category = if full.starts_with("refs/heads/") {
            "branches"
        } else if full.starts_with("refs/remotes/") {
            "remote branches"
        } else {
            "tags"
        };
        items.push(serde_json::json!({
            "id": full,
            "name": short,
            "revision": oid,
            "category": category,
        }));
    }
    Ok(Value::Array(items))
}

fn git_refs(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.refs requires params".to_string())?;
    let args: RefsArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.refs params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    list_refs_in_worktree(&worktree, args.query.as_deref())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    refs: Option<Value>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    skip: Option<usize>,
}

fn read_history_in_worktree(
    worktree: &Path,
    refs_value: Option<&Value>,
    limit: usize,
    skip: usize,
) -> Result<Value, String> {
    let mut cmd_args: Vec<String> = vec![
        "log".to_string(),
        format!("--max-count={}", limit + 1),
        format!("--skip={skip}"),
        "--format=%H\x1f%P\x1f%s\x1f%B\x1f%an\x1f%ae\x1f%at\x1e".to_string(),
    ];
    match refs_value {
        Some(Value::String(mode)) if mode == "all" => cmd_args.push("--all".to_string()),
        Some(Value::Array(list)) if !list.is_empty() => {
            for item in list {
                if let Some(r) = item.as_str() {
                    cmd_args.push(validate_git_ref_arg(r)?);
                }
            }
        }
        _ => cmd_args.push("HEAD".to_string()),
    }
    let arg_refs: Vec<&str> = cmd_args.iter().map(String::as_str).collect();
    let output = run_git(worktree, &arg_refs)?;
    if !output.status.success() {
        // Unborn HEAD has no commits yet; return an empty page rather than failing history UI.
        return Ok(serde_json::json!({
            "items": [],
            "hasIncomingChanges": false,
            "hasOutgoingChanges": false,
            "hasMore": false,
            "limit": limit,
            "skip": skip,
        }));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let mut items = Vec::new();
    for record in raw.split('\x1e') {
        let trimmed = record.trim_start_matches(['\n', '\r']);
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.split('\x1f');
        let id = fields.next().unwrap_or_default().trim().to_string();
        if id.is_empty() {
            continue;
        }
        let parents: Vec<String> = fields
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let subject = fields.next().unwrap_or_default().to_string();
        let message = fields.next().unwrap_or_default().trim_end().to_string();
        let author = fields.next().unwrap_or_default().to_string();
        let author_email = fields.next().unwrap_or_default().to_string();
        let timestamp_sec = fields
            .next()
            .unwrap_or_default()
            .trim()
            .parse::<i64>()
            .unwrap_or(0);
        let display_id = id.chars().take(7).collect::<String>();
        items.push(serde_json::json!({
            "id": id,
            "displayId": display_id,
            "parentIds": parents,
            "subject": subject,
            "message": message,
            "author": author,
            "authorEmail": author_email,
            "timestamp": timestamp_sec.saturating_mul(1_000),
        }));
    }
    let has_more = items.len() > limit;
    if has_more {
        items.truncate(limit);
    }
    Ok(serde_json::json!({
        "items": items,
        "hasIncomingChanges": false,
        "hasOutgoingChanges": false,
        "hasMore": has_more,
        "limit": limit,
        "skip": skip,
    }))
}

fn git_history(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.history requires params".to_string())?;
    let args: HistoryArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.history params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let limit = args
        .limit
        .unwrap_or(DEFAULT_HISTORY_LIMIT)
        .clamp(1, MAX_HISTORY_LIMIT);
    let skip = args.skip.unwrap_or(0);
    read_history_in_worktree(&worktree, args.refs.as_ref(), limit, skip)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlameArgs {
    worktree_path: String,
    file_path: String,
    #[serde(default)]
    known_head_oid: Option<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn read_blame_in_worktree(
    worktree: &Path,
    file_path: &str,
    known_head_oid: Option<&str>,
) -> Result<Value, String> {
    let valid_path = validate_git_relative_path(file_path)?;
    let Ok(head_out) = run_git(worktree, &["rev-parse", "--verify", "HEAD"]) else {
        return Ok(serde_json::json!({ "kind": "unavailable" }));
    };
    if !head_out.status.success() {
        return Ok(serde_json::json!({ "kind": "untracked" }));
    }
    let head_oid = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    if known_head_oid.is_some_and(|known| known == head_oid) {
        return Ok(serde_json::json!({ "kind": "unchanged" }));
    }
    let blob_out = run_git(worktree, &["show", &format!("HEAD:{valid_path}")])?;
    if !blob_out.status.success() {
        return Ok(serde_json::json!({ "kind": "untracked" }));
    }
    if blob_out.stdout.len() > MAX_BLAME_BYTES {
        return Ok(serde_json::json!({ "kind": "too-large" }));
    }
    let head_text = String::from_utf8_lossy(&blob_out.stdout).into_owned();
    // `git blame` takes a single file path after `--`, not a pathspec magic prefix.
    let blame_out = run_git(
        worktree,
        &["blame", "--porcelain", "HEAD", "--", &valid_path],
    )?;
    if !blame_out.status.success() {
        return Ok(serde_json::json!({ "kind": "unavailable" }));
    }

    let mut commits: Vec<Value> = Vec::new();
    let mut commit_idx_by_oid: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut ranges: Vec<usize> = Vec::new();
    let mut current_oid: Option<String> = None;
    let mut current_start_line: usize = 0;
    let mut current_line_count: usize = 0;
    let mut author = String::new();
    let mut author_email = String::new();
    let mut author_time: i64 = 0;
    let mut summary = String::new();

    for line in String::from_utf8_lossy(&blame_out.stdout).lines() {
        if line.starts_with('\t') {
            if let Some(oid) = current_oid.take() {
                let idx = *commit_idx_by_oid.entry(oid.clone()).or_insert_with(|| {
                    let next = commits.len();
                    commits.push(serde_json::json!({
                        "oid": oid,
                        "author": author,
                        "authorEmail": author_email,
                        "authorTime": author_time.saturating_mul(1_000),
                        "summary": summary,
                    }));
                    next
                });
                if current_line_count > 0 {
                    // Merge adjacent ranges pointing to the same commit.
                    let len = ranges.len();
                    if len >= 3
                        && ranges[len - 1] == idx
                        && ranges[len - 3] + ranges[len - 2] == current_start_line
                    {
                        ranges[len - 2] += current_line_count;
                    } else {
                        ranges.push(current_start_line);
                        ranges.push(current_line_count);
                        ranges.push(idx);
                    }
                }
            }
            continue;
        }
        if current_oid.is_none() {
            let mut parts = line.split_whitespace();
            if let (Some(oid), Some(_orig), Some(final_line)) =
                (parts.next(), parts.next(), parts.next())
            {
                if oid.len() == 40 && oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                    current_oid = Some(oid.to_string());
                    current_start_line = final_line.parse::<usize>().unwrap_or(1);
                    current_line_count = parts
                        .next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .unwrap_or(1);
                    author.clear();
                    author_email.clear();
                    author_time = 0;
                    summary.clear();
                }
            }
        } else if let Some(rest) = line.strip_prefix("author ") {
            author = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("author-mail ") {
            author_email = rest.trim_matches(['<', '>']).to_string();
        } else if let Some(rest) = line.strip_prefix("author-time ") {
            author_time = rest.trim().parse::<i64>().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("summary ") {
            summary = rest.to_string();
        }
    }

    Ok(serde_json::json!({
        "kind": "ready",
        "headOid": head_oid,
        "commits": commits,
        "ranges": ranges,
        "headText": head_text,
    }))
}

fn git_blame(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.blame requires params".to_string())?;
    let args: BlameArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.blame params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    read_blame_in_worktree(&worktree, &args.file_path, args.known_head_oid.as_deref())
}

fn parse_compare_entries(worktree: &Path, diff_args: &[&str]) -> Result<Vec<Value>, String> {
    let mut name_args = vec!["diff", "--name-status", "-z"];
    name_args.extend_from_slice(diff_args);
    let name_out = run_git_ok(worktree, &name_args)?;

    let mut num_args = vec!["diff", "--numstat", "-z"];
    num_args.extend_from_slice(diff_args);
    let num_out = run_git(worktree, &num_args)?;

    let mut stats_by_path: HashMap<String, (Option<u64>, Option<u64>)> = HashMap::new();
    if num_out.status.success() {
        let num_tokens: Vec<String> = num_out
            .stdout
            .split(|&b| b == 0)
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        let mut idx = 0;
        while idx < num_tokens.len() {
            let tok = &num_tokens[idx];
            if tok.is_empty() {
                idx += 1;
                continue;
            }
            let parts: Vec<&str> = tok.splitn(3, '\t').collect();
            if parts.len() == 3 {
                let added = parts[0].parse::<u64>().ok();
                let removed = parts[1].parse::<u64>().ok();
                let path_field = parts[2];
                if path_field.is_empty() {
                    // Rename/copy in `numstat -z`: `<added>\t<removed>\t\0<old>\0<new>\0`.
                    if let Some(new_path) = num_tokens.get(idx + 2) {
                        if !new_path.is_empty() {
                            stats_by_path.insert(new_path.clone(), (added, removed));
                        }
                    }
                    idx += 3;
                    continue;
                }
                stats_by_path.insert(path_field.to_string(), (added, removed));
            }
            idx += 1;
        }
    }

    let tokens: Vec<String> = name_out
        .stdout
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    let mut entries = Vec::new();
    let mut idx = 0;
    while idx < tokens.len() && entries.len() < MAX_STATUS_ENTRIES {
        let code = &tokens[idx];
        let first = code.as_bytes().first().copied().unwrap_or(b'M');
        match first {
            b'R' | b'C' => {
                let status = if first == b'R' { "renamed" } else { "copied" };
                if let (Some(old_path), Some(new_path)) = (tokens.get(idx + 1), tokens.get(idx + 2))
                {
                    let mut obj = serde_json::json!({
                        "path": new_path,
                        "status": status,
                        "oldPath": old_path,
                    });
                    if let Some((added, removed)) = stats_by_path.get(new_path) {
                        if let Some(a) = added {
                            obj["added"] = Value::Number((*a).into());
                        }
                        if let Some(r) = removed {
                            obj["removed"] = Value::Number((*r).into());
                        }
                    }
                    entries.push(obj);
                }
                idx += 3;
            }
            _ => {
                let status = match first {
                    b'A' => "added",
                    b'D' => "deleted",
                    _ => "modified",
                };
                if let Some(path) = tokens.get(idx + 1) {
                    let mut obj = serde_json::json!({
                        "path": path,
                        "status": status,
                    });
                    if let Some((added, removed)) = stats_by_path.get(path) {
                        if let Some(a) = added {
                            obj["added"] = Value::Number((*a).into());
                        }
                        if let Some(r) = removed {
                            obj["removed"] = Value::Number((*r).into());
                        }
                    }
                    entries.push(obj);
                }
                idx += 2;
            }
        }
    }
    Ok(entries)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchCompareArgs {
    worktree_path: String,
    base_ref: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn branch_compare_in_worktree(worktree: &Path, base_ref: &str) -> Result<Value, String> {
    let valid_base = validate_git_ref_arg(base_ref)?;
    let head_out = run_git(worktree, &["rev-parse", "--verify", "HEAD"])?;
    if !head_out.status.success() {
        return Ok(serde_json::json!({
            "summary": {
                "baseRef": valid_base,
                "baseOid": Value::Null,
                "compareRef": "HEAD",
                "headOid": Value::Null,
                "mergeBase": Value::Null,
                "changedFiles": 0,
                "status": "unborn-head",
            },
            "entries": [],
        }));
    }
    let head_oid = String::from_utf8_lossy(&head_out.stdout).trim().to_string();

    let base_out = run_git(
        worktree,
        &["rev-parse", "--verify", &format!("{valid_base}^{{commit}}")],
    )?;
    if !base_out.status.success() {
        return Ok(serde_json::json!({
            "summary": {
                "baseRef": valid_base,
                "baseOid": Value::Null,
                "compareRef": "HEAD",
                "headOid": head_oid,
                "mergeBase": Value::Null,
                "changedFiles": 0,
                "status": "invalid-base",
            },
            "entries": [],
        }));
    }
    let base_oid = String::from_utf8_lossy(&base_out.stdout).trim().to_string();

    let mb_out = run_git(worktree, &["merge-base", &base_oid, &head_oid])?;
    if !mb_out.status.success() {
        return Ok(serde_json::json!({
            "summary": {
                "baseRef": valid_base,
                "baseOid": base_oid,
                "compareRef": "HEAD",
                "headOid": head_oid,
                "mergeBase": Value::Null,
                "changedFiles": 0,
                "status": "no-merge-base",
            },
            "entries": [],
        }));
    }
    let merge_base = String::from_utf8_lossy(&mb_out.stdout).trim().to_string();

    let mut commits_ahead = 0_u64;
    let mut commits_behind = 0_u64;
    let ab_range = format!("{base_oid}...{head_oid}");
    if let Ok(ab_out) = run_git(
        worktree,
        &["rev-list", "--left-right", "--count", &ab_range],
    ) {
        if ab_out.status.success() {
            let text = String::from_utf8_lossy(&ab_out.stdout);
            let mut parts = text.split_whitespace();
            commits_behind = parts
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            commits_ahead = parts
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }

    let entries = parse_compare_entries(worktree, &[&merge_base, &head_oid])?;
    let changed_files = entries.len();
    Ok(serde_json::json!({
        "summary": {
            "baseRef": valid_base,
            "baseOid": base_oid,
            "compareRef": "HEAD",
            "headOid": head_oid,
            "mergeBase": merge_base,
            "changedFiles": changed_files,
            "commitsAhead": commits_ahead,
            "commitsBehind": commits_behind,
            "status": "ready",
        },
        "entries": entries,
    }))
}

fn git_branch_compare(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.branchCompare requires params".to_string())?;
    let args: BranchCompareArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.branchCompare params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    branch_compare_in_worktree(&worktree, &args.base_ref)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitCompareArgs {
    worktree_path: String,
    commit_id: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn commit_compare_in_worktree(worktree: &Path, commit_id: &str) -> Result<Value, String> {
    let valid_commit = validate_git_ref_arg(commit_id)?;
    let commit_out = run_git(
        worktree,
        &[
            "rev-parse",
            "--verify",
            &format!("{valid_commit}^{{commit}}"),
        ],
    )?;
    if !commit_out.status.success() {
        return Ok(serde_json::json!({
            "summary": {
                "commitOid": valid_commit,
                "parentOid": Value::Null,
                "compareRef": valid_commit,
                "baseRef": "",
                "changedFiles": 0,
                "status": "invalid-commit",
            },
            "entries": [],
        }));
    }
    let commit_oid = String::from_utf8_lossy(&commit_out.stdout)
        .trim()
        .to_string();
    let parent_out = run_git(
        worktree,
        &["rev-parse", "--verify", &format!("{commit_oid}^")],
    )?;
    let parent_oid = if parent_out.status.success() {
        Some(
            String::from_utf8_lossy(&parent_out.stdout)
                .trim()
                .to_string(),
        )
    } else {
        None
    };
    let base_ref = parent_oid.as_deref().unwrap_or(EMPTY_TREE_OID);
    let entries = parse_compare_entries(worktree, &[base_ref, &commit_oid])?;
    let changed_files = entries.len();
    Ok(serde_json::json!({
        "summary": {
            "commitOid": commit_oid,
            "parentOid": parent_oid,
            "compareRef": commit_oid,
            "baseRef": base_ref,
            "changedFiles": changed_files,
            "status": "ready",
        },
        "entries": entries,
    }))
}

fn git_commit_compare(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.commitCompare requires params".to_string())?;
    let args: CommitCompareArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.commitCompare params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    commit_compare_in_worktree(&worktree, &args.commit_id)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchDiffCompareMeta {
    head_oid: String,
    merge_base: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchDiffArgs {
    worktree_path: String,
    compare: BranchDiffCompareMeta,
    file_path: String,
    #[serde(default)]
    old_path: Option<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn branch_diff_in_worktree(
    worktree: &Path,
    merge_base: &str,
    head_oid: &str,
    file_path: &str,
    old_path: Option<&str>,
) -> Result<Value, String> {
    let valid_base = validate_git_ref_arg(merge_base)?;
    let valid_head = validate_git_ref_arg(head_oid)?;
    let valid_file = validate_git_relative_path(file_path)?;
    let valid_old = old_path.map(validate_git_relative_path).transpose()?;
    let orig_rel = valid_old.as_deref().unwrap_or(&valid_file);
    let original_side = read_git_object_side(worktree, &format!("{valid_base}:{orig_rel}"));
    let modified_side = read_git_object_side(worktree, &format!("{valid_head}:{valid_file}"));
    Ok(build_diff_from_sides(original_side, modified_side))
}

fn git_branch_diff(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.branchDiff requires params".to_string())?;
    let args: BranchDiffArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.branchDiff params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    branch_diff_in_worktree(
        &worktree,
        &args.compare.merge_base,
        &args.compare.head_oid,
        &args.file_path,
        args.old_path.as_deref(),
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitDiffArgs {
    worktree_path: String,
    commit_oid: String,
    #[serde(default)]
    parent_oid: Option<String>,
    file_path: String,
    #[serde(default)]
    old_path: Option<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn commit_diff_in_worktree(
    worktree: &Path,
    commit_oid: &str,
    parent_oid: Option<&str>,
    file_path: &str,
    old_path: Option<&str>,
) -> Result<Value, String> {
    let valid_commit = validate_git_ref_arg(commit_oid)?;
    let valid_parent = parent_oid
        .filter(|s| !s.trim().is_empty())
        .map(validate_git_ref_arg)
        .transpose()?;
    let valid_file = validate_git_relative_path(file_path)?;
    let valid_old = old_path.map(validate_git_relative_path).transpose()?;
    let orig_rel = valid_old.as_deref().unwrap_or(&valid_file);
    let original_side = match valid_parent {
        Some(parent) => read_git_object_side(worktree, &format!("{parent}:{orig_rel}")),
        None => BlobSide::Missing,
    };
    let modified_side = read_git_object_side(worktree, &format!("{valid_commit}:{valid_file}"));
    Ok(build_diff_from_sides(original_side, modified_side))
}

fn git_commit_diff(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.commitDiff requires params".to_string())?;
    let args: CommitDiffArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.commitDiff params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    commit_diff_in_worktree(
        &worktree,
        &args.commit_oid,
        args.parent_oid.as_deref(),
        &args.file_path,
        args.old_path.as_deref(),
    )
}

fn git_upstream_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.upstreamStatus requires params".to_string())?;
    let args: RemoteOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.upstreamStatus params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;

    let upstream_out = run_git(
        &worktree,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )?;
    if !upstream_out.status.success() {
        let mut obj = serde_json::json!({
            "hasUpstream": false,
            "ahead": 0,
            "behind": 0,
        });
        if args.push_target.is_some() {
            obj["hasConfiguredPushTarget"] = Value::Bool(true);
        }
        return Ok(obj);
    }

    let upstream_name = String::from_utf8_lossy(&upstream_out.stdout)
        .trim()
        .to_string();
    let upstream_oid = run_git(&worktree, &["rev-parse", "--verify", "@{u}"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let mut ahead = 0_u64;
    let mut behind = 0_u64;
    if let Ok(ab) = run_git(
        &worktree,
        &["rev-list", "--left-right", "--count", "HEAD...@{u}"],
    ) {
        if ab.status.success() {
            let text = String::from_utf8_lossy(&ab.stdout);
            let mut parts = text.split_whitespace();
            ahead = parts
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            behind = parts
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }

    let mut obj = serde_json::json!({
        "hasUpstream": true,
        "upstreamName": upstream_name,
        "ahead": ahead,
        "behind": behind,
    });
    if let Some(oid) = upstream_oid {
        obj["upstreamOid"] = Value::String(oid);
    }
    Ok(obj)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubmoduleStatusArgs {
    worktree_path: String,
    submodule_path: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_submodule_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.submoduleStatus requires params".to_string())?;
    let args: SubmoduleStatusArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.submoduleStatus params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let valid_sub = validate_git_relative_path(&args.submodule_path)?;
    let canon_worktree =
        std::fs::canonicalize(&worktree).map_err(|e| format!("canonicalize worktree: {e}"))?;
    let sub_dir = std::fs::canonicalize(canon_worktree.join(&valid_sub))
        .map_err(|e| format!("canonicalize submodule: {e}"))?;
    if !sub_dir.starts_with(&canon_worktree) || sub_dir == canon_worktree {
        return Err("submodule path escapes worktree".to_string());
    }
    let mut result = read_git_status_for_worktree(&sub_dir, false);
    for entry in &mut result.entries {
        entry.submodule_root = Some(valid_sub.clone());
    }
    to_host_value(result)
}

fn git_mutation_in_flight(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.mutationInFlight requires params".to_string())?;
    let args: WorktreePathArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.mutationInFlight params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let key = std::fs::canonicalize(&worktree).unwrap_or_else(|_| worktree.clone());
    let tracked = in_flight_mutations()
        .lock()
        .map(|map| map.get(&key).copied().unwrap_or(0) > 0)
        .unwrap_or(false);
    let index_locked =
        resolve_git_dir(&worktree).is_some_and(|dir| dir.join("index.lock").exists());
    Ok(serde_json::json!({ "inFlight": tracked || index_locked }))
}

fn parse_remote_web_base_url(remote_url: &str) -> Option<(String, &'static str)> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let stripped_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let (host, repo_path) = if let Some(rest) = stripped_git
        .strip_prefix("https://")
        .or_else(|| stripped_git.strip_prefix("http://"))
    {
        let (h, p) = rest.split_once('/')?;
        (h.rsplit('@').next().unwrap_or(h).to_string(), p.to_string())
    } else if let Some(rest) = stripped_git.strip_prefix("ssh://") {
        let (authority, p) = rest.split_once('/')?;
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let h = host_port.split(':').next().unwrap_or(host_port);
        (h.to_string(), p.to_string())
    } else if let Some((left, p)) = stripped_git.split_once(':') {
        if left.contains('/') {
            return None;
        }
        let h = left.rsplit('@').next().unwrap_or(left);
        (h.to_string(), p.to_string())
    } else {
        return None;
    };

    let clean_path = repo_path.trim_start_matches('/');
    if host.is_empty() || clean_path.is_empty() {
        return None;
    }
    let lower_host = host.to_ascii_lowercase();
    let provider = if lower_host.contains("gitlab") {
        "gitlab"
    } else if lower_host.contains("bitbucket") {
        "bitbucket"
    } else {
        "github"
    };
    Some((format!("https://{host}/{clean_path}"), provider))
}

fn encode_uri_path_segments(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    path.split('/')
        .map(|segment| {
            let mut out = String::with_capacity(segment.len());
            for &b in segment.as_bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push('%');
                    out.push(HEX[(b >> 4) as usize] as char);
                    out.push(HEX[(b & 0x0f) as usize] as char);
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn format_remote_file_url_from_remote(
    remote_url: &str,
    ref_name: &str,
    relative_path: &str,
    line: u64,
    end_line: Option<u64>,
) -> Option<String> {
    let (base, provider) = parse_remote_web_base_url(remote_url)?;
    let encoded_ref = encode_uri_path_segments(ref_name.trim());
    let encoded_path = encode_uri_path_segments(relative_path.trim_start_matches('/'));
    if encoded_ref.is_empty() || encoded_path.is_empty() {
        return None;
    }
    let start = line.max(1);
    let end = end_line.filter(|&e| e > start);
    let url = match provider {
        "gitlab" => match end {
            Some(e) => format!("{base}/-/blob/{encoded_ref}/{encoded_path}#L{start}-{e}"),
            None => format!("{base}/-/blob/{encoded_ref}/{encoded_path}#L{start}"),
        },
        "bitbucket" => match end {
            Some(e) => format!("{base}/src/{encoded_ref}/{encoded_path}#lines-{start}:{e}"),
            None => format!("{base}/src/{encoded_ref}/{encoded_path}#lines-{start}"),
        },
        _ => match end {
            Some(e) => format!("{base}/blob/{encoded_ref}/{encoded_path}#L{start}-L{e}"),
            None => format!("{base}/blob/{encoded_ref}/{encoded_path}#L{start}"),
        },
    };
    Some(url)
}

fn format_remote_commit_url_from_remote(remote_url: &str, sha: &str) -> Option<String> {
    let (base, provider) = parse_remote_web_base_url(remote_url)?;
    let clean_sha = sha.trim();
    if clean_sha.is_empty() {
        return None;
    }
    Some(match provider {
        "gitlab" => format!("{base}/-/commit/{clean_sha}"),
        "bitbucket" => format!("{base}/commits/{clean_sha}"),
        _ => format!("{base}/commit/{clean_sha}"),
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteFileUrlArgs {
    worktree_path: String,
    relative_path: String,
    line: u64,
    #[serde(default)]
    end_line: Option<u64>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_remote_file_url(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.remoteFileUrl requires params".to_string())?;
    let args: RemoteFileUrlArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.remoteFileUrl params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let valid_rel = validate_git_relative_path(&args.relative_path)?;
    let remote_out = run_git(&worktree, &["remote", "get-url", "origin"])?;
    if !remote_out.status.success() {
        return Ok(Value::Null);
    }
    let remote_url = String::from_utf8_lossy(&remote_out.stdout);
    let branch_out = run_git(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let mut ref_name = if branch_out.status.success() {
        String::from_utf8_lossy(&branch_out.stdout)
            .trim()
            .to_string()
    } else {
        String::new()
    };
    if ref_name.is_empty() || ref_name == "HEAD" {
        let oid_out = run_git(&worktree, &["rev-parse", "HEAD"])?;
        if oid_out.status.success() {
            ref_name = String::from_utf8_lossy(&oid_out.stdout).trim().to_string();
        }
    }
    Ok(format_remote_file_url_from_remote(
        &remote_url,
        &ref_name,
        &valid_rel,
        args.line,
        args.end_line,
    )
    .map(Value::String)
    .unwrap_or(Value::Null))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteCommitUrlArgs {
    worktree_path: String,
    sha: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_remote_commit_url(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.remoteCommitUrl requires params".to_string())?;
    let args: RemoteCommitUrlArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.remoteCommitUrl params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let valid_sha = validate_git_ref_arg(&args.sha)?;
    let remote_out = run_git(&worktree, &["remote", "get-url", "origin"])?;
    if !remote_out.status.success() {
        return Ok(Value::Null);
    }
    let remote_url = String::from_utf8_lossy(&remote_out.stdout);
    Ok(
        format_remote_commit_url_from_remote(&remote_url, &valid_sha)
            .map(Value::String)
            .unwrap_or(Value::Null),
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppendGitignoreArgs {
    worktree_path: String,
    folder_name: String,
}

fn append_gitignore_in_worktree(worktree: &Path, folder_name: &str) -> Result<bool, String> {
    let trimmed = folder_name.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains("..")
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(format!("invalid .gitignore entry: {folder_name}"));
    }
    let entry = format!("{trimmed}/");
    let gitignore_path = worktree.join(".gitignore");
    let existing = if gitignore_path.exists() {
        std::fs::read_to_string(&gitignore_path).map_err(|e| format!("read .gitignore: {e}"))?
    } else {
        String::new()
    };
    if existing
        .lines()
        .any(|line| matches!(line.trim(), l if l == entry || l == trimmed))
    {
        return Ok(false);
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str(&entry);
    updated.push('\n');
    std::fs::write(&gitignore_path, updated).map_err(|e| format!("write .gitignore: {e}"))?;
    Ok(true)
}

fn git_append_gitignore(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.appendGitignore requires params".to_string())?;
    let args: AppendGitignoreArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.appendGitignore params: {error}"))?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    Ok(Value::Bool(append_gitignore_in_worktree(
        &worktree,
        &args.folder_name,
    )?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveConflictArgs {
    worktree_path: String,
    file_path: String,
    resolution: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn resolve_conflict_in_worktree(
    worktree: &Path,
    file_path: &str,
    resolution: &str,
) -> Result<(), String> {
    let valid = validate_git_relative_path(file_path)?;
    let spec = literal_pathspec(&valid);
    match resolution {
        "mark_resolved" | "keep_file" => {
            run_git_ok(worktree, &["add", "--", &spec])?;
            Ok(())
        }
        "keep_deletion" => {
            run_git_ok(worktree, &["rm", "-f", "--", &spec])?;
            Ok(())
        }
        other => Err(format!("unsupported conflict resolution: {other}")),
    }
}

fn git_resolve_conflict(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.resolveConflict requires params".to_string())?;
    let args: ResolveConflictArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.resolveConflict params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    resolve_conflict_in_worktree(&worktree, &args.file_path, &args.resolution)?;
    Ok(Value::Null)
}

fn complete_merge_in_worktree(worktree: &Path) -> Result<Value, String> {
    if detect_conflict_operation(worktree) != "merge" {
        return Ok(serde_json::json!({
            "success": false,
            "error": "No merge in progress."
        }));
    }
    let output = run_git_with_env(
        worktree,
        &["commit", "--no-edit"],
        &[("GIT_EDITOR", "true")],
    )?;
    if output.status.success() {
        Ok(serde_json::json!({ "success": true }))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let error = if !stderr.is_empty() { stderr } else { stdout };
        Ok(serde_json::json!({
            "success": false,
            "error": error,
        }))
    }
}

fn git_complete_merge(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.completeMerge requires params".to_string())?;
    let args: WorktreePathArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.completeMerge params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    complete_merge_in_worktree(&worktree)
}

fn git_fast_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.fastForward requires params".to_string())?;
    let args: RemoteOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.fastForward params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    if let Some(target) = args.push_target {
        let remote = validate_git_ref_arg(&target.remote_name)?;
        let branch = validate_git_ref_arg(&target.branch_name)?;
        let upstream_ref = format!("{remote}/{branch}");
        run_git_ok(&worktree, &["merge", "--ff-only", &upstream_ref])?;
    } else {
        run_git_ok(&worktree, &["merge", "--ff-only", "@{u}"])?;
    }
    Ok(Value::Null)
}

fn read_rebase_auto_stash(worktree: &Path) -> Result<bool, String> {
    let out = run_git(worktree, &["config", "--bool", "rebase.autoStash"])?;
    Ok(out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "true")
}

fn git_rebase_auto_stash(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.rebaseAutoStash requires params".to_string())?;
    let args: WorktreePathArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.rebaseAutoStash params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    Ok(Value::Bool(read_rebase_auto_stash(&worktree)?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RebaseFromBaseArgs {
    worktree_path: String,
    base_ref: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_rebase_from_base(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.rebaseFromBase requires params".to_string())?;
    let args: RebaseFromBaseArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.rebaseFromBase params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    let valid_base = validate_git_ref_arg(&args.base_ref)?;
    let output = run_git(&worktree, &["rebase", "--", &valid_base])?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() {
        let autostash_conflict = combined.contains("Applying autostash resulted in conflicts");
        return Ok(if autostash_conflict {
            serde_json::json!({ "autostashConflict": true })
        } else {
            serde_json::json!({})
        });
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let msg = if stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    } else {
        stderr
    };
    Err(if msg.is_empty() {
        format!("git rebase failed ({})", output.status)
    } else {
        msg
    })
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RebaseStopToken {
    head: Option<String>,
    step: Option<String>,
    incarnation: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContinueRebaseArgs {
    worktree_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    expected: Option<RebaseStopToken>,
}

fn read_trimmed_opt(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_rebase_stop_state(worktree: &Path) -> Option<(RebaseStopToken, Option<String>)> {
    let git_dir = resolve_git_dir(worktree)?;
    let state_dir = if git_dir.join("rebase-merge").is_dir() {
        git_dir.join("rebase-merge")
    } else if git_dir.join("rebase-apply").is_dir() {
        git_dir.join("rebase-apply")
    } else {
        return None;
    };
    let head = run_git(worktree, &["rev-parse", "--verify", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let step = read_trimmed_opt(&state_dir.join("msgnum"))
        .or_else(|| read_trimmed_opt(&state_dir.join("next")));
    let onto = read_trimmed_opt(&state_dir.join("onto")).unwrap_or_default();
    let orig_head = read_trimmed_opt(&state_dir.join("orig-head")).unwrap_or_default();
    let incarnation = if onto.is_empty() && orig_head.is_empty() {
        None
    } else {
        Some(format!("{onto}:{orig_head}"))
    };
    let branch = read_trimmed_opt(&state_dir.join("head-name"))
        .map(|b| b.strip_prefix("refs/heads/").unwrap_or(&b).to_string())
        .filter(|b| b != "detached HEAD");
    Some((
        RebaseStopToken {
            head,
            step,
            incarnation,
        },
        branch,
    ))
}

fn git_continue_rebase(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.continueRebase requires params".to_string())?;
    let args: ContinueRebaseArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.continueRebase params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);

    let Some((current_stop, branch)) = read_rebase_stop_state(&worktree) else {
        return Ok(serde_json::json!({ "outcome": "not_rebasing" }));
    };

    if args.action.as_deref() == Some("inspect") {
        let has_staged = run_git(&worktree, &["diff", "--cached", "--quiet"])
            .map(|o| o.status.code() == Some(1))
            .unwrap_or(false);
        return Ok(serde_json::json!({
            "outcome": "inspected",
            "stop": current_stop,
            "hasStagedChanges": has_staged,
            "branch": branch,
        }));
    }

    if let Some(expected) = args.expected.as_ref() {
        if expected != &current_stop {
            return Ok(serde_json::json!({
                "outcome": "stale",
                "stop": current_stop,
                "branch": branch,
            }));
        }
    }

    let output = run_git_with_env(
        &worktree,
        &["rebase", "--continue"],
        &[("GIT_EDITOR", "true")],
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let message = match (stderr.is_empty(), stdout.is_empty()) {
        (false, false) => format!("{stdout}\n{stderr}"),
        (false, true) => stderr.clone(),
        (true, false) => stdout.clone(),
        (true, true) => String::new(),
    };

    if output.status.success() {
        let outcome = if message.contains("Applying autostash resulted in conflicts") {
            "completed_autostash_conflict"
        } else {
            "completed"
        };
        return Ok(serde_json::json!({
            "outcome": outcome,
            "message": message,
            "branch": branch,
        }));
    }

    let next_state = read_rebase_stop_state(&worktree);
    let has_unmerged = run_git(&worktree, &["ls-files", "-u"])
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false);
    let lower_msg = message.to_ascii_lowercase();
    let outcome = if has_unmerged {
        "conflicted"
    } else if lower_msg.contains("nothing to commit")
        || lower_msg.contains("previous cherry-pick is now empty")
        || lower_msg.contains("no changes")
    {
        "empty"
    } else if next_state.is_some() {
        "stopped"
    } else {
        "failed"
    };

    let mut obj = serde_json::json!({
        "outcome": outcome,
        "message": message,
        "branch": branch,
    });
    if let Some((next_stop, _)) = next_state {
        obj["stop"] = serde_json::to_value(next_stop).unwrap_or(Value::Null);
    }
    Ok(obj)
}

fn run_sequencer_action(
    worktree: &Path,
    expected_op: &str,
    args: &[&str],
) -> Result<Value, String> {
    let output = run_git_with_env(worktree, args, &[("GIT_EDITOR", "true")])?;
    if output.status.success() {
        let commit_id = run_git(worktree, &["rev-parse", "--verify", "HEAD"])
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
        return Ok(serde_json::json!({
            "outcome": "landed",
            "commitId": commit_id,
        }));
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let message = if !stderr.is_empty() { stderr } else { stdout };
    let lower = message.to_ascii_lowercase();
    let outcome = if detect_conflict_operation(worktree) == expected_op {
        "conflicted"
    } else if lower.contains("nothing to commit")
        || lower.contains("previous cherry-pick is now empty")
    {
        "empty"
    } else {
        "refused"
    };
    Ok(serde_json::json!({
        "outcome": outcome,
        "message": message,
    }))
}

fn git_cherry_pick(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.cherryPick requires params".to_string())?;
    let args: CommitCompareArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.cherryPick params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    let valid_commit = validate_git_ref_arg(&args.commit_id)?;
    run_sequencer_action(&worktree, "cherry-pick", &["cherry-pick", &valid_commit])
}

fn git_revert(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.revert requires params".to_string())?;
    let args: CommitCompareArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.revert params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    let valid_commit = validate_git_ref_arg(&args.commit_id)?;
    run_sequencer_action(&worktree, "revert", &["revert", "--no-edit", &valid_commit])
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SequencerOpArgs {
    worktree_path: String,
    operation: String,
    #[serde(default)]
    connection_id: Option<String>,
}

fn git_sequencer_abort(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.sequencerAbort requires params".to_string())?;
    let args: SequencerOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.sequencerAbort params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    match args.operation.as_str() {
        "cherry-pick" => {
            run_git_ok(&worktree, &["cherry-pick", "--abort"])?;
        }
        "revert" => {
            run_git_ok(&worktree, &["revert", "--abort"])?;
        }
        other => return Err(format!("unsupported sequencer operation: {other}")),
    }
    Ok(Value::Null)
}

fn git_sequencer_continue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "git.sequencerContinue requires params".to_string())?;
    let args: SequencerOpArgs = serde_json::from_value(value)
        .map_err(|error| format!("invalid git.sequencerContinue params: {error}"))?;
    reject_remote_connection(args.connection_id.as_deref())?;
    let (worktree, _) = authorize_path(ctx.app, &args.worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);
    match args.operation.as_str() {
        "cherry-pick" => {
            run_sequencer_action(&worktree, "cherry-pick", &["cherry-pick", "--continue"])
        }
        "revert" => run_sequencer_action(&worktree, "revert", &["revert", "--continue"]),
        other => Err(format!("unsupported sequencer operation: {other}")),
    }
}

fn git_cancel_status(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(token) = params
        .as_ref()
        .and_then(|v| v.get("requestToken"))
        .and_then(Value::as_str)
    {
        mark_token_cancelled(token);
    }
    Ok(Value::Null)
}

fn git_set_status_upstream_ref_watch(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    let worktree_id = params
        .get("worktreeId")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !worktree_id.is_empty() {
        if let Some(worktree_path) = params.get("worktreePath").and_then(Value::as_str) {
            if params
                .get("connectionId")
                .and_then(Value::as_str)
                .is_none_or(|c| c.trim().is_empty())
            {
                let _ = authorize_path(ctx.app, worktree_path);
            }
        }
        if let Ok(mut tracking) = git_tracking().lock() {
            tracking
                .upstream_ref_watches
                .insert(worktree_id.to_string(), params);
        }
    }
    Ok(Value::Null)
}

fn resolve_main_checkout_dir(worktree: &Path) -> Option<PathBuf> {
    let output = run_git(
        worktree,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    let common = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let main_dir = if common.file_name().is_some_and(|n| n == ".git") {
        common.parent()?.to_path_buf()
    } else {
        common
    };
    let worktree_canon = std::fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf());
    let main_canon = std::fs::canonicalize(&main_dir).unwrap_or(main_dir);
    if main_canon == worktree_canon {
        None
    } else {
        Some(main_canon)
    }
}

fn is_noisy_ignored_cache(rel: &str) -> bool {
    let trimmed = rel.trim_end_matches('/');
    trimmed == ".git"
        || trimmed.starts_with(".git/")
        || trimmed == "node_modules"
        || trimmed.contains("/node_modules/")
        || trimmed.ends_with("/node_modules")
        || matches!(
            trimmed,
            "target" | "dist" | "build" | ".next" | ".nuxt" | "__pycache__"
        )
}

fn collect_at_risk_local_files(worktree: &Path) -> Result<Value, String> {
    let output = run_git_ok(
        worktree,
        &[
            "status",
            "--ignored=matching",
            "-z",
            "--untracked-files=all",
        ],
    )?;
    let main_checkout = resolve_main_checkout_dir(worktree);
    let mut env_paths = Vec::new();
    let mut other_paths = Vec::new();

    for chunk in output.stdout.split(|&b| b == 0) {
        if chunk.len() < 4 || !chunk.starts_with(b"!! ") {
            continue;
        }
        let rel = String::from_utf8_lossy(&chunk[3..]).to_string();
        if rel.is_empty() || is_noisy_ignored_cache(&rel) {
            continue;
        }
        if let Some(main_dir) = &main_checkout {
            let trimmed = rel.trim_end_matches('/');
            if main_dir.join(trimmed).exists() {
                continue;
            }
        }
        let file_name = Path::new(rel.trim_end_matches('/'))
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if file_name.starts_with(".env") {
            env_paths.push(rel);
        } else {
            other_paths.push(rel);
        }
    }

    env_paths.sort();
    other_paths.sort();
    let mut all_paths = env_paths;
    all_paths.extend(other_paths);
    let total = all_paths.len();
    let sample_paths: Vec<String> = all_paths.iter().take(5).cloned().collect();
    let capped_paths: Vec<String> = all_paths.into_iter().take(200).collect();

    Ok(json!({
        "count": total,
        "samplePaths": sample_paths,
        "paths": capped_paths,
        "complete": true,
    }))
}

fn git_at_risk_local_files(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "git.atRiskLocalFiles requires params".to_string())?;
    reject_remote_connection(params.get("connectionId").and_then(Value::as_str))?;
    if consume_token_cancelled(params.get("requestToken").and_then(Value::as_str)) {
        return Ok(json!({
            "count": 0,
            "samplePaths": [],
            "paths": [],
            "complete": false,
        }));
    }
    let worktree_path = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "git.atRiskLocalFiles requires worktreePath".to_string())?;
    let (worktree, _) = authorize_path(ctx.app, worktree_path)?;
    collect_at_risk_local_files(&worktree)
}

fn git_cancel_at_risk_local_files(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(token) = params
        .as_ref()
        .and_then(|v| v.get("requestToken"))
        .and_then(Value::as_str)
    {
        mark_token_cancelled(token);
    }
    Ok(Value::Null)
}

fn count_dir_entries_capped(dir: &Path, limit: usize) -> usize {
    let mut count = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(current) else {
            continue;
        };
        for entry in entries.flatten() {
            count += 1;
            if count >= limit {
                return count;
            }
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                stack.push(entry.path());
            }
        }
    }
    count
}

fn collect_huge_folders_to_ignore(worktree: &Path) -> Result<Vec<String>, String> {
    const KNOWN_HUGE: &[&str] = &[
        "node_modules",
        "target",
        "dist",
        "build",
        ".next",
        ".nuxt",
        "vendor",
        "venv",
        ".venv",
        "__pycache__",
    ];
    const HUGE_ENTRY_THRESHOLD: usize = 500;

    let output = run_git_ok(
        worktree,
        &["status", "--porcelain=v1", "--untracked-files=normal", "-z"],
    )?;
    let mut folders = Vec::new();
    for chunk in output.stdout.split(|&b| b == 0) {
        if chunk.len() < 4 || !chunk.starts_with(b"?? ") {
            continue;
        }
        let rel = String::from_utf8_lossy(&chunk[3..]).to_string();
        if !rel.ends_with('/') {
            continue;
        }
        let trimmed = rel.trim_end_matches('/');
        let name = Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if KNOWN_HUGE.contains(&name)
            || count_dir_entries_capped(&worktree.join(trimmed), HUGE_ENTRY_THRESHOLD)
                >= HUGE_ENTRY_THRESHOLD
        {
            folders.push(trimmed.to_string());
        }
    }
    folders.sort();
    folders.dedup();
    Ok(folders)
}

fn git_find_huge_folders_to_ignore(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let worktree_path = params
        .as_ref()
        .and_then(|v| v.get("worktreePath"))
        .and_then(Value::as_str)
        .ok_or_else(|| "git.findHugeFoldersToIgnore requires worktreePath".to_string())?;
    let (worktree, _) = authorize_path(ctx.app, worktree_path)?;
    to_host_value(collect_huge_folders_to_ignore(&worktree)?)
}

fn parse_github_owner_repo(remote_url: &str) -> Option<String> {
    let trimmed = remote_url.trim().trim_start_matches("git+");
    let rest = if let Some(s) = trimmed.strip_prefix("github:") {
        s
    } else if let Some(idx) = trimmed.find("://") {
        let after = &trimmed[idx + 3..];
        let (host, path) = after.split_once('/')?;
        let host_only = host.rsplit('@').next().unwrap_or(host).to_ascii_lowercase();
        if host_only != "github.com" && host_only != "ssh.github.com" {
            return None;
        }
        path
    } else if let Some((left, right)) = trimmed.split_once(':') {
        let host = left.rsplit('@').next().unwrap_or(left).to_ascii_lowercase();
        if host != "github.com" && host != "ssh.github.com" {
            return None;
        }
        right
    } else {
        return None;
    };
    let clean = rest
        .trim_matches('/')
        .strip_suffix(".git")
        .unwrap_or(rest.trim_matches('/'));
    let mut parts = clean.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    Some(format!(
        "{}/{}",
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase()
    ))
}

fn parse_remote_symref_head(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(after) = trimmed.strip_prefix("ref: refs/heads/") {
            if let Some(branch) = after
                .strip_suffix("\tHEAD")
                .or_else(|| after.strip_suffix(" HEAD"))
            {
                let b = branch.trim();
                if !b.is_empty() {
                    return Some(b.to_string());
                }
            }
        }
    }
    None
}

fn resolve_remote_default_branch(worktree: &Path, remote: &str) -> Option<String> {
    if let Ok(output) = run_git(worktree, &["ls-remote", "--symref", remote, "HEAD"]) {
        if output.status.success() {
            if let Some(branch) = parse_remote_symref_head(&String::from_utf8_lossy(&output.stdout))
            {
                return Some(branch);
            }
        }
    }
    for fallback in ["main", "master"] {
        let ref_spec = format!("refs/remotes/{remote}/{fallback}^{{commit}}");
        if run_git(worktree, &["rev-parse", "--verify", &ref_spec])
            .is_ok_and(|o| o.status.success())
        {
            return Some(fallback.to_string());
        }
    }
    None
}

fn git_sync_fork(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "git.syncFork requires params".to_string())?;
    reject_remote_connection(params.get("connectionId").and_then(Value::as_str))?;
    let worktree_path = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "git.syncFork requires worktreePath".to_string())?;
    let expected = params
        .get("expectedUpstream")
        .and_then(Value::as_object)
        .ok_or_else(|| "git.syncFork requires expectedUpstream".to_string())?;
    let expected_owner = expected
        .get("owner")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Invalid expected upstream owner".to_string())?;
    let expected_repo = expected
        .get("repo")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Invalid expected upstream repo".to_string())?;

    let (worktree, _) = authorize_path(ctx.app, worktree_path)?;
    let _guard = MutationGuard::enter(&worktree);

    let origin_remote = "origin";
    let upstream_remote = "upstream";
    let remotes_out = run_git_ok(&worktree, &["remote"])?;
    let remotes: HashSet<String> = String::from_utf8_lossy(&remotes_out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !remotes.contains(origin_remote) {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-origin",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "ahead": 0,
            "behind": 0,
        }));
    }
    if !remotes.contains(upstream_remote) {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-upstream",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "ahead": 0,
            "behind": 0,
        }));
    }

    let upstream_url = run_git(&worktree, &["remote", "get-url", upstream_remote])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let expected_slug = format!(
        "{}/{}",
        expected_owner.to_ascii_lowercase(),
        expected_repo.to_ascii_lowercase()
    );
    if parse_github_owner_repo(&upstream_url).as_deref() != Some(expected_slug.as_str()) {
        return Ok(json!({
            "status": "blocked",
            "reason": "upstream-mismatch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "ahead": 0,
            "behind": 0,
        }));
    }

    let Some(branch_name) = resolve_remote_default_branch(&worktree, upstream_remote) else {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-upstream-default-branch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "ahead": 0,
            "behind": 0,
        }));
    };
    let head_ref_fmt = format!("refs/heads/{branch_name}");
    run_git_ok(&worktree, &["check-ref-format", &head_ref_fmt])?;

    let upstream_refspec =
        format!("+refs/heads/{branch_name}:refs/remotes/{upstream_remote}/{branch_name}");
    if !run_git(
        &worktree,
        &[
            "fetch",
            "--no-tags",
            "--prune",
            upstream_remote,
            &upstream_refspec,
        ],
    )
    .is_ok_and(|o| o.status.success())
    {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-upstream-default-branch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": 0,
            "behind": 0,
        }));
    }
    let origin_refspec =
        format!("+refs/heads/{branch_name}:refs/remotes/{origin_remote}/{branch_name}");
    if !run_git(
        &worktree,
        &[
            "fetch",
            "--no-tags",
            "--prune",
            origin_remote,
            &origin_refspec,
        ],
    )
    .is_ok_and(|o| o.status.success())
    {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-origin-branch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": 0,
            "behind": 0,
        }));
    }

    let upstream_commit = format!("refs/remotes/{upstream_remote}/{branch_name}^{{commit}}");
    let origin_commit = format!("refs/remotes/{origin_remote}/{branch_name}^{{commit}}");
    let Ok(up_out) = run_git_ok(&worktree, &["rev-parse", "--verify", &upstream_commit]) else {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-upstream-default-branch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": 0,
            "behind": 0,
        }));
    };
    let Ok(orig_out) = run_git_ok(&worktree, &["rev-parse", "--verify", &origin_commit]) else {
        return Ok(json!({
            "status": "blocked",
            "reason": "missing-origin-branch",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": 0,
            "behind": 0,
        }));
    };
    let upstream_oid = String::from_utf8_lossy(&up_out.stdout).trim().to_string();
    let origin_oid = String::from_utf8_lossy(&orig_out.stdout).trim().to_string();

    let (ahead, behind) = if origin_oid == upstream_oid {
        (0u64, 0u64)
    } else {
        let range = format!("{origin_oid}...{upstream_oid}");
        let rev_out = run_git_ok(&worktree, &["rev-list", "--left-right", "--count", &range])?;
        let text = String::from_utf8_lossy(&rev_out.stdout);
        let mut nums = text.split_whitespace();
        let a = nums.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let b = nums.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        (a, b)
    };

    let is_anc = run_git(
        &worktree,
        &["merge-base", "--is-ancestor", &origin_oid, &upstream_oid],
    )
    .is_ok_and(|o| o.status.success());

    if ahead > 0 || !is_anc {
        return Ok(json!({
            "status": "blocked",
            "reason": "diverged",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": ahead,
            "behind": behind,
        }));
    }
    if behind == 0 {
        return Ok(json!({
            "status": "up-to-date",
            "originRemote": origin_remote,
            "upstreamRemote": upstream_remote,
            "branchName": branch_name,
            "ahead": 0,
            "behind": 0,
        }));
    }

    let push_spec = format!("{upstream_oid}:refs/heads/{branch_name}");
    run_git_ok(&worktree, &["push", origin_remote, &push_spec])?;
    let _ = run_git(
        &worktree,
        &[
            "fetch",
            "--no-tags",
            "--prune",
            origin_remote,
            &origin_refspec,
        ],
    );
    Ok(json!({
        "status": "synced",
        "originRemote": origin_remote,
        "upstreamRemote": upstream_remote,
        "branchName": branch_name,
        "ahead": ahead,
        "behind": behind,
    }))
}

fn find_agent_binary(agent_id: &str) -> Option<(&'static str, &'static str, Vec<&'static str>)> {
    let candidates: &[(&str, &str, &str)] = &[
        ("claude", "Claude Code", "claude"),
        ("codex", "Codex", "codex"),
        ("cursor", "Cursor", "cursor-agent"),
        ("opencode", "OpenCode", "opencode"),
        ("gemini", "Gemini CLI", "gemini"),
    ];
    let (_, label, bin) = candidates.iter().find(|(id, _, _)| *id == agent_id)?;
    let args = match agent_id {
        "claude" => vec!["-p"],
        "codex" => vec!["exec"],
        _ => vec![],
    };
    Some((label, bin, args))
}

fn git_discover_commit_message_models(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "git.discoverCommitMessageModels requires params".to_string())?;
    if params
        .get("connectionId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Ok(json!({
            "success": false,
            "error": "Remote commit message model discovery is not migrated to Tauri yet.",
        }));
    }
    let agent_id = params
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("claude");
    let (default_model_id, label) = match agent_id {
        "claude" => ("claude-sonnet-4-5", "Claude Sonnet 4.5"),
        "codex" => ("gpt-5-codex", "GPT-5 Codex"),
        "cursor" => ("auto", "Auto"),
        _ => ("default", "Default"),
    };
    Ok(json!({
        "success": true,
        "capability": {
            "agentId": agent_id,
            "models": [{ "id": default_model_id, "label": label, "isDefault": true }],
            "defaultModelId": default_model_id,
            "supportsThinkingLevel": false,
        },
        "models": [{ "id": default_model_id, "label": label, "isDefault": true }],
        "defaultModelId": default_model_id,
        "catalogOrigin": "spec",
    }))
}

fn run_cli_text_generation(
    binary: &str,
    args: &[&str],
    worktree: &Path,
    prompt: &str,
) -> Result<String, String> {
    let mut child = Command::new(binary)
        .current_dir(worktree)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("spawn {binary}: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .map_err(|error| format!("write prompt to {binary}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("wait for {binary}: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("{binary} exited with {}", output.status)
        } else {
            stderr
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Err(format!("{binary} returned empty output"));
    }
    Ok(stdout)
}

fn git_generate_commit_message(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "git.generateCommitMessage requires params".to_string())?;
    reject_remote_connection(params.get("connectionId").and_then(Value::as_str))?;
    let worktree_path = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "git.generateCommitMessage requires worktreePath".to_string())?;
    let cancel_key = format!("commit:{worktree_path}");
    if consume_token_cancelled(Some(&cancel_key)) {
        return Ok(json!({
            "success": false,
            "canceled": true,
            "error": "Generation was canceled.",
        }));
    }
    let (worktree, _) = authorize_path(ctx.app, worktree_path)?;
    let diff_out = run_git_ok(&worktree, &["diff", "--cached"])?;
    let diff = String::from_utf8_lossy(&diff_out.stdout);
    if diff.trim().is_empty() {
        return Ok(json!({
            "success": false,
            "error": "No staged changes to summarize.",
            "errorCode": "noStagedChanges",
        }));
    }
    let agent_id = params
        .get("sourceControlAiResolvedParams")
        .and_then(|v| v.get("agentId"))
        .and_then(Value::as_str)
        .unwrap_or("claude");
    let Some((label, bin, args)) = find_agent_binary(agent_id) else {
        return Ok(json!({
            "success": false,
            "error": "Choose a supported Source Control AI agent in Settings.",
            "errorCode": "sourceControlAgentUnsupported",
        }));
    };
    let truncated_diff: String = diff.chars().take(24_000).collect();
    let prompt = format!(
        "Write a concise, clear git commit message (subject line <= 72 chars, optional brief body) summarizing ONLY these staged changes. Output only the commit message text.\n\n{truncated_diff}"
    );
    match run_cli_text_generation(bin, &args, &worktree, &prompt) {
        Ok(message) => {
            if consume_token_cancelled(Some(&cancel_key)) {
                return Ok(json!({
                    "success": false,
                    "canceled": true,
                    "error": "Generation was canceled.",
                }));
            }
            Ok(json!({
                "success": true,
                "message": message,
                "agentLabel": label,
            }))
        }
        Err(detail) => Ok(json!({
            "success": false,
            "error": format!("{label} failed to start or generate commit message."),
            "errorCode": "agentFailedToStart",
            "errorDetail": detail,
        })),
    }
}

fn git_cancel_generate_commit_message(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(worktree_path) = params
        .as_ref()
        .and_then(|v| v.get("worktreePath"))
        .and_then(Value::as_str)
    {
        mark_token_cancelled(&format!("commit:{worktree_path}"));
    }
    Ok(Value::Null)
}

fn git_generate_pull_request_fields(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "git.generatePullRequestFields requires params".to_string())?;
    reject_remote_connection(params.get("connectionId").and_then(Value::as_str))?;
    let worktree_path = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "git.generatePullRequestFields requires worktreePath".to_string())?;
    let cancel_key = format!("pr:{worktree_path}");
    if consume_token_cancelled(Some(&cancel_key)) {
        return Ok(json!({
            "success": false,
            "canceled": true,
            "error": "Generation was canceled.",
        }));
    }
    let base = params
        .get("base")
        .and_then(Value::as_str)
        .map(validate_git_ref_arg)
        .transpose()?
        .unwrap_or_else(|| "main".to_string());
    let (worktree, _) = authorize_path(ctx.app, worktree_path)?;
    let range = format!("{base}...HEAD");
    let diff_stat = run_git(&worktree, &["diff", "--stat", &range])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if diff_stat.is_empty() {
        return Ok(json!({
            "success": false,
            "error": "No branch changes to summarize.",
            "errorCode": "noBranchChanges",
        }));
    }
    let agent_id = params
        .get("sourceControlAiResolvedParams")
        .and_then(|v| v.get("agentId"))
        .and_then(Value::as_str)
        .unwrap_or("claude");
    let Some((label, bin, args)) = find_agent_binary(agent_id) else {
        return Ok(json!({
            "success": false,
            "error": "Choose a supported Source Control AI agent in Settings.",
            "errorCode": "sourceControlAgentUnsupported",
        }));
    };
    let draft = params
        .get("draft")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let log_out = run_git(
        &worktree,
        &["log", "--oneline", "-n", "20", &format!("{base}..HEAD")],
    )
    .ok()
    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    .unwrap_or_default();
    let prompt = format!(
        "Respond with raw JSON {{\"title\":\"...\",\"body\":\"...\"}} summarizing this PR against {base}.\nCommits:\n{log_out}\nDiff stat:\n{diff_stat}"
    );
    match run_cli_text_generation(bin, &args, &worktree, &prompt) {
        Ok(raw) => {
            let parsed = serde_json::from_str::<Value>(&raw).ok();
            let title = parsed
                .as_ref()
                .and_then(|v| v.get("title"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| raw.lines().next().unwrap_or("Update branch").to_string());
            let body = parsed
                .as_ref()
                .and_then(|v| v.get("body"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or(diff_stat);
            Ok(json!({
                "success": true,
                "fields": {
                    "base": base,
                    "title": title,
                    "body": body,
                    "draft": draft,
                },
                "agentLabel": label,
            }))
        }
        Err(detail) => Ok(json!({
            "success": false,
            "error": format!("{label} failed to start or generate pull request details."),
            "errorCode": "agentFailedToStart",
            "errorDetail": detail,
        })),
    }
}

fn git_cancel_generate_pull_request_fields(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(worktree_path) = params
        .as_ref()
        .and_then(|v| v.get("worktreePath"))
        .and_then(Value::as_str)
    {
        mark_token_cancelled(&format!("pr:{worktree_path}"));
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("git.status", git_status),
    ("git.cancelStatus", git_cancel_status),
    (
        "git.setStatusUpstreamRefWatch",
        git_set_status_upstream_ref_watch,
    ),
    ("git.diff", git_diff),
    ("git.stage", git_stage),
    ("git.unstage", git_unstage),
    ("git.bulkStage", git_bulk_stage),
    ("git.bulkUnstage", git_bulk_unstage),
    ("git.discard", git_discard),
    ("git.bulkDiscard", git_bulk_discard),
    ("git.commit", git_commit),
    ("git.abortMerge", git_abort_merge),
    ("git.abortRebase", git_abort_rebase),
    ("git.conflictOperation", git_conflict_operation),
    ("git.checkIgnored", git_check_ignored),
    ("git.atRiskLocalFiles", git_at_risk_local_files),
    ("git.cancelAtRiskLocalFiles", git_cancel_at_risk_local_files),
    (
        "git.findHugeFoldersToIgnore",
        git_find_huge_folders_to_ignore,
    ),
    ("git.fetch", git_fetch),
    ("git.syncFork", git_sync_fork),
    ("git.push", git_push),
    ("git.pull", git_pull),
    ("git.createBranch", git_create_branch),
    ("git.refs", git_refs),
    ("git.history", git_history),
    ("git.blame", git_blame),
    ("git.upstreamStatus", git_upstream_status),
    ("git.branchCompare", git_branch_compare),
    ("git.commitCompare", git_commit_compare),
    ("git.branchDiff", git_branch_diff),
    ("git.commitDiff", git_commit_diff),
    ("git.submoduleStatus", git_submodule_status),
    ("git.mutationInFlight", git_mutation_in_flight),
    ("git.remoteFileUrl", git_remote_file_url),
    ("git.remoteCommitUrl", git_remote_commit_url),
    ("git.appendGitignore", git_append_gitignore),
    ("git.resolveConflict", git_resolve_conflict),
    ("git.completeMerge", git_complete_merge),
    ("git.fastForward", git_fast_forward),
    ("git.rebaseAutoStash", git_rebase_auto_stash),
    ("git.rebaseFromBase", git_rebase_from_base),
    ("git.continueRebase", git_continue_rebase),
    ("git.cherryPick", git_cherry_pick),
    ("git.revert", git_revert),
    ("git.sequencerAbort", git_sequencer_abort),
    ("git.sequencerContinue", git_sequencer_continue),
    (
        "git.discoverCommitMessageModels",
        git_discover_commit_message_models,
    ),
    ("git.generateCommitMessage", git_generate_commit_message),
    (
        "git.cancelGenerateCommitMessage",
        git_cancel_generate_commit_message,
    ),
    (
        "git.generatePullRequestFields",
        git_generate_pull_request_fields,
    ),
    (
        "git.cancelGeneratePullRequestFields",
        git_cancel_generate_pull_request_fields,
    ),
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
        assert!(read_git_status_for_worktree(&repo, false)
            .entries
            .is_empty());

        std::fs::write(repo.join("hello.txt"), "v2\n").unwrap();
        let d_unstaged = build_diff_result(&repo, "hello.txt", None, false, false);
        assert_eq!(d_unstaged["originalContent"], "v1\n");
        assert_eq!(d_unstaged["modifiedContent"], "v2\n");

        discard_single_path(&repo, "hello.txt").unwrap();
        assert!(read_git_status_for_worktree(&repo, false)
            .entries
            .is_empty());

        let created = create_branch_in_worktree(&repo, "feat/test-branch", "HEAD").unwrap();
        assert_eq!(created["outcome"], "landed");

        let refs = list_refs_in_worktree(&repo, Some("test-branch")).unwrap();
        assert_eq!(refs.as_array().unwrap().len(), 1);

        let history = read_history_in_worktree(&repo, None, 10, 0).unwrap();
        assert_eq!(history["items"].as_array().unwrap().len(), 1);
        assert_eq!(history["items"][0]["subject"], "initial commit");

        let blame = read_blame_in_worktree(&repo, "hello.txt", None).unwrap();
        assert_eq!(blame["kind"], "ready");
        assert_eq!(blame["commits"].as_array().unwrap().len(), 1);
        assert_eq!(blame["ranges"], serde_json::json!([1, 1, 0]));
        let head_oid = blame["headOid"].as_str().unwrap();
        let blame_unchanged = read_blame_in_worktree(&repo, "hello.txt", Some(head_oid)).unwrap();
        assert_eq!(blame_unchanged["kind"], "unchanged");

        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn real_git_repo_compare_diff_cherry_pick_revert_merge_and_gitignore() {
        let repo = std::env::temp_dir().join("orca-git-extended-roundtrip-test");
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(&repo).unwrap();

        run_git_ok(&repo, &["init", "-b", "main"]).unwrap();
        run_git_ok(&repo, &["config", "user.name", "Orca Test"]).unwrap();
        run_git_ok(&repo, &["config", "user.email", "test@onorca.dev"]).unwrap();

        std::fs::write(repo.join("shared.txt"), "base\n").unwrap();
        stage_paths(&repo, &["shared.txt".to_string()]).unwrap();
        assert_eq!(
            commit_worktree(&repo, "base commit").unwrap()["success"],
            true
        );

        // Create feature branch with a new file + modification.
        run_git_ok(&repo, &["checkout", "-b", "feat"]).unwrap();
        std::fs::write(repo.join("shared.txt"), "feat-line\n").unwrap();
        std::fs::write(repo.join("added.txt"), "added\n").unwrap();
        stage_paths(&repo, &["shared.txt".to_string(), "added.txt".to_string()]).unwrap();
        assert_eq!(
            commit_worktree(&repo, "feat commit").unwrap()["success"],
            true
        );
        let feat_oid =
            String::from_utf8_lossy(&run_git_ok(&repo, &["rev-parse", "HEAD"]).unwrap().stdout)
                .trim()
                .to_string();

        let cmp = branch_compare_in_worktree(&repo, "main").unwrap();
        assert_eq!(cmp["summary"]["status"], "ready");
        assert_eq!(cmp["summary"]["commitsAhead"], 1);
        assert_eq!(cmp["summary"]["changedFiles"], 2);
        let merge_base = cmp["summary"]["mergeBase"].as_str().unwrap();

        let bdiff =
            branch_diff_in_worktree(&repo, merge_base, &feat_oid, "shared.txt", None).unwrap();
        assert_eq!(bdiff["originalContent"], "base\n");
        assert_eq!(bdiff["modifiedContent"], "feat-line\n");

        let ccmp = commit_compare_in_worktree(&repo, &feat_oid).unwrap();
        assert_eq!(ccmp["summary"]["status"], "ready");
        assert_eq!(ccmp["summary"]["changedFiles"], 2);
        let parent_oid = ccmp["summary"]["parentOid"].as_str();
        let cdiff =
            commit_diff_in_worktree(&repo, &feat_oid, parent_oid, "added.txt", None).unwrap();
        assert_eq!(cdiff["originalContent"], "");
        assert_eq!(cdiff["modifiedContent"], "added\n");

        // Switch back to main, test cherry-pick & revert.
        run_git_ok(&repo, &["checkout", "main"]).unwrap();
        std::fs::write(repo.join("other.txt"), "one\n").unwrap();
        stage_paths(&repo, &["other.txt".to_string()]).unwrap();
        assert_eq!(
            commit_worktree(&repo, "main extra").unwrap()["success"],
            true
        );

        let cp = run_sequencer_action(&repo, "cherry-pick", &["cherry-pick", &feat_oid]).unwrap();
        assert_eq!(cp["outcome"], "landed");
        let cp_oid = cp["commitId"].as_str().unwrap().to_string();

        let rv = run_sequencer_action(&repo, "revert", &["revert", "--no-edit", &cp_oid]).unwrap();
        assert_eq!(rv["outcome"], "landed");

        // Trigger a merge conflict on shared.txt, resolve with keep_file, and completeMerge.
        std::fs::write(repo.join("shared.txt"), "main-conflict\n").unwrap();
        stage_paths(&repo, &["shared.txt".to_string()]).unwrap();
        assert_eq!(
            commit_worktree(&repo, "main diverge").unwrap()["success"],
            true
        );
        let merge_out = run_git(&repo, &["merge", "feat"]).unwrap();
        assert!(!merge_out.status.success());
        assert_eq!(detect_conflict_operation(&repo), "merge");
        resolve_conflict_in_worktree(&repo, "shared.txt", "keep_file").unwrap();
        let merged = complete_merge_in_worktree(&repo).unwrap();
        assert_eq!(merged["success"], true);
        assert_eq!(detect_conflict_operation(&repo), "unknown");

        // Test appendGitignore, bulkDiscard, and rebaseAutoStash.
        assert!(append_gitignore_in_worktree(&repo, "node_modules").unwrap());
        assert!(!append_gitignore_in_worktree(&repo, "node_modules/").unwrap());
        std::fs::write(repo.join("temp1.txt"), "1").unwrap();
        std::fs::write(repo.join("temp2.txt"), "2").unwrap();
        discard_single_path(&repo, "temp1.txt").unwrap();
        discard_single_path(&repo, "temp2.txt").unwrap();
        assert!(!repo.join("temp1.txt").exists() && !repo.join("temp2.txt").exists());
        assert!(!read_rebase_auto_stash(&repo).unwrap());

        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn formats_remote_file_and_commit_urls_for_github_gitlab_bitbucket() {
        assert_eq!(
            format_remote_file_url_from_remote(
                "git@github.com:stablyai/orca.git",
                "main",
                "src/my file.ts",
                10,
                Some(20),
            )
            .as_deref(),
            Some("https://github.com/stablyai/orca/blob/main/src/my%20file.ts#L10-L20")
        );
        assert_eq!(
            format_remote_file_url_from_remote(
                "https://gitlab.com/group/sub/repo.git",
                "feat/x",
                "README.md",
                5,
                None,
            )
            .as_deref(),
            Some("https://gitlab.com/group/sub/repo/-/blob/feat/x/README.md#L5")
        );
        assert_eq!(
            format_remote_file_url_from_remote(
                "ssh://git@bitbucket.org/team/repo.git",
                "main",
                "lib.rs",
                3,
                Some(9),
            )
            .as_deref(),
            Some("https://bitbucket.org/team/repo/src/main/lib.rs#lines-3:9")
        );
        assert_eq!(
            format_remote_commit_url_from_remote("git@github.com:stablyai/orca.git", "abc123")
                .as_deref(),
            Some("https://github.com/stablyai/orca/commit/abc123")
        );
        assert_eq!(
            format_remote_commit_url_from_remote("https://gitlab.com/org/repo.git", "abc123")
                .as_deref(),
            Some("https://gitlab.com/org/repo/-/commit/abc123")
        );
        assert_eq!(
            format_remote_commit_url_from_remote("https://bitbucket.org/org/repo.git", "abc123")
                .as_deref(),
            Some("https://bitbucket.org/org/repo/commits/abc123")
        );
    }

    #[test]
    fn at_risk_local_files_and_huge_folders_scan_real_repo() {
        let dir = std::env::temp_dir().join(format!(
            "orca_git_risk_{}",
            crate::storage::random_uuid_v4().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Command::new("git")
            .arg("init")
            .current_dir(&dir)
            .output()
            .unwrap()
            .status
            .success());
        std::fs::write(dir.join(".gitignore"), ".env\nignored.log\n").unwrap();
        std::fs::write(dir.join(".env"), "SECRET=1").unwrap();
        std::fs::write(dir.join("ignored.log"), "log").unwrap();
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::write(dir.join("node_modules/pkg/index.js"), "module.exports = {}").unwrap();

        let risk = collect_at_risk_local_files(&dir).unwrap();
        let samples = risk["samplePaths"].as_array().unwrap();
        assert_eq!(samples[0], ".env");
        assert!(samples.iter().any(|s| s == "ignored.log"));
        assert!(!samples
            .iter()
            .any(|s| s.as_str().unwrap().contains("node_modules")));

        let huge = collect_huge_folders_to_ignore(&dir).unwrap();
        assert!(huge.contains(&"node_modules".to_string()));
        assert_eq!(
            parse_github_owner_repo("git@github.com:stablyai/orca.git").as_deref(),
            Some("stablyai/orca")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
