use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{Emitter, Manager};

const SNAPSHOT_FILE_NAME: &str = "orca-workspace-space-analysis.json";
const SNAPSHOT_VERSION: i64 = 2;

fn active_cancel_flag() -> &'static Mutex<Option<Arc<AtomicBool>>> {
    static FLAG: OnceLock<Mutex<Option<Arc<AtomicBool>>>> = OnceLock::new();
    FLAG.get_or_init(|| Mutex::new(None))
}

fn dir_size_and_top_items(path: &Path, cancel: &AtomicBool) -> (u64, u64, Vec<Value>, u64, u64) {
    let mut total_bytes: u64 = 0;
    let mut skipped: u64 = 0;
    let mut top_items: Vec<(u64, Value)> = Vec::new();
    let Ok(entries) = fs::read_dir(path) else {
        return (0, 1, Vec::new(), 0, 0);
    };

    for entry in entries.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let item_path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(meta) = fs::symlink_metadata(&item_path) else {
            skipped += 1;
            continue;
        };
        let (kind, item_size) = if meta.file_type().is_symlink() {
            ("symlink", meta.len())
        } else if meta.is_dir() {
            let mut sub_bytes = 0_u64;
            let mut stack = vec![item_path.clone()];
            while let Some(cur) = stack.pop() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(sub_entries) = fs::read_dir(&cur) else {
                    skipped += 1;
                    continue;
                };
                for se in sub_entries.flatten() {
                    let sp = se.path();
                    match fs::symlink_metadata(&sp) {
                        Ok(sm) if sm.is_dir() && !sm.file_type().is_symlink() => stack.push(sp),
                        Ok(sm) => sub_bytes = sub_bytes.saturating_add(sm.len()),
                        Err(_) => skipped += 1,
                    }
                }
            }
            ("directory", sub_bytes)
        } else if meta.is_file() {
            ("file", meta.len())
        } else {
            ("other", 0)
        };
        total_bytes = total_bytes.saturating_add(item_size);
        top_items.push((
            item_size,
            json!({
                "name": name,
                "path": item_path.to_string_lossy().to_string(),
                "kind": kind,
                "sizeBytes": item_size,
            }),
        ));
    }

    top_items.sort_by_key(|a| std::cmp::Reverse(a.0));
    let keep = 20;
    let omitted_count = top_items.len().saturating_sub(keep) as u64;
    let omitted_bytes: u64 = top_items.iter().skip(keep).map(|(sz, _)| *sz).sum();
    let kept: Vec<Value> = top_items.into_iter().take(keep).map(|(_, v)| v).collect();
    (total_bytes, skipped, kept, omitted_count, omitted_bytes)
}

/// Mirrors `isPersistableWorktreeRow`: missing fields treat the snapshot as stale.
fn is_persistable_worktree_row(row: &Value) -> bool {
    let Some(object) = row.as_object() else {
        return false;
    };
    let is_string = |key: &str| object.get(key).is_some_and(Value::is_string);
    let is_number = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_f64)
            .is_some_and(f64::is_finite)
    };
    is_string("worktreeId")
        && is_string("repoId")
        && match object.get("executionHostId") {
            None => true,
            Some(value) => value.is_string(),
        }
        && is_string("status")
        && is_number("sizeBytes")
        && is_number("reclaimableBytes")
        && object.get("topLevelItems").is_some_and(Value::is_array)
}

fn parse_snapshot(snapshot: &Value) -> Option<Value> {
    let object = snapshot.as_object()?;
    if object.get("version").and_then(Value::as_i64) != Some(SNAPSHOT_VERSION) {
        return None;
    }
    let analysis = object.get("analysis")?;
    let analysis_object = analysis.as_object()?;
    let is_number = |key: &str| {
        analysis_object
            .get(key)
            .and_then(Value::as_f64)
            .is_some_and(f64::is_finite)
    };
    if !is_number("scannedAt") || !is_number("totalSizeBytes") {
        return None;
    }
    if analysis_object
        .get("repos")
        .is_none_or(|repos| !repos.is_array())
    {
        return None;
    }
    let worktrees = analysis_object.get("worktrees").and_then(Value::as_array)?;
    if !worktrees.iter().all(is_persistable_worktree_row) {
        return None;
    }
    Some(analysis.clone())
}

fn workspace_space_get_cached_analysis(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let Ok(directory) = storage::profile_storage_dir(ctx.app) else {
        return Ok(Value::Null);
    };
    let Ok(contents) = fs::read_to_string(directory.join(SNAPSHOT_FILE_NAME)) else {
        return Ok(Value::Null);
    };
    let Ok(snapshot) = serde_json::from_str::<Value>(&contents) else {
        return Ok(Value::Null);
    };
    Ok(parse_snapshot(&snapshot).unwrap_or(Value::Null))
}

fn workspace_space_analyze(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = active_cancel_flag().lock() {
        if let Some(prev) = slot.replace(cancel.clone()) {
            prev.store(true, Ordering::Relaxed);
        }
    }

    let scan_id = catalog::random_id().unwrap_or_else(|_| "scan".to_string());
    let started_at = catalog::now_ms();
    let repos = catalog::read_rows(ctx.app, "repos").unwrap_or_default();
    let worktrees_meta = catalog::read_rows(ctx.app, "worktreeMeta").unwrap_or_default();

    let mut repo_map: HashMap<String, Value> = HashMap::new();
    for r in &repos {
        if let Some(id) = r.get("id").and_then(Value::as_str) {
            repo_map.insert(id.to_string(), r.clone());
        }
    }

    let mut worktrees = Vec::new();
    let mut repo_totals: HashMap<String, (u64, u64, u64)> = HashMap::new();
    let mut total_size: u64 = 0;

    let _ = ctx.window.emit(
        "host:workspaceSpace:progress",
        json!({
            "scanId": scan_id,
            "state": "running",
            "startedAt": started_at,
            "updatedAt": catalog::now_ms(),
            "totalRepoCount": repos.len(),
            "scannedRepoCount": 0,
            "totalWorktreeCount": worktrees_meta.len(),
            "scannedWorktreeCount": 0,
            "currentRepoDisplayName": Value::Null,
            "currentWorktreeDisplayName": Value::Null,
        }),
    );

    for (idx, wt) in worktrees_meta.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let wt_id = wt
            .get("worktreeId")
            .or_else(|| wt.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let repo_id = wt.get("repoId").and_then(Value::as_str).unwrap_or("");
        let wt_path = wt.get("path").and_then(Value::as_str).unwrap_or("");
        if wt_id.is_empty() || repo_id.is_empty() || wt_path.is_empty() {
            continue;
        }
        let repo = repo_map.get(repo_id);
        let repo_name = repo
            .and_then(|r| r.get("displayName").and_then(Value::as_str))
            .unwrap_or(repo_id);
        let repo_path = repo
            .and_then(|r| r.get("path").and_then(Value::as_str))
            .unwrap_or("");
        let p = Path::new(wt_path);
        let (status, size_bytes, skipped, top_items, omitted_count, omitted_bytes) = if !p.exists()
        {
            ("missing", 0, 0, Vec::new(), 0, 0)
        } else {
            let (sz, sk, items, oc, ob) = dir_size_and_top_items(p, &cancel);
            ("ok", sz, sk, items, oc, ob)
        };
        total_size = total_size.saturating_add(size_bytes);
        let entry = repo_totals.entry(repo_id.to_string()).or_insert((0, 0, 0));
        entry.0 += 1;
        if status == "ok" {
            entry.1 += 1;
        }
        entry.2 = entry.2.saturating_add(size_bytes);

        let now = catalog::now_ms();
        worktrees.push(json!({
            "worktreeId": wt_id,
            "repoId": repo_id,
            "executionHostId": catalog::LOCAL_EXECUTION_HOST_ID,
            "repoDisplayName": repo_name,
            "repoPath": repo_path,
            "displayName": wt.get("displayName").and_then(Value::as_str).unwrap_or(wt_id),
            "path": wt_path,
            "branch": wt.get("branch").and_then(Value::as_str).unwrap_or(""),
            "isMainWorktree": wt_path == repo_path,
            "isRemote": false,
            "isSparse": false,
            "canDelete": wt_path != repo_path,
            "lastActivityAt": now,
            "status": status,
            "error": Value::Null,
            "scannedAt": now,
            "sizeBytes": size_bytes,
            "reclaimableBytes": 0,
            "skippedEntryCount": skipped,
            "topLevelItems": top_items,
            "omittedTopLevelItemCount": omitted_count,
            "omittedTopLevelSizeBytes": omitted_bytes,
        }));
        if idx % 4 == 0 {
            let _ = ctx.window.emit(
                "host:workspaceSpace:progress",
                json!({
                    "scanId": scan_id,
                    "state": "running",
                    "startedAt": started_at,
                    "updatedAt": catalog::now_ms(),
                    "totalRepoCount": repos.len(),
                    "scannedRepoCount": idx.min(repos.len()),
                    "totalWorktreeCount": worktrees_meta.len(),
                    "scannedWorktreeCount": idx + 1,
                    "currentRepoDisplayName": repo_name,
                    "currentWorktreeDisplayName": wt_id,
                }),
            );
        }
    }

    if let Ok(mut slot) = active_cancel_flag().lock() {
        if slot
            .as_ref()
            .map(|c| Arc::ptr_eq(c, &cancel))
            .unwrap_or(false)
        {
            *slot = None;
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(json!({ "ok": false, "cancelled": true }));
    }

    let repo_summaries: Vec<Value> = repos
        .iter()
        .filter_map(|r| {
            let id = r.get("id").and_then(Value::as_str)?;
            let (wc, sc, tot) = repo_totals.get(id).copied().unwrap_or((0, 0, 0));
            Some(json!({
                "repoId": id,
                "executionHostId": catalog::repo_execution_host_id(r),
                "displayName": r.get("displayName").and_then(Value::as_str).unwrap_or(id),
                "path": r.get("path").and_then(Value::as_str).unwrap_or(""),
                "isRemote": false,
                "worktreeCount": wc,
                "scannedWorktreeCount": sc,
                "unavailableWorktreeCount": wc.saturating_sub(sc),
                "totalSizeBytes": tot,
                "reclaimableBytes": 0,
                "error": Value::Null,
            }))
        })
        .collect();

    let analysis = json!({
        "scannedAt": catalog::now_ms(),
        "totalSizeBytes": total_size,
        "reclaimableBytes": 0,
        "worktreeCount": worktrees.len(),
        "scannedWorktreeCount": worktrees.len(),
        "unavailableWorktreeCount": 0,
        "repos": repo_summaries,
        "worktrees": worktrees,
    });

    if let Ok(directory) = storage::profile_storage_dir(ctx.app) {
        let snapshot = json!({ "version": SNAPSHOT_VERSION, "analysis": analysis });
        let _ = fs::write(
            directory.join(SNAPSHOT_FILE_NAME),
            serde_json::to_string_pretty(&snapshot).unwrap_or_default(),
        );
    }

    Ok(json!({ "ok": true, "analysis": analysis }))
}

fn workspace_space_cancel(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let cancelled = if let Ok(slot) = active_cancel_flag().lock() {
        if let Some(ref flag) = *slot {
            flag.store(true, Ordering::Relaxed);
            true
        } else {
            false
        }
    } else {
        false
    };
    Ok(Value::Bool(cancelled))
}

fn emit_to_window(app: &tauri::AppHandle, label: &str, event: &str, payload: Value) -> bool {
    if let Some(window) = app.get_webview_window(label) {
        return window.emit(event, payload).is_ok();
    }
    false
}

fn workspace_space_open_window(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    crate::popout_windows::open_space(ctx.app).map_err(|error| error.clone())?;
    Ok(Value::Null)
}

fn workspace_space_publish_window_state(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let state = params
        .and_then(|p| p.get("state").cloned())
        .unwrap_or(Value::Null);
    let _ = emit_to_window(
        ctx.app,
        crate::popout_windows::SPACE_LABEL,
        "host:workspaceSpace:windowState",
        state,
    );
    Ok(Value::Null)
}

fn workspace_space_request_window_state(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let _ = emit_to_window(
        ctx.app,
        "main",
        "host:workspaceSpace:windowStateRequested",
        Value::Null,
    );
    Ok(Value::Null)
}

fn workspace_space_reveal_worktree(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let payload = params.unwrap_or_else(|| json!({}));
    let _ = emit_to_window(
        ctx.app,
        "main",
        "host:workspaceSpace:revealWorktree",
        payload,
    );
    Ok(Value::Null)
}

fn workspace_space_request_worktree_refresh(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let _ = emit_to_window(
        ctx.app,
        "main",
        "host:workspaceSpace:worktreeRefreshRequested",
        Value::Null,
    );
    Ok(Value::Null)
}

fn workspace_space_request_issue_refresh(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let payload = params.unwrap_or_else(|| json!({}));
    let _ = emit_to_window(
        ctx.app,
        "main",
        "host:workspaceSpace:issueRefreshRequested",
        payload,
    );
    Ok(Value::Null)
}

fn workspace_space_publish_window_analysis(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let analysis = params
        .and_then(|p| p.get("analysis").cloned())
        .unwrap_or(Value::Null);
    let _ = emit_to_window(
        ctx.app,
        "main",
        "host:workspaceSpace:windowAnalysis",
        analysis,
    );
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("workspaceSpace.analyze", workspace_space_analyze),
    (
        "workspaceSpace.getCachedAnalysis",
        workspace_space_get_cached_analysis,
    ),
    ("workspaceSpace.cancel", workspace_space_cancel),
    ("workspaceSpace.openWindow", workspace_space_open_window),
    (
        "workspaceSpace.publishWindowState",
        workspace_space_publish_window_state,
    ),
    (
        "workspaceSpace.requestWindowState",
        workspace_space_request_window_state,
    ),
    (
        "workspaceSpace.revealWorktree",
        workspace_space_reveal_worktree,
    ),
    (
        "workspaceSpace.requestWorktreeRefresh",
        workspace_space_request_worktree_refresh,
    ),
    (
        "workspaceSpace.requestIssueRefresh",
        workspace_space_request_issue_refresh,
    ),
    (
        "workspaceSpace.publishWindowAnalysis",
        workspace_space_publish_window_analysis,
    ),
];
