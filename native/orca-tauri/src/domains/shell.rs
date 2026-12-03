use super::api::{to_host_value, Ctx, Routes};
use crate::os_shell;
use serde::Deserialize;
use std::path::Path;

const PATH_EXISTENCE_BATCH_MAX: usize = 128;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenLocalPathRequest {
    path: String,
    owner_host_id: Option<String>,
}

fn shell_open_url(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let Some(raw_url) = params
        .as_ref()
        .and_then(|value| value.get("url"))
        .and_then(serde_json::Value::as_str)
    else {
        return Ok(serde_json::Value::Null);
    };
    // Electron ignores malformed or non-http(s) URLs instead of throwing.
    if os_shell::validate_external_http_url(raw_url).is_err() {
        return Ok(serde_json::Value::Null);
    }
    os_shell::open_external_url(raw_url)?;
    Ok(serde_json::Value::Null)
}

fn shell_path_exists(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let path = params
        .as_ref()
        .and_then(|value| value.get("path"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "shell.pathExists requires a path string".to_string())?;
    to_host_value(Path::new(path).exists())
}

fn shell_paths_exist(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let raw_paths = params
        .as_ref()
        .and_then(|value| value.get("paths"))
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "Invalid path existence batch".to_string())?;
    if raw_paths.len() > PATH_EXISTENCE_BATCH_MAX {
        return Err("Invalid path existence batch".to_string());
    }
    let mut results = Vec::with_capacity(raw_paths.len());
    for entry in raw_paths {
        let Some(path) = entry.as_str() else {
            return Err("Invalid path existence batch".to_string());
        };
        results.push(serde_json::Value::Bool(Path::new(path).exists()));
    }
    Ok(serde_json::Value::Array(results))
}

fn open_in_file_manager_inner(path_str: &str, owner_host_id: Option<&str>) -> serde_json::Value {
    if owner_host_id != Some("local") {
        return serde_json::json!({ "ok": false, "reason": "remote-runtime-unsupported" });
    }
    let path = Path::new(path_str);
    if !path.is_absolute() {
        return serde_json::json!({ "ok": false, "reason": "not-absolute" });
    }
    if !path.exists() {
        return serde_json::json!({ "ok": false, "reason": "not-found" });
    }
    let result = if path.is_dir() {
        os_shell::open_path_in_default_app(path)
    } else {
        os_shell::reveal_in_file_manager(path)
    };
    match result {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(_) => serde_json::json!({ "ok": false, "reason": "launch-failed" }),
    }
}

fn shell_open_in_file_manager(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let value = params.ok_or_else(|| "shell.openInFileManager requires params".to_string())?;
    let request: OpenLocalPathRequest =
        serde_json::from_value(value).map_err(|error| format!("invalid shell params: {error}"))?;
    Ok(open_in_file_manager_inner(
        &request.path,
        request.owner_host_id.as_deref(),
    ))
}

pub const ROUTES: Routes = &[
    ("shell.openUrl", shell_open_url),
    ("shell.pathExists", shell_path_exists),
    ("shell.pathsExist", shell_paths_exist),
    ("shell.openInFileManager", shell_open_in_file_manager),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_non_local_and_relative_paths_for_file_manager() {
        assert_eq!(
            open_in_file_manager_inner("/tmp", Some("ssh:prod")),
            serde_json::json!({ "ok": false, "reason": "remote-runtime-unsupported" })
        );
        assert_eq!(
            open_in_file_manager_inner("relative/path", Some("local")),
            serde_json::json!({ "ok": false, "reason": "not-absolute" })
        );
        assert_eq!(
            open_in_file_manager_inner("/nonexistent-orca-path-check-99999", Some("local")),
            serde_json::json!({ "ok": false, "reason": "not-found" })
        );
    }
}
