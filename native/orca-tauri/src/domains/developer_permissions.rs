use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const DEVELOPER_PERMISSION_IDS: &[&str] = &[
    "microphone",
    "camera",
    "screen",
    "accessibility",
    "full-disk-access",
    "automation",
    "local-network",
    "usb",
    "bluetooth",
];

pub fn privacy_pane_url(id: &str) -> &'static str {
    match id {
        "camera" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera",
        "microphone" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        "screen" => "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        "accessibility" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        "full-disk-access" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"
        }
        "files-and-folders" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders"
        }
        "automation" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation",
        "local-network" => {
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_LocalNetwork"
        }
        "bluetooth" => "x-apple.systempreferences:com.apple.preference.security?Privacy_Bluetooth",
        _ => "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension",
    }
}

fn probe_macos_permission_status(id: &str) -> &'static str {
    if !cfg!(target_os = "macos") {
        return "unsupported";
    }
    if id == "full-disk-access" {
        if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
            let bookmarks = home.join("Library").join("Safari").join("Bookmarks.plist");
            if bookmarks.exists() {
                return if std::fs::File::open(&bookmarks).is_ok() {
                    "granted"
                } else {
                    "denied"
                };
            }
        }
    }
    "unknown"
}

fn open_macos_privacy_pane(id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let url = privacy_pane_url(id);
        std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = privacy_pane_url(id);
        false
    }
}

pub fn test_tcp_connection(host: &str, port: u16, tested_at: u64) -> Value {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.contains(char::is_whitespace)
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
        || port == 0
    {
        return json!({
            "ok": false,
            "host": trimmed,
            "port": port,
            "testedAt": tested_at,
            "failure": "invalid-target",
        });
    }
    let Ok(mut addrs) = (trimmed, port).to_socket_addrs() else {
        return json!({
            "ok": false,
            "host": trimmed,
            "port": port,
            "testedAt": tested_at,
            "failure": "unresolved",
        });
    };
    let Some(addr) = addrs.next() else {
        return json!({
            "ok": false,
            "host": trimmed,
            "port": port,
            "testedAt": tested_at,
            "failure": "unresolved",
        });
    };
    match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
        Ok(_) => json!({
            "ok": true,
            "host": trimmed,
            "port": port,
            "testedAt": tested_at,
        }),
        Err(err) => {
            let failure = match err.kind() {
                std::io::ErrorKind::TimedOut => "timeout",
                std::io::ErrorKind::ConnectionRefused => "refused",
                _ => "unreachable",
            };
            json!({
                "ok": false,
                "host": trimmed,
                "port": port,
                "testedAt": tested_at,
                "failure": failure,
            })
        }
    }
}

fn dev_perms_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let list: Vec<Value> = DEVELOPER_PERMISSION_IDS
        .iter()
        .map(|&id| {
            json!({
                "id": id,
                "status": probe_macos_permission_status(id),
            })
        })
        .collect();
    Ok(Value::Array(list))
}

fn dev_perms_request(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let id = params
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "developerPermissions.request requires id".to_string())?;
    let opened = open_macos_privacy_pane(id);
    Ok(json!({
        "id": id,
        "status": probe_macos_permission_status(id),
        "openedSystemSettings": opened,
    }))
}

fn dev_perms_open_settings(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let id = params
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "developerPermissions.openSettings requires id".to_string())?;
    let _ = open_macos_privacy_pane(id);
    Ok(Value::Null)
}

fn dev_perms_test_local_network(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let map = params
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| "developerPermissions.testLocalNetworkConnection requires params".to_string())?;
    let host = map.get("host").and_then(Value::as_str).unwrap_or("");
    let port = map
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(0);
    Ok(test_tcp_connection(host, port, storage::now_millis()))
}

pub const ROUTES: Routes = &[
    ("developerPermissions.getStatus", dev_perms_get_status),
    ("developerPermissions.request", dev_perms_request),
    (
        "developerPermissions.openSettings",
        dev_perms_open_settings,
    ),
    (
        "developerPermissions.testLocalNetworkConnection",
        dev_perms_test_local_network,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_privacy_panes_and_rejects_invalid_tcp_targets() {
        assert!(privacy_pane_url("camera").contains("Privacy_Camera"));
        assert!(privacy_pane_url("unknown").contains("PrivacySecurity"));
        let res = test_tcp_connection("bad host", 8080, 1);
        assert_eq!(res["ok"], false);
        assert_eq!(res["failure"], "invalid-target");
        let zero_port = test_tcp_connection("127.0.0.1", 0, 1);
        assert_eq!(zero_port["failure"], "invalid-target");
    }
}
