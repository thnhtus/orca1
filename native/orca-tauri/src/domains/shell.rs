use super::api::{to_host_value, Ctx, Routes};
use crate::{os_dialogs, os_shell, storage};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const REPO_ICON_MAX_BYTES: usize = 256 * 1024;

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

fn percent_decode(input: &str) -> Result<String, &'static str> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("incomplete percent escape");
            }
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            let (Some(hi), Some(lo)) = (hi, lo) else {
                return Err("invalid percent escape");
            };
            let decoded = ((hi << 4) | lo) as u8;
            if decoded == 0 {
                return Err("null byte in file URI");
            }
            out.push(decoded);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return Err("null byte in file URI");
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "invalid UTF-8 in file URI")
}

pub fn parse_local_file_uri(uri: &str) -> Result<PathBuf, &'static str> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or("only file:// URIs are allowed")?;
    let without_suffix = rest.split(['?', '#']).next().unwrap_or(rest);
    let path_part = if let Some(after_localhost) = without_suffix.strip_prefix("localhost/") {
        format!("/{after_localhost}")
    } else if without_suffix.starts_with('/') {
        without_suffix.to_string()
    } else {
        return Err("non-local file URI host is not allowed");
    };
    let decoded = percent_decode(&path_part)?;
    let normalized = if cfg!(windows)
        && decoded.starts_with('/')
        && decoded.as_bytes().get(2) == Some(&b':')
    {
        &decoded[1..]
    } else {
        decoded.as_str()
    };
    let path = PathBuf::from(normalized);
    if !path.is_absolute() {
        return Err("file URI path must be absolute");
    }
    Ok(path)
}

fn shell_open_file_path(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let value = params.ok_or_else(|| "shell.openFilePath requires params".to_string())?;
    let request: OpenLocalPathRequest =
        serde_json::from_value(value).map_err(|error| format!("invalid shell params: {error}"))?;
    if request.owner_host_id.as_deref() != Some("local") {
        return Ok(serde_json::Value::Bool(false));
    }
    let path = Path::new(&request.path);
    if !path.is_absolute() || !path.exists() {
        return Ok(serde_json::Value::Bool(false));
    }
    Ok(serde_json::Value::Bool(
        os_shell::open_path_in_default_app(path).is_ok(),
    ))
}

fn shell_open_file_uri(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let map = params
        .as_ref()
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "shell.openFileUri requires params".to_string())?;
    let uri = map
        .get("uri")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "shell.openFileUri requires a uri string".to_string())?;
    let owner_host_id = map.get("ownerHostId").and_then(serde_json::Value::as_str);
    if owner_host_id != Some("local") {
        return Ok(serde_json::Value::String("failed".to_string()));
    }
    let Ok(path) = parse_local_file_uri(uri) else {
        return Ok(serde_json::Value::String("failed".to_string()));
    };
    if !path.exists() {
        return Ok(serde_json::Value::String("failed".to_string()));
    }
    let outcome = if os_shell::open_path_in_default_app(&path).is_ok() {
        "opened"
    } else {
        "failed"
    };
    Ok(serde_json::Value::String(outcome.to_string()))
}

fn shell_pick_attachment(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files("Choose attachment", &[], false, None)?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn shell_pick_attachments(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files("Choose attachments", &[], true, None)?;
    Ok(Value::Array(picked.into_iter().map(Value::String).collect()))
}

fn shell_pick_image(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files(
        "Choose image",
        &["png", "jpg", "jpeg", "gif", "webp"],
        false,
        None,
    )?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn shell_pick_repo_icon_image(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files("Choose repository icon", &["png"], false, None)?;
    let Some(path) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let bytes = std::fs::read(&path).map_err(|error| format!("read repo icon {path}: {error}"))?;
    if bytes.len() < 4 || bytes[0..4] != [0x89, 0x50, 0x4e, 0x47] {
        return Ok(json!({
            "ok": false,
            "errorCode": "notPng",
            "error": "Repo icons must be PNG files.",
        }));
    }
    if bytes.len() > REPO_ICON_MAX_BYTES {
        return Ok(json!({
            "ok": false,
            "errorCode": "tooLarge",
            "error": "Repo icon image must be 256KB or smaller.",
        }));
    }
    let file_name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "icon.png".to_string());
    Ok(json!({
        "dataUrl": format!("data:image/png;base64,{}", os_dialogs::encode_base64(&bytes)),
        "fileName": file_name,
    }))
}

fn shell_pick_audio(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files(
        "Choose audio file",
        &["mp3", "wav", "m4a", "ogg", "flac", "webm"],
        false,
        None,
    )?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn shell_pick_directory(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let default_path = params
        .as_ref()
        .and_then(|v| v.get("defaultPath"))
        .and_then(Value::as_str);
    let picked = os_dialogs::pick_directories("Choose folder", false, default_path)?;
    Ok(picked.into_iter().next().map(Value::String).unwrap_or(Value::Null))
}

fn resolve_builtin_editor_command(editor_id: &str) -> Option<&'static str> {
    match editor_id {
        "vscode" => Some("code"),
        "cursor" => Some("cursor"),
        "windsurf" => Some("windsurf"),
        "zed" => Some("zed"),
        "antigravity" => Some("antigravity"),
        "sublime" => Some("subl"),
        "xcode" => Some("xed"),
        "finder" => Some("open"),
        _ => None,
    }
}

fn spawn_external_editor(command: &str, target: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if command.ends_with(".app") {
            return std::process::Command::new("/usr/bin/open")
                .args(["-a", command])
                .arg(target)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
    }
    std::process::Command::new(command)
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn shell_open_in_external_editor(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(map) = params.as_ref().and_then(Value::as_object) else {
        return Ok(json!({ "ok": false, "reason": "launch-failed" }));
    };
    let path_str = map.get("path").and_then(Value::as_str).unwrap_or("");
    let owner = map
        .get("ownerHostId")
        .and_then(Value::as_str)
        .unwrap_or("local");
    let conn = map
        .get("connectionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if conn.is_some() || owner != "local" {
        return Ok(json!({ "ok": false, "reason": "remote-runtime-unsupported" }));
    }

    let path = Path::new(path_str);
    if !path.is_absolute() {
        return Ok(json!({ "ok": false, "reason": "not-absolute" }));
    }
    if !path.exists() {
        return Ok(json!({ "ok": false, "reason": "not-found" }));
    }

    let configured_cmd = if let Some(app_id) = map.get("openInApplicationId").and_then(Value::as_str)
    {
        storage::read_optional_profile_state_domain(ctx.app, "settings")
            .ok()
            .flatten()
            .and_then(|s| s.get("openInApplications").and_then(Value::as_array).cloned())
            .and_then(|apps| {
                apps.into_iter().find_map(|entry| {
                    (entry.get("id").and_then(Value::as_str) == Some(app_id))
                        .then(|| entry.get("command").and_then(Value::as_str).map(str::to_string))
                        .flatten()
                })
            })
    } else {
        None
    };

    let command = configured_cmd
        .or_else(|| {
            map.get("builtInEditorId")
                .and_then(Value::as_str)
                .and_then(resolve_builtin_editor_command)
                .map(str::to_string)
        })
        .or_else(|| {
            map.get("command")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('-'))
                .map(str::to_string)
        });

    let Some(cmd) = command else {
        return Ok(json!({ "ok": false, "reason": "launch-failed" }));
    };

    match spawn_external_editor(&cmd, path) {
        Ok(()) => Ok(json!({ "ok": true })),
        Err(_) => Ok(json!({ "ok": false, "reason": "launch-failed" })),
    }
}

fn shell_open_forwarded_url(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(map) = params.as_ref().and_then(Value::as_object) else {
        return Ok(json!({ "opened": false }));
    };
    let Some(url) = map.get("url").and_then(Value::as_str) else {
        return Ok(json!({ "opened": false }));
    };
    if os_shell::validate_external_http_url(url).is_err() {
        return Ok(json!({ "opened": false }));
    }
    let rewritten = url.replace("[::1]", "127.0.0.1");
    let moved_to_ipv4 = rewritten != url && std::net::TcpStream::connect("[::1]:80").is_err();
    let final_url = if moved_to_ipv4 { &rewritten } else { url };
    if os_shell::open_external_url(final_url).is_ok() {
        Ok(json!({
            "opened": true,
            "url": final_url,
            "movedToIpv4": moved_to_ipv4,
        }))
    } else {
        Ok(json!({ "opened": false }))
    }
}

pub const ROUTES: Routes = &[
    ("shell.openUrl", shell_open_url),
    ("shell.pathExists", shell_path_exists),
    ("shell.pathsExist", shell_paths_exist),
    ("shell.openInFileManager", shell_open_in_file_manager),
    ("shell.openInExternalEditor", shell_open_in_external_editor),
    ("shell.openForwardedUrl", shell_open_forwarded_url),
    ("shell.openFilePath", shell_open_file_path),
    ("shell.openFileUri", shell_open_file_uri),
    ("shell.pickAttachment", shell_pick_attachment),
    ("shell.pickAttachments", shell_pick_attachments),
    ("shell.pickImage", shell_pick_image),
    ("shell.pickRepoIconImage", shell_pick_repo_icon_image),
    ("shell.pickAudio", shell_pick_audio),
    ("shell.pickDirectory", shell_pick_directory),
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

    #[test]
    fn parses_local_file_uris_and_rejects_remote_or_null_bytes() {
        assert_eq!(
            parse_local_file_uri("file:///tmp/hello%20world.txt#L10"),
            Ok(PathBuf::from("/tmp/hello world.txt"))
        );
        assert_eq!(
            parse_local_file_uri("file://localhost/tmp/readme.md?x=1"),
            Ok(PathBuf::from("/tmp/readme.md"))
        );
        assert!(parse_local_file_uri("http://example.com/a").is_err());
        assert!(parse_local_file_uri("file://remote-host/etc/passwd").is_err());
        assert!(parse_local_file_uri("file:///tmp/bad%00file").is_err());
    }
}
