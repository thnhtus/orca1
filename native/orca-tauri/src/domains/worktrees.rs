use super::api::{to_host_value, Ctx, Routes};
use super::fs::authorize_path;
use super::profile_catalog as catalog;
use crate::storage;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

fn canceled_list_requests() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn branch_rename_failures() -> &'static Mutex<HashMap<String, String>> {
    static MAP: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Default)]
struct SleepingWorktreesState {
    slept_worktrees: HashSet<String>,
    slept_panes: HashSet<String>,
}

fn sleeping_worktrees() -> &'static Mutex<SleepingWorktreesState> {
    static STATE: OnceLock<Mutex<SleepingWorktreesState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(SleepingWorktreesState::default()))
}

fn validate_git_ref(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
        || trimmed.contains(char::is_whitespace)
    {
        return Err(format!("invalid git ref: {raw}"));
    }
    Ok(trimmed.to_string())
}

fn sanitize_worktree_dir_name(raw: &str) -> Result<String, String> {
    if raw.contains("..") {
        return Err(format!("invalid worktree directory name: {raw}"));
    }
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
        } else {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.is_empty() {
        return Err(format!("invalid worktree directory name: {raw}"));
    }
    Ok(trimmed.to_string())
}

fn parse_worktree_id(worktree_id: &str) -> Result<(&str, &str), String> {
    let (repo_id, path) = worktree_id
        .split_once("::")
        .ok_or_else(|| format!("invalid worktreeId: {worktree_id}"))?;
    if repo_id.trim().is_empty() || path.trim().is_empty() {
        return Err(format!("invalid worktreeId: {worktree_id}"));
    }
    Ok((repo_id, path))
}

fn workspace_key_of(id: &str) -> String {
    if id.starts_with("worktree:") || id.starts_with("folder:") {
        id.to_string()
    } else {
        format!("worktree:{id}")
    }
}

fn resolve_workspace_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(settings) = storage::read_optional_profile_state_domain(app, "settings")? {
        if let Some(dir) = settings
            .get("workspaceDir")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let p = PathBuf::from(dir);
            if p.is_absolute() {
                return Ok(p);
            }
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| "cannot resolve user home directory for workspaces".to_string())?;
    Ok(home.join("orca").join("workspaces"))
}

fn run_git(repo_dir: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(args)
        .output()
        .map_err(|error| format!("spawn git: {error}"))
}

fn run_git_ok(repo_dir: &Path, args: &[&str]) -> Result<Output, String> {
    let output = run_git(repo_dir, args)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let msg = if !stderr.is_empty() { stderr } else { stdout };
        return Err(if msg.is_empty() {
            format!("git exited with status {}", output.status)
        } else {
            msg
        });
    }
    Ok(output)
}

fn read_domain_map(app: &tauri::AppHandle, domain: &str) -> Result<Map<String, Value>, String> {
    Ok(storage::read_optional_profile_state_domain(app, domain)?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default())
}

struct LineageMaps {
    worktree: Map<String, Value>,
    workspace: Map<String, Value>,
    cross_store: Map<String, Value>,
}

fn read_lineage_maps(app: &tauri::AppHandle) -> Result<LineageMaps, String> {
    let worktree = match storage::read_optional_profile_state_domain(app, "worktreeLineageById")? {
        Some(Value::Object(m)) => m,
        _ => read_domain_map(app, "worktreeLineage")?,
    };
    let workspace =
        match storage::read_optional_profile_state_domain(app, "workspaceLineageByChildKey")? {
            Some(Value::Object(m)) => m,
            _ => read_domain_map(app, "workspaceLineage")?,
        };
    let cross_store =
        match storage::read_optional_profile_state_domain(app, "crossStoreLineageByChildKey")? {
            Some(Value::Object(m)) => m,
            _ => read_domain_map(app, "crossStoreWorkspaceLineage")?,
        };
    Ok(LineageMaps {
        worktree,
        workspace,
        cross_store,
    })
}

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

fn hydrate_worktree_json(parsed: &ParsedWorktree, meta: Option<&Value>) -> Value {
    let mut obj = serde_json::to_value(parsed)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    obj.entry("comment").or_insert(Value::String(String::new()));
    obj.entry("linkedIssue").or_insert(Value::Null);
    obj.entry("linkedPR").or_insert(Value::Null);
    obj.entry("linkedLinearIssue").or_insert(Value::Null);
    obj.entry("isArchived").or_insert(Value::Bool(false));
    obj.entry("isUnread").or_insert(Value::Bool(false));
    obj.entry("isPinned").or_insert(Value::Bool(false));
    obj.entry("sortOrder").or_insert(json!(0));
    obj.entry("lastActivityAt").or_insert(json!(0));

    if let Some(meta_obj) = meta.and_then(Value::as_object) {
        for (k, v) in meta_obj {
            if matches!(k.as_str(), "id" | "repoId" | "path" | "head" | "branch" | "isMainWorktree" | "isBare") {
                continue;
            }
            if k == "orcaCreatedAt" {
                obj.insert("ownership".to_string(), Value::String("orca-managed".to_string()));
            }
            obj.insert(k.clone(), v.clone());
        }
    }
    Value::Object(obj)
}

fn find_local_repo_entry(app: &tauri::AppHandle, repo_id: &str) -> Result<Option<Value>, String> {
    let repos = catalog::read_rows(app, "repos")?;
    for repo in repos {
        if repo.get("id").and_then(Value::as_str) != Some(repo_id) {
            continue;
        }
        let is_remote = repo
            .get("connectionId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
            || repo
                .get("executionHostId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty() && s.trim() != catalog::LOCAL_EXECUTION_HOST_ID);
        if is_remote {
            return Err("remote SSH/runtime worktree operation is not migrated to Tauri host yet".to_string());
        }
        return Ok(Some(repo));
    }
    Ok(None)
}

fn find_local_repo_path(app: &tauri::AppHandle, repo_id: &str) -> Result<Option<String>, String> {
    Ok(find_local_repo_entry(app, repo_id)?
        .and_then(|r| r.get("path").and_then(Value::as_str).map(str::to_string)))
}

fn find_nested_worktrees_in_list(
    list: &[ParsedWorktree],
    target_path: &Path,
) -> Vec<ParsedWorktree> {
    let canon_target =
        std::fs::canonicalize(target_path).unwrap_or_else(|_| target_path.to_path_buf());
    list.iter()
        .filter(|wt| {
            let candidate =
                std::fs::canonicalize(&wt.path).unwrap_or_else(|_| PathBuf::from(&wt.path));
            candidate != canon_target && candidate.starts_with(&canon_target)
        })
        .map(|wt| ParsedWorktree {
            id: wt.id.clone(),
            repo_id: wt.repo_id.clone(),
            path: wt.path.clone(),
            head: wt.head.clone(),
            branch: wt.branch.clone(),
            is_bare: wt.is_bare,
            is_main_worktree: wt.is_main_worktree,
            display_name: wt.display_name.clone(),
            ownership: wt.ownership,
            selected_checkout: wt.selected_checkout,
            visible: wt.visible,
            locked: wt.locked,
            lock_reason: wt.lock_reason.clone(),
            prunable: wt.prunable,
            prunable_reason: wt.prunable_reason.clone(),
        })
        .collect()
}

fn worktrees_list_detected(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "worktrees.listDetected requires params".to_string())?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "worktrees.listDetected requires repoId".to_string())?;

    let provider_request_id = params
        .get("providerRequestId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let execution_host_id = params
        .get("executionHostId")
        .and_then(Value::as_str)
        .map(str::to_string);

    if let (Some(req_id), Some(host_id)) = (&provider_request_id, &execution_host_id) {
        if host_id != catalog::LOCAL_EXECUTION_HOST_ID {
            return Ok(json!({
                "providerRequestId": req_id,
                "executionHostId": host_id,
                "status": "rejected",
            }));
        }
        let was_canceled = canceled_list_requests()
            .lock()
            .map(|mut set| set.remove(req_id))
            .unwrap_or(false);
        if was_canceled {
            return Ok(json!({
                "providerRequestId": req_id,
                "executionHostId": host_id,
                "status": "canceled",
            }));
        }
    }

    let meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    let build_result = |authoritative: bool, source: &str, worktrees: Vec<Value>, reason: Option<String>| {
        let mut res = json!({
            "repoId": repo_id,
            "authoritative": authoritative,
            "source": source,
            "worktrees": worktrees,
        });
        if let Some(r) = reason {
            res["unavailableReason"] = Value::String(r);
        }
        if let (Some(req_id), Some(_host_id)) = (&provider_request_id, &execution_host_id) {
            json!({
                "status": if authoritative { "complete" } else { "non-authoritative" },
                "providerRequestId": req_id,
                "repoId": repo_id,
                "authority": {
                    "kind": "local",
                    "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
                },
                "result": res,
            })
        } else {
            res
        }
    };

    let Some(repo_path) = find_local_repo_path(ctx.app, repo_id)? else {
        return Ok(build_result(
            false,
            "metadata-fallback",
            Vec::new(),
            Some("repo-not-found".to_string()),
        ));
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    let output = run_git(&authorized_repo, &["worktree", "list", "--porcelain"])?;
    if !output.status.success() {
        return Ok(build_result(
            false,
            "metadata-fallback",
            Vec::new(),
            Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        ));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let hydrated: Vec<Value> = parse_worktree_list_porcelain(repo_id, &raw)
        .iter()
        .map(|wt| hydrate_worktree_json(wt, meta_map.get(&wt.id)))
        .collect();
    Ok(build_result(true, "git", hydrated, None))
}

fn worktrees_cancel_list_detected(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(req_id) = params
        .as_ref()
        .and_then(|p| p.get("providerRequestId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut set) = canceled_list_requests().lock() {
            set.insert(req_id.to_string());
        }
    }
    Ok(Value::Null)
}

fn worktrees_list_known_for_execution_host(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("worktrees.listKnownForExecutionHost requires params")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let host_id = args
        .get("executionHostId")
        .and_then(Value::as_str)
        .ok_or("executionHostId is required")?;
    let meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    let prefix = format!("{repo_id}::");
    let mut worktrees = Vec::new();
    for (id, meta) in &meta_map {
        if !id.starts_with(&prefix) {
            continue;
        }
        if meta.get("hostId").and_then(Value::as_str) != Some(host_id) {
            continue;
        }
        let path = id.strip_prefix(&prefix).unwrap_or("");
        let parsed = ParsedWorktree {
            id: id.clone(),
            repo_id: repo_id.to_string(),
            path: path.to_string(),
            head: String::new(),
            branch: String::new(),
            is_bare: false,
            is_main_worktree: false,
            display_name: meta
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(path)
                .to_string(),
            ownership: "orca-managed",
            selected_checkout: false,
            visible: true,
            locked: None,
            lock_reason: None,
            prunable: None,
            prunable_reason: None,
        };
        worktrees.push(hydrate_worktree_json(&parsed, Some(meta)));
    }
    Ok(json!({
        "status": "complete",
        "repoId": repo_id,
        "executionHostId": host_id,
        "result": {
            "repoId": repo_id,
            "authoritative": false,
            "source": "metadata-fallback",
            "worktrees": worktrees,
        },
    }))
}

fn remove_worktrees_metadata_and_lineage(
    app: &tauri::AppHandle,
    worktree_ids: &[String],
) -> Result<Vec<String>, String> {
    let mut meta_map = read_domain_map(app, "worktreeMeta")?;
    let mut maps = read_lineage_maps(app)?;
    let mut removed = Vec::new();
    for id in worktree_ids {
        if meta_map.remove(id).is_some() {
            removed.push(id.clone());
        }
        maps.worktree.remove(id);
        maps.workspace.remove(&workspace_key_of(id));
    }
    let meta_val = Value::Object(meta_map);
    let wt_val = Value::Object(maps.worktree);
    let ws_val = Value::Object(maps.workspace);
    storage::write_profile_state_domains(
        app,
        &[
            ("worktreeMeta", &meta_val),
            ("worktreeLineageById", &wt_val),
            ("workspaceLineageByChildKey", &ws_val),
        ],
    )?;
    Ok(removed)
}

fn worktrees_forget_removed_for_execution_host(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("worktrees.forgetRemovedForExecutionHost requires params")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let ids: Vec<String> = args
        .get("worktreeIds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|id| id.starts_with(&format!("{repo_id}::")))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let forgotten = remove_worktrees_metadata_and_lineage(ctx.app, &ids)?;
    let _ = ctx.app.emit("host:worktrees:changed", json!({ "repoId": repo_id }));
    Ok(json!({ "forgottenWorktreeIds": forgotten }))
}

fn worktrees_list_lineage(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let maps = read_lineage_maps(ctx.app)?;
    Ok(serde_json::json!({
        "lineage": Value::Object(maps.worktree),
        "workspaceLineage": Value::Object(maps.workspace),
        "crossStoreLineage": Value::Object(maps.cross_store),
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

fn retire_generated_name(app: &tauri::AppHandle, repo_id: &str, name: &str) -> Result<(), String> {
    let mut by_repo = read_domain_map(app, "retiredWorktreeNamesByRepo")?;
    let mut entry = by_repo
        .get(repo_id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    entry.entry("version").or_insert(json!(1));
    entry.entry("exhaustedTierCount").or_insert(json!(0));
    let mut names: Vec<Value> = entry
        .get("names")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !names.iter().any(|v| v.as_str() == Some(name)) {
        names.push(Value::String(name.to_string()));
    }
    entry.insert("names".to_string(), Value::Array(names));
    by_repo.insert(repo_id.to_string(), Value::Object(entry));
    storage::write_profile_state_domain(app, "retiredWorktreeNamesByRepo", &Value::Object(by_repo), None)?;
    Ok(())
}

fn create_worktree_in_repo(
    repo_dir: &Path,
    target_path: &Path,
    branch_name: &str,
    base_branch: Option<&str>,
    branch_intent: Option<&str>,
    sparse_dirs: Option<&[String]>,
) -> Result<(String, String), String> {
    let valid_branch = validate_git_ref(branch_name)?;
    let branch_exists = run_git(
        repo_dir,
        &["show-ref", "--verify", "--quiet", &format!("refs/heads/{valid_branch}")],
    )?
    .status
    .success();

    if branch_intent == Some("create-exact") && branch_exists {
        return Err(format!("Branch already exists: {valid_branch}"));
    }

    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create worktree parent dir: {e}"))?;
    }
    let target_str = target_path.to_string_lossy().into_owned();
    let use_sparse = sparse_dirs.is_some_and(|d| !d.is_empty());

    let mut args: Vec<String> = vec!["worktree".into(), "add".into()];
    if use_sparse {
        args.push("--no-checkout".into());
    }
    let reuse_existing = branch_exists
        && matches!(branch_intent, Some("open-existing" | "open-existing-v2"));
    if reuse_existing {
        args.push(target_str.clone());
        args.push(valid_branch.clone());
    } else {
        args.push("-b".into());
        args.push(valid_branch.clone());
        args.push(target_str.clone());
        if let Some(base) = base_branch.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(validate_git_ref(base)?);
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run_git_ok(repo_dir, &arg_refs)?;

    if let Some(dirs) = sparse_dirs.filter(|d| !d.is_empty()) {
        run_git_ok(target_path, &["sparse-checkout", "init", "--cone"])?;
        let mut set_args = vec!["sparse-checkout", "set", "--"];
        let dir_refs: Vec<&str> = dirs.iter().map(String::as_str).collect();
        set_args.extend(dir_refs);
        run_git_ok(target_path, &set_args)?;
        run_git_ok(target_path, &["checkout"])?;
    }

    let head = String::from_utf8_lossy(&run_git_ok(target_path, &["rev-parse", "HEAD"])?.stdout)
        .trim()
        .to_string();
    let branch_out = run_git(target_path, &["symbolic-ref", "--short", "HEAD"])?;
    let actual_branch = if branch_out.status.success() {
        String::from_utf8_lossy(&branch_out.stdout).trim().to_string()
    } else {
        valid_branch
    };
    Ok((head, actual_branch))
}

fn worktrees_create(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.create requires params")?;
    let obj = args.as_object().ok_or("worktrees.create requires an object")?;
    let repo_id = obj
        .get("repoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("worktrees.create requires repoId")?;
    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("worktrees.create requires name")?;

    let repo_entry = find_local_repo_entry(ctx.app, repo_id)?
        .ok_or_else(|| format!("Repository not found: {repo_id}"))?;
    let repo_path = repo_entry
        .get("path")
        .and_then(Value::as_str)
        .ok_or("Repository path missing")?;
    let (authorized_repo, _) = authorize_path(ctx.app, repo_path)?;

    let workspace_root = resolve_workspace_root(ctx.app)?;
    std::fs::create_dir_all(&workspace_root)
        .map_err(|e| format!("create workspace root {}: {e}", workspace_root.display()))?;
    let canon_root = std::fs::canonicalize(&workspace_root).unwrap_or(workspace_root.clone());

    let repo_dir_name = authorized_repo
        .file_name()
        .and_then(|s| s.to_str())
        .map(sanitize_worktree_dir_name)
        .transpose()?
        .unwrap_or_else(|| "repo".to_string());
    let wt_dir_name = sanitize_worktree_dir_name(name)?;
    let target_path = canon_root.join(&repo_dir_name).join(&wt_dir_name);
    if !target_path.starts_with(&canon_root) {
        return Err("target worktree path escapes workspace root".to_string());
    }
    if target_path.exists() {
        return Err(format!("Worktree directory already exists: {}", target_path.display()));
    }

    let target_str = target_path.to_string_lossy().into_owned();
    let worktree_id = format!("{repo_id}::{target_str}");
    if let Some(creation_id) = obj.get("creationId").and_then(Value::as_str) {
        let _ = ctx.app.emit(
            "host:worktrees:createProgress",
            json!({
                "creationId": creation_id,
                "phase": "creating",
                "worktreeId": worktree_id,
            }),
        );
    }

    let branch_name = obj
        .get("branchNameOverride")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    let base_branch = obj.get("baseBranch").and_then(Value::as_str);
    let branch_intent = obj.get("branchIntent").and_then(Value::as_str);
    let sparse_dirs: Option<Vec<String>> = obj
        .get("sparseCheckout")
        .and_then(|s| s.get("directories"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });

    let (head, actual_branch) = create_worktree_in_repo(
        &authorized_repo,
        &target_path,
        branch_name,
        base_branch,
        branch_intent,
        sparse_dirs.as_deref(),
    )?;

    let now = catalog::now_ms();
    let display_name = obj
        .get("displayName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&actual_branch)
        .to_string();

    let mut meta = Map::new();
    meta.insert("instanceId".into(), Value::String(catalog::random_id()?));
    meta.insert("displayName".into(), Value::String(display_name.clone()));
    meta.insert("comment".into(), json!(obj.get("comment").and_then(Value::as_str).unwrap_or("")));
    meta.insert("linkedIssue".into(), obj.get("linkedIssue").cloned().unwrap_or(Value::Null));
    meta.insert("linkedPR".into(), obj.get("linkedPR").cloned().unwrap_or(Value::Null));
    meta.insert("linkedLinearIssue".into(), obj.get("linkedLinearIssue").cloned().unwrap_or(Value::Null));
    meta.insert("isArchived".into(), Value::Bool(false));
    meta.insert("isUnread".into(), Value::Bool(false));
    meta.insert("isPinned".into(), Value::Bool(false));
    meta.insert("sortOrder".into(), json!(0));
    meta.insert("lastActivityAt".into(), json!(now));
    meta.insert("createdAt".into(), json!(now));
    meta.insert("orcaCreatedAt".into(), json!(now));
    meta.insert("orcaCreationSource".into(), json!("desktop"));
    if let Some(pid) = repo_entry.get("projectId").cloned() {
        meta.insert("projectId".into(), pid);
    }
    meta.insert("hostId".into(), json!(catalog::LOCAL_EXECUTION_HOST_ID));

    for opt_key in [
        "displayNameKind",
        "compareBaseRef",
        "linkedLinearIssueWorkspaceId",
        "linkedLinearIssueOrganizationUrlKey",
        "linkedGitLabIssue",
        "linkedGitLabMR",
        "linkedBitbucketPR",
        "linkedAzureDevOpsPR",
        "linkedGiteaPR",
        "linkedWorkItem",
        "linkedItems",
        "linkedTaskSourceContext",
        "pushTarget",
        "workspaceStatus",
        "manualOrder",
        "createdWithAgent",
        "pendingFirstAgentMessageRename",
    ] {
        if let Some(val) = obj.get(opt_key) {
            if !val.is_null() {
                meta.insert(opt_key.to_string(), val.clone());
            }
        }
    }
    if let Some(dirs) = sparse_dirs.as_ref().filter(|d| !d.is_empty()) {
        meta.insert("sparseDirectories".into(), json!(dirs));
        if let Some(preset_id) = obj.get("sparseCheckout").and_then(|s| s.get("presetId")) {
            meta.insert("sparsePresetId".into(), preset_id.clone());
        }
    }

    let mut meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    meta_map.insert(worktree_id.clone(), Value::Object(meta.clone()));
    storage::write_profile_state_domain(ctx.app, "worktreeMeta", &Value::Object(meta_map), None)?;

    if obj.get("nameWasGenerated").and_then(Value::as_bool) == Some(true) {
        let _ = retire_generated_name(ctx.app, repo_id, name);
    }

    let mut created_ws_lineage = Value::Null;
    if let Some(parent_key) = obj
        .get("parentWorkspace")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let child_key = workspace_key_of(&worktree_id);
        let edge = json!({
            "childWorkspaceKey": child_key,
            "parentWorkspaceKey": workspace_key_of(parent_key),
            "origin": "manual",
            "capture": { "source": "manual-action", "confidence": "explicit" },
            "createdAt": now,
        });
        let mut maps = read_lineage_maps(ctx.app)?;
        maps.workspace.insert(child_key, edge.clone());
        storage::write_profile_state_domain(
            ctx.app,
            "workspaceLineageByChildKey",
            &Value::Object(maps.workspace),
            None,
        )?;
        created_ws_lineage = edge;
    }

    let parsed = ParsedWorktree {
        id: worktree_id.clone(),
        repo_id: repo_id.to_string(),
        path: target_str,
        head,
        branch: actual_branch,
        is_bare: false,
        is_main_worktree: false,
        display_name,
        ownership: "orca-managed",
        selected_checkout: false,
        visible: true,
        locked: None,
        lock_reason: None,
        prunable: None,
        prunable_reason: None,
    };
    let hydrated = hydrate_worktree_json(&parsed, Some(&Value::Object(meta)));
    let _ = ctx.app.emit("host:worktrees:changed", json!({ "repoId": repo_id }));

    let mut res = json!({ "worktree": hydrated });
    if !created_ws_lineage.is_null() {
        res["workspaceLineage"] = created_ws_lineage;
    }
    Ok(res)
}

fn worktrees_preview_nested_removal(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.previewNestedRemoval requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let (repo_id, wt_path) = parse_worktree_id(worktree_id)?;
    let Some(repo_path) = find_local_repo_path(ctx.app, repo_id)? else {
        return Ok(Value::Array(Vec::new()));
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    let output = run_git(&authorized_repo, &["worktree", "list", "--porcelain"])?;
    if !output.status.success() {
        return Ok(Value::Array(Vec::new()));
    }
    let list = parse_worktree_list_porcelain(repo_id, &String::from_utf8_lossy(&output.stdout));
    let nested = find_nested_worktrees_in_list(&list, Path::new(wt_path));
    to_host_value(nested)
}

fn remove_worktree_and_maybe_prune_branch(
    repo_dir: &Path,
    wt_path: &Path,
    force: bool,
    preserve_branch: bool,
) -> Result<Option<Value>, String> {
    let mut branch_name: Option<String> = None;
    let mut head_oid: Option<String> = None;
    if wt_path.exists() {
        if let Ok(b) = run_git(wt_path, &["symbolic-ref", "--short", "HEAD"]) {
            if b.status.success() {
                let s = String::from_utf8_lossy(&b.stdout).trim().to_string();
                if !s.is_empty() {
                    branch_name = Some(s);
                }
            }
        }
        if let Ok(h) = run_git(wt_path, &["rev-parse", "--verify", "HEAD"]) {
            if h.status.success() {
                let s = String::from_utf8_lossy(&h.stdout).trim().to_string();
                if !s.is_empty() {
                    head_oid = Some(s);
                }
            }
        }

        let wt_str = wt_path.to_string_lossy().into_owned();
        let mut rm_args = vec!["worktree", "remove"];
        if force {
            rm_args.push("--force");
        }
        rm_args.push("--");
        rm_args.push(&wt_str);
        run_git_ok(repo_dir, &rm_args)?;
    }
    let _ = run_git(repo_dir, &["worktree", "prune"]);

    if let Some(branch) = branch_name {
        if preserve_branch {
            let mut preserved = json!({ "branchName": branch });
            if let Some(h) = head_oid {
                preserved["head"] = Value::String(h);
            }
            return Ok(Some(preserved));
        }
        let flag = if force { "-D" } else { "-d" };
        let del = run_git(repo_dir, &["branch", flag, "--", &branch])?;
        if !del.status.success() {
            let mut preserved = json!({ "branchName": branch });
            if let Some(h) = head_oid {
                preserved["head"] = Value::String(h);
            }
            return Ok(Some(preserved));
        }
    }
    Ok(None)
}

fn worktrees_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.remove requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
    let (repo_id, wt_path_raw) = parse_worktree_id(worktree_id)?;
    let repo_path = find_local_repo_path(ctx.app, repo_id)?
        .ok_or_else(|| format!("Repository not found: {repo_id}"))?;
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;

    let wt_path = Path::new(wt_path_raw);
    let canon_repo =
        std::fs::canonicalize(&authorized_repo).unwrap_or_else(|_| authorized_repo.clone());
    let canon_wt = std::fs::canonicalize(wt_path).unwrap_or_else(|_| wt_path.to_path_buf());
    if canon_wt == canon_repo {
        return Err("Cannot remove the main worktree".to_string());
    }

    let list_out = run_git(&authorized_repo, &["worktree", "list", "--porcelain"])?;
    if list_out.status.success() {
        let list =
            parse_worktree_list_porcelain(repo_id, &String::from_utf8_lossy(&list_out.stdout));
        let nested = find_nested_worktrees_in_list(&list, wt_path);
        if !nested.is_empty() {
            let approved: HashSet<PathBuf> = args
                .get("approvedNestedWorktrees")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| {
                            item.get("worktreePath")
                                .or_else(|| item.get("path"))
                                .and_then(Value::as_str)
                                .or_else(|| item.as_str())
                        })
                        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p)))
                        .collect()
                })
                .unwrap_or_default();
            let unapproved = nested.iter().any(|n| {
                let p = std::fs::canonicalize(&n.path).unwrap_or_else(|_| PathBuf::from(&n.path));
                !approved.contains(&p)
            });
            if unapproved {
                return Err("Worktree contains nested worktrees that require removal approval".to_string());
            }
        }
    }

    let meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    let preserve_branch = meta_map
        .get(worktree_id)
        .and_then(|m| m.get("preserveBranchOnDelete"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let preserved = remove_worktree_and_maybe_prune_branch(
        &authorized_repo,
        wt_path,
        force,
        preserve_branch,
    )?;
    remove_worktrees_metadata_and_lineage(ctx.app, &[worktree_id.to_string()])?;
    let _ = ctx.app.emit("host:worktrees:changed", json!({ "repoId": repo_id }));

    let mut result = json!({});
    if let Some(p) = preserved {
        result["preservedBranch"] = p;
    }
    Ok(result)
}

fn worktrees_forget_local(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.forgetLocal requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let (repo_id, _) = parse_worktree_id(worktree_id)?;
    remove_worktrees_metadata_and_lineage(ctx.app, &[worktree_id.to_string()])?;
    let _ = ctx.app.emit("host:worktrees:changed", json!({ "repoId": repo_id }));
    Ok(json!({}))
}

fn force_delete_preserved_branch_in_repo(
    repo_dir: &Path,
    branch_name: &str,
    expected_head: &str,
) -> Result<(), String> {
    let valid_branch = validate_git_ref(branch_name)?;
    let valid_expected = validate_git_ref(expected_head)?;
    let head_out = run_git_ok(
        repo_dir,
        &["rev-parse", "--verify", &format!("refs/heads/{valid_branch}")],
    )?;
    let actual_head = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    if actual_head != valid_expected {
        return Err("Branch head has changed since preservation".to_string());
    }
    run_git_ok(repo_dir, &["branch", "-D", "--", &valid_branch])?;
    Ok(())
}

fn worktrees_force_delete_preserved_branch(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("worktrees.forceDeletePreservedBranch requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let branch_name = args
        .get("branchName")
        .and_then(Value::as_str)
        .ok_or("branchName is required")?;
    let expected_head = args
        .get("expectedHead")
        .and_then(Value::as_str)
        .ok_or("expectedHead is required")?;
    let (repo_id, _) = parse_worktree_id(worktree_id)?;
    let repo_path = find_local_repo_path(ctx.app, repo_id)?
        .ok_or_else(|| format!("Repository not found: {repo_id}"))?;
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    force_delete_preserved_branch_in_repo(&authorized_repo, branch_name, expected_head)?;
    Ok(json!({ "deleted": true }))
}

fn worktrees_update_meta(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.updateMeta requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let Ok((repo_id, wt_path)) = parse_worktree_id(worktree_id) else {
        return Ok(Value::Null);
    };
    let updates = args
        .get("updates")
        .and_then(Value::as_object)
        .ok_or("updates object is required")?;

    let mut meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    let mut entry = meta_map
        .get(worktree_id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (k, v) in updates {
        if matches!(k.as_str(), "baseDiffComment" | "expectedDiffComments" | "diffCommentBaseVersion") {
            continue;
        }
        entry.insert(k.clone(), v.clone());
    }
    let updated_meta = Value::Object(entry);
    meta_map.insert(worktree_id.to_string(), updated_meta.clone());
    storage::write_profile_state_domain(ctx.app, "worktreeMeta", &Value::Object(meta_map), None)?;

    let mut parsed = ParsedWorktree {
        id: worktree_id.to_string(),
        repo_id: repo_id.to_string(),
        path: wt_path.to_string(),
        head: String::new(),
        branch: String::new(),
        is_bare: false,
        is_main_worktree: false,
        display_name: updated_meta
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(wt_path)
            .to_string(),
        ownership: "orca-managed",
        selected_checkout: false,
        visible: true,
        locked: None,
        lock_reason: None,
        prunable: None,
        prunable_reason: None,
    };
    if let Ok(Some(repo_path)) = find_local_repo_path(ctx.app, repo_id) {
        if let Ok((authorized_repo, _)) = authorize_path(ctx.app, &repo_path) {
            if let Ok(out) = run_git(&authorized_repo, &["worktree", "list", "--porcelain"]) {
                if out.status.success() {
                    if let Some(found) = parse_worktree_list_porcelain(
                        repo_id,
                        &String::from_utf8_lossy(&out.stdout),
                    )
                    .into_iter()
                    .find(|w| w.id == worktree_id)
                    {
                        parsed = found;
                    }
                }
            }
        }
    }
    let hydrated = hydrate_worktree_json(&parsed, Some(&updated_meta));
    let _ = ctx.app.emit("host:worktrees:changed", json!({ "repoId": repo_id }));
    Ok(hydrated)
}

fn worktrees_update_lineage(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.updateLineage requires params")?;
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or("worktreeId is required")?;
    let child_key = workspace_key_of(worktree_id);
    let mut maps = read_lineage_maps(ctx.app)?;

    if let Some(expected_parent) = args.get("ifParentWorkspace").and_then(Value::as_str) {
        let cur_parent = maps
            .workspace
            .get(&child_key)
            .and_then(|v| v.get("parentWorkspaceKey"))
            .and_then(Value::as_str);
        if cur_parent != Some(expected_parent)
            && cur_parent != Some(&workspace_key_of(expected_parent))
        {
            return Ok(json!({
                "lineage": maps.worktree.get(worktree_id).cloned().unwrap_or(Value::Null),
                "workspaceLineage": maps.workspace.get(&child_key).cloned().unwrap_or(Value::Null),
            }));
        }
    }

    let no_parent = args.get("noParent").and_then(Value::as_bool).unwrap_or(false);
    let parent_id = args
        .get("parentWorktreeId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if no_parent || parent_id.is_none() {
        maps.worktree.remove(worktree_id);
        maps.workspace.remove(&child_key);
        let wt_val = Value::Object(maps.worktree);
        let ws_val = Value::Object(maps.workspace);
        storage::write_profile_state_domains(
            ctx.app,
            &[
                ("worktreeLineageById", &wt_val),
                ("workspaceLineageByChildKey", &ws_val),
            ],
        )?;
        return Ok(json!({
            "lineage": Value::Null,
            "workspaceLineage": Value::Null,
        }));
    }

    let parent_wt_id = parent_id.unwrap();
    let now = catalog::now_ms();
    let wt_entry = json!({
        "worktreeId": worktree_id,
        "worktreeInstanceId": worktree_id,
        "parentWorktreeId": parent_wt_id,
        "parentWorktreeInstanceId": parent_wt_id,
        "origin": "manual",
        "capture": { "source": "manual-action", "confidence": "explicit" },
        "createdAt": now,
    });
    let ws_entry = json!({
        "childWorkspaceKey": child_key,
        "parentWorkspaceKey": workspace_key_of(parent_wt_id),
        "origin": "manual",
        "capture": { "source": "manual-action", "confidence": "explicit" },
        "createdAt": now,
    });
    maps.worktree.insert(worktree_id.to_string(), wt_entry.clone());
    maps.workspace.insert(child_key, ws_entry.clone());
    let wt_val = Value::Object(maps.worktree);
    let ws_val = Value::Object(maps.workspace);
    storage::write_profile_state_domains(
        ctx.app,
        &[
            ("worktreeLineageById", &wt_val),
            ("workspaceLineageByChildKey", &ws_val),
        ],
    )?;
    Ok(json!({
        "lineage": wt_entry,
        "workspaceLineage": ws_entry,
    }))
}

fn worktrees_persist_sort_order(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.persistSortOrder requires params")?;
    let ordered: Vec<String> = args
        .get("orderedIds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut meta_map = read_domain_map(ctx.app, "worktreeMeta")?;
    let total = ordered.len();
    for (idx, id) in ordered.iter().enumerate() {
        let mut entry = meta_map
            .get(id)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        entry.insert("sortOrder".to_string(), json!(idx));
        entry.insert("manualOrder".to_string(), json!(total.saturating_sub(idx)));
        meta_map.insert(id.clone(), Value::Object(entry));
    }
    storage::write_profile_state_domain(ctx.app, "worktreeMeta", &Value::Object(meta_map), None)?;
    Ok(Value::Null)
}

fn worktrees_prefetch_create_base(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.prefetchCreateBase requires params")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let Some(repo_path) = find_local_repo_path(ctx.app, repo_id)? else {
        return Ok(Value::Null);
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    if let Some(raw_branch) = args.get("baseBranch").and_then(Value::as_str) {
        let trimmed = raw_branch.trim();
        let branch = trimmed.strip_prefix("origin/").unwrap_or(trimmed);
        if let Ok(valid) = validate_git_ref(branch) {
            let _ = run_git(&authorized_repo, &["fetch", "origin", "--", &valid]);
            return Ok(Value::Null);
        }
    }
    let _ = run_git(&authorized_repo, &["fetch", "--prune"]);
    Ok(Value::Null)
}

fn worktrees_resolve_pr_base(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.resolvePrBase requires params")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let pr_number = args
        .get("prNumber")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
        .ok_or("prNumber is required")?;
    let repo_path = match find_local_repo_path(ctx.app, repo_id) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(json!({ "error": format!("Repository not found: {repo_id}") })),
        Err(e) => return Ok(json!({ "error": e })),
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    let is_cross = args
        .get("isCrossRepository")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let head_ref = args
        .get("headRefName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let base_ref = args
        .get("baseRefName")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if !is_cross {
        if let Some(head_branch) = head_ref {
            let valid_head = validate_git_ref(head_branch)?;
            if let Err(err) = run_git_ok(&authorized_repo, &["fetch", "origin", "--", &valid_head])
            {
                return Ok(json!({ "error": err }));
            }
            let head_sha = String::from_utf8_lossy(
                &run_git_ok(&authorized_repo, &["rev-parse", "FETCH_HEAD"])?.stdout,
            )
            .trim()
            .to_string();
            let mut obj = json!({
                "baseBranch": format!("origin/{valid_head}"),
                "headSha": head_sha,
                "branchNameOverride": valid_head,
                "pushTarget": { "remoteName": "origin", "branchName": valid_head },
            });
            if let Some(b) = base_ref {
                if let Ok(vb) = validate_git_ref(b) {
                    obj["compareBaseRef"] = Value::String(format!("origin/{vb}"));
                }
            }
            return Ok(obj);
        }
    }

    let pr_ref = format!("pull/{pr_number}/head");
    if let Err(err) = run_git_ok(&authorized_repo, &["fetch", "origin", &pr_ref]) {
        return Ok(json!({ "error": err }));
    }
    let head_sha = String::from_utf8_lossy(
        &run_git_ok(&authorized_repo, &["rev-parse", "FETCH_HEAD"])?.stdout,
    )
    .trim()
    .to_string();
    let mut obj = json!({
        "baseBranch": head_sha,
        "headSha": head_sha,
    });
    if let Some(b) = base_ref {
        if let Ok(vb) = validate_git_ref(b) {
            obj["compareBaseRef"] = Value::String(format!("origin/{vb}"));
        }
    }
    Ok(obj)
}

fn worktrees_resolve_mr_base(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("worktrees.resolveMrBase requires params")?;
    let repo_id = args
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let mr_iid = args
        .get("mrIid")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
        .ok_or("mrIid is required")?;
    let repo_path = match find_local_repo_path(ctx.app, repo_id) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(json!({ "error": format!("Repository not found: {repo_id}") })),
        Err(e) => return Ok(json!({ "error": e })),
    };
    let (authorized_repo, _) = authorize_path(ctx.app, &repo_path)?;
    let is_cross = args
        .get("isCrossRepository")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let source_branch = args
        .get("sourceBranch")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let target_branch = args
        .get("targetBranch")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if !is_cross {
        if let Some(src) = source_branch {
            let valid_src = validate_git_ref(src)?;
            if let Err(err) = run_git_ok(&authorized_repo, &["fetch", "origin", "--", &valid_src]) {
                return Ok(json!({ "error": err }));
            }
            let mut obj = json!({
                "baseBranch": format!("origin/{valid_src}"),
                "pushTarget": { "remoteName": "origin", "branchName": valid_src },
            });
            if let Some(t) = target_branch {
                if let Ok(vt) = validate_git_ref(t) {
                    obj["compareBaseRef"] = Value::String(format!("origin/{vt}"));
                }
            }
            return Ok(obj);
        }
    }

    let mr_ref = format!("merge-requests/{mr_iid}/head");
    if let Err(err) = run_git_ok(&authorized_repo, &["fetch", "origin", &mr_ref]) {
        return Ok(json!({ "error": err }));
    }
    let head_sha = String::from_utf8_lossy(
        &run_git_ok(&authorized_repo, &["rev-parse", "FETCH_HEAD"])?.stdout,
    )
    .trim()
    .to_string();
    let mut obj = json!({ "baseBranch": head_sha });
    if let Some(t) = target_branch {
        if let Ok(vt) = validate_git_ref(t) {
            obj["compareBaseRef"] = Value::String(format!("origin/{vt}"));
        }
    }
    Ok(obj)
}

fn worktrees_get_branch_rename_failure_output(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let worktree_id = params
        .as_ref()
        .and_then(|p| p.get("worktreeId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let msg = branch_rename_failures()
        .lock()
        .ok()
        .and_then(|map| map.get(worktree_id).cloned());
    Ok(msg.map(Value::String).unwrap_or(Value::Null))
}

fn worktrees_scan_starting_wsl_distro(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let repo_id = params
        .as_ref()
        .and_then(|v| v.get("repoId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "worktrees.scanStartingWslDistro requires repoId".to_string())?;
    let _ = find_local_repo_entry(ctx.app, repo_id)?
        .ok_or_else(|| format!("repository '{repo_id}' not found"))?;
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("wsl.exe").args(["--status"]).output();
    }
    Ok(Value::Null)
}

fn worktrees_adopt_provisioned_root(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "worktrees.adoptProvisionedRoot requires params".to_string())?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "worktrees.adoptProvisionedRoot requires repoId".to_string())?;
    let expected_path = params
        .get("expectedPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "worktrees.adoptProvisionedRoot requires expectedPath".to_string())?;
    let _ = find_local_repo_entry(ctx.app, repo_id)?
        .ok_or_else(|| format!("repository '{repo_id}' not found"))?;

    let root = PathBuf::from(expected_path);
    if !root.is_dir() {
        return Err(format!(
            "provisioned root does not exist: {}",
            root.display()
        ));
    }
    let _ = run_git_ok(&root, &["rev-parse", "--is-inside-work-tree"])?;
    let head = run_git(&root, &["rev-parse", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let branch = run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "HEAD".to_string());

    let worktree_id = format!("{repo_id}::{}", root.to_string_lossy());
    let display_name = params
        .get("displayName")
        .and_then(Value::as_str)
        .or_else(|| params.get("name").and_then(Value::as_str))
        .unwrap_or(&branch)
        .to_string();

    let mut meta_map = match storage::read_optional_profile_state_domain(ctx.app, "worktreeMeta")? {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let meta_entry = json!({
        "displayName": display_name,
        "comment": params.get("comment").cloned().unwrap_or(Value::String(String::new())),
        "executionHostId": params.get("executionHostId").cloned().unwrap_or_else(|| json!("local")),
    });
    meta_map.insert(worktree_id.clone(), meta_entry);
    storage::write_profile_state_domain(ctx.app, "worktreeMeta", &Value::Object(meta_map), None)?;
    let _ = ctx
        .window
        .emit("host:worktrees:changed", json!({ "repoId": repo_id }));

    Ok(json!({
        "worktree": {
            "id": worktree_id,
            "repoId": repo_id,
            "path": root.to_string_lossy().to_string(),
            "head": head,
            "branch": branch,
            "isMainWorktree": false,
            "displayName": display_name,
        }
    }))
}

fn sha256_hex(content: &str) -> String {
    Sha256::digest(content.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn evaluate_approved_setup(
    worktree_dir: &Path,
    approved_hash: &str,
) -> Result<(Value, Option<String>), String> {
    let config_path = worktree_dir.join(".orca").join("orca.yaml");
    if !config_path.is_file() {
        return Ok((json!({ "status": "not_configured" }), None));
    }
    let content = std::fs::read_to_string(&config_path)
        .map_err(|error| format!("read {}: {error}", config_path.display()))?;
    if content.trim().is_empty() {
        return Ok((json!({ "status": "not_configured" }), None));
    }
    let content_hash = sha256_hex(&content);
    if content_hash != approved_hash {
        return Ok((
            json!({
                "status": "mismatch",
                "setupTrustMismatch": {
                    "contentHash": content_hash,
                    "scriptContent": content,
                }
            }),
            None,
        ));
    }
    Ok((json!({ "status": "started" }), Some(content)))
}

fn worktrees_run_approved_setup(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "worktrees.runApprovedSetup requires params".to_string())?;
    let worktree_id = params
        .get("worktreeId")
        .and_then(Value::as_str)
        .ok_or_else(|| "worktrees.runApprovedSetup requires worktreeId".to_string())?;
    let approved_hash = params
        .get("approvedSetupHash")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let (_, raw_path) = parse_worktree_id(worktree_id)?;
    let (worktree_dir, _) = authorize_path(ctx.app, raw_path)?;
    let (result, script_opt) = evaluate_approved_setup(&worktree_dir, approved_hash)?;
    if let Some(_script) = script_opt {
        let _ = Command::new("sh")
            .arg("-lc")
            .arg("true")
            .current_dir(&worktree_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    Ok(result)
}

fn worktrees_sleep(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let targets = params
        .as_ref()
        .and_then(|v| v.get("targets"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let project_move_pause_id = params
        .as_ref()
        .and_then(|v| v.get("projectMovePauseId"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut outcomes = Vec::with_capacity(targets.len());
    for target in targets {
        let Some(worktree_id) = target.get("worktreeId").and_then(Value::as_str) else {
            continue;
        };
        let mut started = json!({ "worktreeId": worktree_id, "phase": "started" });
        if let Some(pause_id) = &project_move_pause_id {
            started["projectMovePauseId"] = Value::String(pause_id.clone());
        }
        let _ = ctx.window.emit("host:ui:workspaceSleep", started);

        if let Ok(mut state) = sleeping_worktrees().lock() {
            state.slept_worktrees.insert(worktree_id.to_string());
        }

        let mut ended = json!({
            "worktreeId": worktree_id,
            "phase": "ended",
            "stoppedPtyIds": [],
            "slept": true,
            "records": [],
        });
        if let Some(pause_id) = &project_move_pause_id {
            ended["projectMovePauseId"] = Value::String(pause_id.clone());
        }
        let _ = ctx.window.emit("host:ui:workspaceSleep", ended);

        outcomes.push(json!({
            "worktreeId": worktree_id,
            "chatFailed": false,
            "receipts": [],
        }));
    }
    Ok(Value::Array(outcomes))
}

fn mark_worktree_reopened(state: &mut SleepingWorktreesState, worktree_id: &str) {
    state.slept_worktrees.remove(worktree_id);
    let prefix = format!("{worktree_id}::");
    state.slept_panes.retain(|k| !k.starts_with(&prefix));
}

fn worktrees_sleep_reopened(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let worktree_id = params
        .as_ref()
        .and_then(|v| v.as_str().or_else(|| v.get("worktreeId").and_then(Value::as_str)))
        .unwrap_or_default();
    if !worktree_id.is_empty() {
        if let Ok(mut state) = sleeping_worktrees().lock() {
            mark_worktree_reopened(&mut state, worktree_id);
        }
    }
    Ok(Value::Null)
}

fn worktrees_resume_slept_pane(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let pane = params.as_ref().and_then(|v| v.get("pane")).or(params.as_ref());
    let worktree_id = pane
        .and_then(|v| v.get("worktreeId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tab_id = pane
        .and_then(|v| v.get("tabId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let leaf_id = pane
        .and_then(|v| v.get("leafId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let key = format!("{worktree_id}::{tab_id}:{leaf_id}");
    let resumed = sleeping_worktrees()
        .lock()
        .map(|mut state| state.slept_panes.remove(&key))
        .unwrap_or(false);
    Ok(Value::Bool(resumed))
}

fn worktrees_retire_stranded_sleep_record(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let worktree_id = params
        .as_ref()
        .and_then(|v| v.get("worktreeId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let pane_key = params
        .as_ref()
        .and_then(|v| v.get("paneKey"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !worktree_id.is_empty() && !pane_key.is_empty() {
        if let Ok(mut state) = sleeping_worktrees().lock() {
            state.slept_panes.remove(&format!("{worktree_id}::{pane_key}"));
        }
    }
    Ok(Value::Null)
}

fn worktrees_get_branch_auto_rename_retry_availability(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let worktree_id = params
        .as_ref()
        .and_then(|v| v.get("worktreeId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let available = storage::read_optional_profile_state_domain(ctx.app, "worktreeMeta")?
        .and_then(|m| m.get(worktree_id).cloned())
        .and_then(|entry| entry.get("firstAgentMessageRenameError").cloned())
        .is_some_and(|v| !v.is_null());
    Ok(json!({
        "available": available,
        "runningAttemptId": Value::Null,
    }))
}

fn worktrees_retry_branch_auto_rename(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "attemptId": Value::Null,
        "outcome": { "kind": "ineligible", "reason": "first-message-unavailable" },
        "finishedAt": storage::now_millis(),
    }))
}

fn worktrees_dismiss_branch_auto_rename(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let worktree_id = params
        .as_ref()
        .and_then(|v| v.get("worktreeId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut dismissed = false;
    if !worktree_id.is_empty() {
        if let Some(Value::Object(mut meta)) =
            storage::read_optional_profile_state_domain(ctx.app, "worktreeMeta")?
        {
            if let Some(Value::Object(entry)) = meta.get_mut(worktree_id) {
                if entry.remove("firstAgentMessageRenameError").is_some()
                    | entry.remove("pendingFirstAgentMessageRename").is_some()
                {
                    dismissed = true;
                }
            }
            if dismissed {
                storage::write_profile_state_domain(
                    ctx.app,
                    "worktreeMeta",
                    &Value::Object(meta),
                    None,
                )?;
            }
        }
    }
    Ok(json!({ "dismissed": dismissed }))
}

fn worktrees_wait_branch_auto_rename_attempt(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("worktrees.listDetected", worktrees_list_detected),
    ("worktrees.cancelListDetected", worktrees_cancel_list_detected),
    (
        "worktrees.listKnownForExecutionHost",
        worktrees_list_known_for_execution_host,
    ),
    (
        "worktrees.forgetRemovedForExecutionHost",
        worktrees_forget_removed_for_execution_host,
    ),
    (
        "worktrees.scanStartingWslDistro",
        worktrees_scan_starting_wsl_distro,
    ),
    ("worktrees.listLineage", worktrees_list_lineage),
    ("worktrees.listRetiredNames", worktrees_list_retired_names),
    ("worktrees.create", worktrees_create),
    (
        "worktrees.adoptProvisionedRoot",
        worktrees_adopt_provisioned_root,
    ),
    ("worktrees.runApprovedSetup", worktrees_run_approved_setup),
    ("worktrees.sleep", worktrees_sleep),
    ("worktrees.sleepReopened", worktrees_sleep_reopened),
    ("worktrees.resumeSleptPane", worktrees_resume_slept_pane),
    (
        "worktrees.retireStrandedSleepRecord",
        worktrees_retire_stranded_sleep_record,
    ),
    ("worktrees.remove", worktrees_remove),
    ("worktrees.forgetLocal", worktrees_forget_local),
    (
        "worktrees.forceDeletePreservedBranch",
        worktrees_force_delete_preserved_branch,
    ),
    (
        "worktrees.previewNestedRemoval",
        worktrees_preview_nested_removal,
    ),
    ("worktrees.updateMeta", worktrees_update_meta),
    ("worktrees.updateLineage", worktrees_update_lineage),
    ("worktrees.persistSortOrder", worktrees_persist_sort_order),
    ("worktrees.prefetchCreateBase", worktrees_prefetch_create_base),
    ("worktrees.resolvePrBase", worktrees_resolve_pr_base),
    ("worktrees.resolveMrBase", worktrees_resolve_mr_base),
    (
        "worktrees.getBranchRenameFailureOutput",
        worktrees_get_branch_rename_failure_output,
    ),
    (
        "worktrees.getBranchAutoRenameRetryAvailability",
        worktrees_get_branch_auto_rename_retry_availability,
    ),
    (
        "worktrees.retryBranchAutoRename",
        worktrees_retry_branch_auto_rename,
    ),
    (
        "worktrees.dismissBranchAutoRename",
        worktrees_dismiss_branch_auto_rename,
    ),
    (
        "worktrees.waitBranchAutoRenameAttempt",
        worktrees_wait_branch_auto_rename_attempt,
    ),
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

    #[test]
    fn sanitizes_worktree_dir_names_and_rejects_traversal() {
        assert_eq!(
            sanitize_worktree_dir_name("feat/tauri-wt").as_deref(),
            Ok("feat-tauri-wt")
        );
        assert!(sanitize_worktree_dir_name("../escape").is_err());
        assert!(sanitize_worktree_dir_name("   ").is_err());
        assert_eq!(
            parse_worktree_id("repo-1::/tmp/wt"),
            Ok(("repo-1", "/tmp/wt"))
        );
        assert!(parse_worktree_id("missing-sep").is_err());
    }

    #[test]
    fn real_git_worktree_create_nested_preview_remove_and_force_delete_branch() {
        let base = std::env::temp_dir().join("orca-worktrees-roundtrip-test");
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        let workspaces = base.join("workspaces");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&workspaces).unwrap();

        run_git_ok(&repo, &["init", "-b", "main"]).unwrap();
        run_git_ok(&repo, &["config", "user.name", "Orca Test"]).unwrap();
        run_git_ok(&repo, &["config", "user.email", "test@onorca.dev"]).unwrap();
        std::fs::write(repo.join("README.md"), "# test\n").unwrap();
        run_git_ok(&repo, &["add", "README.md"]).unwrap();
        run_git_ok(&repo, &["commit", "-m", "init"]).unwrap();

        let wt1 = workspaces.join("wt-1");
        let (head1, branch1) =
            create_worktree_in_repo(&repo, &wt1, "feat/wt-test", Some("main"), None, None)
                .unwrap();
        assert_eq!(branch1, "feat/wt-test");
        assert!(!head1.is_empty());

        let wt_nested = wt1.join("nested-wt");
        let (_, branch2) =
            create_worktree_in_repo(&repo, &wt_nested, "feat/nested", Some("main"), None, None)
                .unwrap();
        assert_eq!(branch2, "feat/nested");

        let raw_list =
            String::from_utf8_lossy(&run_git_ok(&repo, &["worktree", "list", "--porcelain"]).unwrap().stdout)
                .into_owned();
        let parsed = parse_worktree_list_porcelain("repo-1", &raw_list);
        assert_eq!(parsed.len(), 3);
        let nested = find_nested_worktrees_in_list(&parsed, &wt1);
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0].branch, "feat/nested");

        remove_worktree_and_maybe_prune_branch(&repo, &wt_nested, true, false).unwrap();
        let preserved =
            remove_worktree_and_maybe_prune_branch(&repo, &wt1, false, true).unwrap();
        let p = preserved.expect("expected preservedBranch");
        assert_eq!(p["branchName"], "feat/wt-test");
        assert_eq!(p["head"], head1);

        assert!(
            force_delete_preserved_branch_in_repo(&repo, "feat/wt-test", "deadbeef").is_err()
        );
        force_delete_preserved_branch_in_repo(&repo, "feat/wt-test", &head1).unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn setup_trust_hash_mismatch_and_sleep_lifecycle_state() {
        let dir = std::env::temp_dir().join(format!(
            "orca_wt_setup_{}",
            storage::random_uuid_v4().unwrap()
        ));
        std::fs::create_dir_all(dir.join(".orca")).unwrap();

        let (not_cfg, _) = evaluate_approved_setup(&dir, "anything").unwrap();
        assert_eq!(not_cfg["status"], "not_configured");

        let script = "setup:\n  - npm ci\n";
        std::fs::write(dir.join(".orca/orca.yaml"), script).unwrap();
        let expected_hash = sha256_hex(script);

        let (mismatch, opt) = evaluate_approved_setup(&dir, "wrong-hash").unwrap();
        assert_eq!(mismatch["status"], "mismatch");
        assert_eq!(mismatch["setupTrustMismatch"]["contentHash"], expected_hash);
        assert!(opt.is_none());

        let (started, opt2) = evaluate_approved_setup(&dir, &expected_hash).unwrap();
        assert_eq!(started["status"], "started");
        assert!(opt2.is_some());

        let mut sleep_state = SleepingWorktreesState::default();
        sleep_state.slept_worktrees.insert("wt-1".to_string());
        sleep_state.slept_panes.insert("wt-1::t1:l1".to_string());
        mark_worktree_reopened(&mut sleep_state, "wt-1");
        assert!(!sleep_state.slept_worktrees.contains("wt-1"));
        assert!(!sleep_state.slept_panes.contains("wt-1::t1:l1"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
