use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

const SNAPSHOT_FILE_NAME: &str = "orca-workspace-space-analysis.json";
const SNAPSHOT_VERSION: i64 = 2;

/// Mirrors `isPersistableWorktreeRow` in
/// `src/main/workspaces/space-analysis/workspace-space-analysis-snapshot.ts`. A row missing any
/// of these fields cannot be rendered, so the whole snapshot is treated as stale.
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
        // Electron accepts `undefined` (absent in JSON) or a string; `null` fails its typeof check.
        && match object.get("executionHostId") {
            None => true,
            Some(value) => value.is_string(),
        }
        && is_string("status")
        && is_number("sizeBytes")
        && is_number("reclaimableBytes")
        && object.get("topLevelItems").is_some_and(Value::is_array)
}

/// Mirrors `parseSnapshot`: a version bump or a malformed row invalidates the cache rather than
/// handing the renderer half an analysis.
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
    if analysis_object.get("repos").is_none_or(|repos| !repos.is_array()) {
        return None;
    }
    let worktrees = analysis_object
        .get("worktrees")
        .and_then(Value::as_array)?;
    if !worktrees.iter().all(is_persistable_worktree_row) {
        return None;
    }
    Some(analysis.clone())
}

fn workspace_space_get_cached_analysis(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    // Electron answered every read/parse failure with null: losing the snapshot only costs a
    // rescan, so this route must never turn a missing cache into a transport error.
    let Ok(directory) = storage::profile_storage_dir(ctx.app) else {
        return Ok(Value::Null);
    };
    let Ok(contents) = std::fs::read_to_string(directory.join(SNAPSHOT_FILE_NAME)) else {
        return Ok(Value::Null);
    };
    let Ok(snapshot) = serde_json::from_str::<Value>(&contents) else {
        return Ok(Value::Null);
    };
    Ok(parse_snapshot(&snapshot).unwrap_or(Value::Null))
}

pub const ROUTES: Routes = &[(
    "workspaceSpace.getCachedAnalysis",
    workspace_space_get_cached_analysis,
)];
