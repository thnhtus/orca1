use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const CLEANUP_CACHE_FILE: &str = "orca-workspace-cleanup-scan.json";
const CLASSIFIER_VERSION: i64 = 2;

static CANCELLED_SCANS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static PRUNE_BATCHES: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();

fn cancelled_scans() -> &'static Mutex<HashSet<String>> {
    CANCELLED_SCANS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn prune_batches() -> &'static Mutex<HashMap<String, Vec<String>>> {
    PRUNE_BATCHES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cleanup_snapshot_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(storage::profile_storage_dir(app)?.join(CLEANUP_CACHE_FILE))
}

fn git_worktree_status(path: &Path) -> (Option<bool>, Option<usize>, Option<String>) {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["status", "--porcelain"])
        .output()
    else {
        return (None, None, None);
    };
    if !out.status.success() {
        return (None, None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let dirty_count = text.lines().filter(|l| !l.trim().is_empty()).count();
    let branch = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    (Some(dirty_count == 0), Some(dirty_count), branch)
}

fn dir_modified_millis(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn workspace_cleanup_scan(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let scan_id = params
        .as_ref()
        .and_then(|v| v.get("scanId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let filter_wt = params
        .as_ref()
        .and_then(|v| v.get("worktreeId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let targeted = filter_wt.is_some()
        || params
            .as_ref()
            .and_then(|v| v.get("worktreeIds"))
            .and_then(Value::as_array)
            .is_some();

    let repos = match storage::read_optional_profile_state_domain(ctx.app, "repos")? {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let dismissals = storage::read_optional_profile_state_domain(ctx.app, "ui")?
        .and_then(|ui| ui.pointer("/workspaceCleanup/dismissals").cloned())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let now = storage::now_millis();
    let mut candidates = Vec::new();
    let mut worktree_targets = Vec::new();

    for repo in repos {
        let is_remote = repo
            .get("connectionId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
        if is_remote {
            continue;
        }
        let Some(repo_id) = repo.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(repo_path) = repo.get("path").and_then(Value::as_str) else {
            continue;
        };
        let repo_name = repo
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(repo_path);

        if let Some(ref target) = filter_wt {
            if target != repo_id {
                continue;
            }
        }
        worktree_targets.push((
            repo_id.to_string(),
            repo_id.to_string(),
            repo_name.to_string(),
            repo_path.to_string(),
        ));
    }

    let total = worktree_targets.len();
    for (idx, (wt_id, repo_id, repo_name, wt_path_str)) in worktree_targets.iter().enumerate() {
        if let Some(ref sid) = scan_id {
            if cancelled_scans()
                .lock()
                .is_ok_and(|g| g.contains(sid))
            {
                break;
            }
        }
        let path = Path::new(wt_path_str);
        if !path.is_dir() {
            continue;
        }
        let (clean, dirty_count, branch) = git_worktree_status(path);
        let branch_name = branch.unwrap_or_else(|| "main".to_string());
        let last_activity = dir_modified_millis(path);
        let fingerprint = format!("{wt_id}:{dirty_count:?}:{branch_name}");
        let mut blockers = vec!["main-worktree"];
        if clean == Some(false) {
            blockers.push("dirty-files");
        }
        if dismissals.contains_key(wt_id) {
            blockers.push("dismissed");
        }
        candidates.push(json!({
            "worktreeId": wt_id,
            "repoId": repo_id,
            "repoName": repo_name,
            "connectionId": null,
            "displayName": repo_name,
            "branch": branch_name,
            "path": wt_path_str,
            "reasons": ["unchanged"],
            "blockers": blockers,
            "lastActivityAt": last_activity,
            "localContext": {
                "terminalTabCount": 0,
                "cleanEditorTabCount": 0,
                "browserTabCount": 0,
                "diffCommentCount": 0,
                "newestDiffCommentAt": null,
            },
            "git": {
                "clean": clean,
                "upstreamAhead": 0,
                "upstreamBehind": 0,
                "checkedAt": now,
                "dirtyFileCount": dirty_count,
            },
            "fingerprint": fingerprint,
        }));

        if let Some(ref sid) = scan_id {
            let _ = ctx.window.emit(
                "host:workspaceCleanup:scanProgress",
                json!({
                    "scanId": sid,
                    "scannedAt": now,
                    "candidates": candidates,
                    "errors": [],
                    "scannedWorktreeCount": idx + 1,
                    "totalWorktreeCount": total,
                    "candidateMode": "snapshot",
                }),
            );
        }
    }

    if let Some(ref sid) = scan_id {
        if let Ok(mut guard) = cancelled_scans().lock() {
            guard.remove(sid);
        }
    }

    let result = json!({
        "scannedAt": now,
        "candidates": candidates,
        "errors": [],
    });
    if !targeted {
        if let Ok(snapshot_path) = cleanup_snapshot_path(ctx.app) {
            if let Some(parent) = snapshot_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(serialized) = serde_json::to_string(&result) {
                let _ = std::fs::write(&snapshot_path, serialized);
            }
        }
    }
    to_host_value(result)
}

fn workspace_cleanup_cancel_scan(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(scan_id) = params
        .as_ref()
        .and_then(|v| v.get("scanId"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Bool(false));
    };
    if let Ok(mut guard) = cancelled_scans().lock() {
        guard.insert(scan_id.to_string());
    }
    Ok(Value::Bool(true))
}

fn workspace_cleanup_get_cached_scan(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let path = cleanup_snapshot_path(ctx.app)?;
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Ok(Value::Null);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Ok(Value::Null);
    };
    Ok(parsed)
}

pub(crate) fn apply_cleanup_dismissals(ui_doc: &mut Value, args: &Value) {
    let Some(ui_obj) = ui_doc.as_object_mut() else {
        return;
    };
    let mut dismissals = ui_obj
        .get("workspaceCleanup")
        .and_then(|wc| wc.get("dismissals"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if let Some(Value::Array(removed)) = args.get("removedWorktreeIds") {
        let removed_set: HashSet<&str> = removed.iter().filter_map(Value::as_str).collect();
        dismissals.retain(|_, val| {
            val.get("worktreeId")
                .and_then(Value::as_str)
                .is_none_or(|wid| !removed_set.contains(wid))
        });
    }
    if let Some(Value::Array(restored)) = args.get("restoredDismissalKeys") {
        for key in restored.iter().filter_map(Value::as_str) {
            dismissals.remove(key);
        }
    }
    if let Some(Value::Array(items)) = args.get("dismissals") {
        for entry in items {
            if entry.get("classifierVersion").and_then(Value::as_i64) != Some(CLASSIFIER_VERSION) {
                continue;
            }
            let Some(wt_id) = entry.get("worktreeId").and_then(Value::as_str) else {
                continue;
            };
            let identity = match entry.get("executionHostId").and_then(Value::as_str) {
                Some(host) if !host.trim().is_empty() => format!("{host}::{wt_id}"),
                _ => wt_id.to_string(),
            };
            dismissals.insert(identity, entry.clone());
        }
    }

    let mut wc = ui_obj
        .get("workspaceCleanup")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    wc.insert("dismissals".to_string(), Value::Object(dismissals));
    ui_obj.insert("workspaceCleanup".to_string(), Value::Object(wc));
}

fn workspace_cleanup_dismiss(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(args) = params else {
        return Ok(Value::Null);
    };
    let mut ui_doc = storage::read_profile_state_domain(ctx.app, "ui")?;
    apply_cleanup_dismissals(&mut ui_doc, &args);
    storage::write_profile_state_domain(ctx.app, "ui", &ui_doc, None)?;
    Ok(Value::Null)
}

fn workspace_cleanup_clear_dismissals(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut ui_doc = storage::read_profile_state_domain(ctx.app, "ui")?;
    if let Some(ui_obj) = ui_doc.as_object_mut() {
        let mut wc = ui_obj
            .get("workspaceCleanup")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        wc.insert("dismissals".to_string(), Value::Object(Map::new()));
        ui_obj.insert("workspaceCleanup".to_string(), Value::Object(wc));
    }
    storage::write_profile_state_domain(ctx.app, "ui", &ui_doc, None)?;
    Ok(Value::Null)
}

fn workspace_cleanup_begin_prune_batch(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(batch_id) = params
        .as_ref()
        .and_then(|v| v.get("batchId"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        if let Ok(mut guard) = prune_batches().lock() {
            guard.entry(batch_id.to_string()).or_default();
        }
    }
    Ok(Value::Null)
}

fn workspace_cleanup_record_prune(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    if let (Some(batch_id), Some(wt_id)) = (
        params.get("batchId").and_then(Value::as_str),
        params.get("worktreeId").and_then(Value::as_str),
    ) {
        if let Ok(mut guard) = prune_batches().lock() {
            if let Some(list) = guard.get_mut(batch_id) {
                list.push(wt_id.to_string());
            }
        }
    }
    Ok(Value::Null)
}

fn workspace_cleanup_finish_prune_batch(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let Some(batch_id) = params
        .as_ref()
        .and_then(|v| v.get("batchId"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Null);
    };
    let pruned_ids = prune_batches()
        .lock()
        .ok()
        .and_then(|mut g| g.remove(batch_id))
        .unwrap_or_default();
    if !pruned_ids.is_empty() {
        if let Ok(path) = cleanup_snapshot_path(ctx.app) {
            if let Ok(raw) = std::fs::read_to_string(&path) {
                if let Ok(mut snapshot) = serde_json::from_str::<Value>(&raw) {
                    if let Some(Value::Array(cands)) = snapshot.get_mut("candidates") {
                        let set: HashSet<&str> = pruned_ids.iter().map(String::as_str).collect();
                        cands.retain(|c| {
                            c.get("worktreeId")
                                .and_then(Value::as_str)
                                .is_none_or(|id| !set.contains(id))
                        });
                    }
                    if let Ok(updated) = serde_json::to_string(&snapshot) {
                        let _ = std::fs::write(&path, updated);
                    }
                }
            }
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("workspaceCleanup.scan", workspace_cleanup_scan),
    ("workspaceCleanup.cancelScan", workspace_cleanup_cancel_scan),
    (
        "workspaceCleanup.getCachedScan",
        workspace_cleanup_get_cached_scan,
    ),
    ("workspaceCleanup.dismiss", workspace_cleanup_dismiss),
    (
        "workspaceCleanup.clearDismissals",
        workspace_cleanup_clear_dismissals,
    ),
    (
        "workspaceCleanup.beginRemovalSnapshotPruneBatch",
        workspace_cleanup_begin_prune_batch,
    ),
    (
        "workspaceCleanup.recordRemovalSnapshotPrune",
        workspace_cleanup_record_prune,
    ),
    (
        "workspaceCleanup.finishRemovalSnapshotPruneBatch",
        workspace_cleanup_finish_prune_batch,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_and_prunes_workspace_cleanup_dismissals() {
        let mut ui = json!({
            "workspaceCleanup": {
                "dismissals": {
                    "wt-old": { "worktreeId": "wt-old", "fingerprint": "f0", "classifierVersion": 2 }
                }
            }
        });
        apply_cleanup_dismissals(
            &mut ui,
            &json!({
                "removedWorktreeIds": ["wt-old"],
                "dismissals": [{
                    "worktreeId": "wt-1",
                    "dismissedAt": 123,
                    "fingerprint": "f1",
                    "classifierVersion": 2
                }]
            }),
        );
        let map = ui["workspaceCleanup"]["dismissals"].as_object().unwrap();
        assert!(!map.contains_key("wt-old"));
        assert!(map.contains_key("wt-1"));
    }
}
