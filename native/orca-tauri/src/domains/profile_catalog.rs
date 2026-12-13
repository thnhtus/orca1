//! Profile-state catalog primitives shared by `projectGroups`, `folderWorkspaces` and `repos`:
//! row reads, uuid/timestamp, execution-host identity and folder path status.
//! `build.rs` turns every file here into a module, hence the empty `ROUTES`.

use super::api::Routes;
use crate::storage;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const ROUTES: Routes = &[];

pub const LOCAL_EXECUTION_HOST_ID: &str = "local";

pub fn now_ms() -> f64 {
    storage::now_millis() as f64
}

pub fn random_id() -> Result<String, String> {
    storage::random_uuid_v4()
}

/// A missing domain is an empty catalog, not a failure.
pub fn read_rows(app: &tauri::AppHandle, domain: &str) -> Result<Vec<Value>, String> {
    match storage::read_optional_profile_state_domain(app, domain)? {
        Some(Value::Array(rows)) => Ok(rows),
        Some(_) => Err(format!("profile state domain '{domain}' is not an array")),
        None => Ok(Vec::new()),
    }
}

pub fn object_of<'a>(
    params: &'a Option<Value>,
    method: &str,
) -> Result<&'a Map<String, Value>, String> {
    params
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{method} requires an object"))
}

pub fn required_text(map: &Map<String, Value>, key: &str, method: &str) -> Result<String, String> {
    trimmed_text(map, key).ok_or_else(|| format!("{method} requires a non-empty '{key}'"))
}

pub fn trimmed_text(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// `null`, missing and empty all read as "no value", matching the renderer's optional fields.
pub fn nullable_text(map: &Map<String, Value>, key: &str) -> Option<String> {
    trimmed_text(map, key)
}

pub fn normalize_name(raw: Option<&str>, fallback: &str) -> String {
    match raw.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => name.to_string(),
        None => fallback.to_string(),
    }
}

/// `encodeURIComponent` for the characters that can appear in SSH target/connection ids.
pub fn encode_host_part(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let ch = char::from(byte);
        if ch.is_ascii_alphanumeric() || "-_.!~*'()".contains(ch) {
            encoded.push(ch);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub fn is_execution_host_id(candidate: &str) -> bool {
    if candidate == LOCAL_EXECUTION_HOST_ID {
        return true;
    }
    let rest = candidate
        .strip_prefix("ssh:")
        .or_else(|| candidate.strip_prefix("runtime:"));
    matches!(rest, Some(rest) if !rest.is_empty() && !rest.contains('|'))
}

/// Mirrors `getRepoExecutionHostId`: a valid explicit host wins, else the legacy connection id.
pub fn repo_execution_host_id(repo: &Value) -> String {
    let explicit = repo
        .get("executionHostId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| is_execution_host_id(id));
    if let Some(explicit) = explicit {
        return explicit.to_string();
    }
    match repo
        .get("connectionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        Some(connection) => format!("ssh:{}", encode_host_part(connection)),
        None => LOCAL_EXECUTION_HOST_ID.to_string(),
    }
}

/// Mirrors `isPathInsideOrEqual`, which decides whether a folder belongs to a repo.
pub fn is_path_inside_or_equal(root: &str, candidate: &str) -> bool {
    let root = root.trim_end_matches(['/', '\\']);
    let candidate = candidate.trim_end_matches(['/', '\\']);
    if root.is_empty() || candidate.is_empty() {
        return false;
    }
    if candidate == root {
        return true;
    }
    let Some(rest) = candidate.strip_prefix(root) else {
        return false;
    };
    rest.starts_with('/') || rest.starts_with('\\')
}

/// Local-only path probe. Remote or ambiguous connections never touch the local filesystem.
pub fn local_folder_path_status(path: &str) -> Value {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return status_value(path, false, Some("missing"));
    }
    match std::fs::metadata(Path::new(trimmed)) {
        Ok(metadata) if metadata.is_dir() => status_value(path, true, None),
        Ok(_) => status_value(path, false, Some("not-directory")),
        Err(error) if is_missing_path_error(&error) => status_value(path, false, Some("missing")),
        Err(_) => status_value(path, false, Some("unavailable")),
    }
}

fn is_missing_path_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

pub fn status_value(path: &str, exists: bool, reason: Option<&str>) -> Value {
    match reason {
        Some(reason) => json!({ "path": path, "exists": exists, "reason": reason }),
        None => json!({ "path": path, "exists": exists }),
    }
}

/// Mirrors `folderWorkspacePathRefusal`, so callers refuse with the same tokens the UI maps.
pub fn path_refusal(status: &Value) -> Option<String> {
    if status
        .get("exists")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }
    let path = status
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reason = status
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let prefix = match reason {
        "missing" => "folder_workspace_path_missing",
        "not-directory" => "folder_workspace_path_not_directory",
        "ambiguous-connection" => "folder_workspace_connection_ambiguous",
        _ => "folder_workspace_path_unavailable",
    };
    Some(format!("{prefix}:{path}"))
}
