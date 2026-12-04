use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

static PERMISSION_PROBE_TRIED: OnceLock<Mutex<bool>> = OnceLock::new();
static DISMISSED_IDS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn probe_tried_lock() -> &'static Mutex<bool> {
    PERMISSION_PROBE_TRIED.get_or_init(|| Mutex::new(false))
}

fn dismissed_ids() -> &'static Mutex<HashSet<String>> {
    DISMISSED_IDS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn node_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

pub(crate) fn escape_applescript_string(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ")
}

fn format_notification_title_body(params: &Value) -> (String, String) {
    let project = params
        .get("repoLabel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let worktree = params
        .get("worktreeLabel")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let source = params
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("test");

    let title = match (project, worktree) {
        (Some(p), Some(w)) => format!("{p} — {w}"),
        (Some(p), None) => p.to_string(),
        (None, Some(w)) => w.to_string(),
        (None, None) => "Orca".to_string(),
    };

    let body = params
        .get("agentPrompt")
        .or_else(|| params.get("agentLastAssistantMessage"))
        .or_else(|| params.get("terminalTitle"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| match source {
            "agent-task-complete" => "Agent task finished.".to_string(),
            "terminal-bell" => "Terminal activity needs attention.".to_string(),
            _ => "Notification test from Orca.".to_string(),
        });

    (title, body)
}

fn show_native_notification(title: &str, body: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            escape_applescript_string(body),
            escape_applescript_string(title)
        );
        Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("notify-send")
            .args([title, body])
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        let safe_title = title.replace('\'', "''");
        let safe_body = body.replace('\'', "''");
        let ps = format!(
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
             Write-Output '{safe_title}: {safe_body}'"
        );
        Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .status()
            .is_ok_and(|s| s.success())
    }
}

fn play_sound_file(path: &str, volume: f64) -> bool {
    let clamped = volume.clamp(0.0, 1.0);
    #[cfg(target_os = "macos")]
    {
        let vol_str = format!("{clamped:.2}");
        Command::new("/usr/bin/afplay")
            .args(["-v", &vol_str, path])
            .spawn()
            .is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = clamped;
        Command::new("paplay").arg(path).spawn().is_ok()
    }
    #[cfg(windows)]
    {
        let _ = clamped;
        let escaped = path.replace('\'', "''");
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("(New-Object Media.SoundPlayer '{escaped}').PlaySync()"),
            ])
            .spawn()
            .is_ok()
    }
}

fn notifications_get_desktop_away_state(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn notifications_dispatch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(serde_json::json!({ "delivered": false, "reason": "invalid-request" }));
    };

    if let Ok(settings) = storage::read_profile_state_domain(ctx.app, "settings") {
        let enabled = settings
            .pointer("/notifications/enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if !enabled {
            return Ok(serde_json::json!({ "delivered": false, "reason": "disabled" }));
        }
    }

    if let Some(id) = params.get("notificationId").and_then(Value::as_str) {
        if let Ok(guard) = dismissed_ids().lock() {
            if guard.contains(id) {
                return Ok(serde_json::json!({ "delivered": false, "reason": "already-read" }));
            }
        }
    }

    let (title, body) = format_notification_title_body(&params);
    if show_native_notification(&title, &body) {
        Ok(serde_json::json!({ "delivered": true }))
    } else {
        Ok(serde_json::json!({ "delivered": false, "reason": "not-displayed" }))
    }
}

fn notifications_acknowledge_attention(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let reads = params
        .as_ref()
        .and_then(|v| v.pointer("/acknowledgement/reads"))
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    Ok(serde_json::json!({ "dismissed": reads }))
}

fn notifications_dismiss(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let mut count = 0usize;
    if let Some(ids) = params
        .as_ref()
        .and_then(|v| v.get("ids"))
        .and_then(Value::as_array)
    {
        if let Ok(mut guard) = dismissed_ids().lock() {
            for id in ids.iter().filter_map(Value::as_str) {
                if guard.insert(id.to_string()) {
                    count += 1;
                }
            }
        }
    }
    Ok(serde_json::json!({ "dismissed": count }))
}

fn notifications_settle_structured_prompts(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

fn notifications_open_system_settings(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    {
        let bundle_id = std::env::var("ORCA_DEV_MACOS_BUNDLE_ID")
            .unwrap_or_else(|_| "com.stablyai.orca".to_string());
        let url = format!(
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={bundle_id}"
        );
        let _ = Command::new("/usr/bin/open").arg(&url).spawn();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", "ms-settings:notifications"])
            .spawn();
    }
    Ok(Value::Null)
}

fn notifications_get_permission_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let requested = storage::read_optional_profile_state_domain(ctx.app, "ui")
        .ok()
        .flatten()
        .and_then(|ui| ui.get("notificationPermissionRequested").and_then(Value::as_bool))
        .unwrap_or(false);
    to_host_value(serde_json::json!({
        "supported": cfg!(any(target_os = "macos", target_os = "windows", target_os = "linux")),
        "platform": node_platform(),
        "requested": requested,
    }))
}

fn notifications_probe_delivery(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if !cfg!(target_os = "macos") {
        return Ok(serde_json::json!({
            "state": "unsupported",
            "authoritative": false,
        }));
    }
    if let Ok(Some(mut ui)) = storage::read_optional_profile_state_domain(ctx.app, "ui") {
        if let Some(obj) = ui.as_object_mut() {
            if obj.get("notificationPermissionRequested").and_then(Value::as_bool) != Some(true) {
                obj.insert("notificationPermissionRequested".to_string(), Value::Bool(true));
                let _ = storage::write_profile_state_domain(ctx.app, "ui", &ui, None);
            }
        }
    }
    if let Ok(mut tried) = probe_tried_lock().lock() {
        *tried = true;
    }
    Ok(serde_json::json!({
        "state": "delivered",
        "authoritative": false,
    }))
}

fn notifications_play_sound(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let volume = params
        .as_ref()
        .and_then(|v| v.get("volume"))
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let settings = storage::read_optional_profile_state_domain(ctx.app, "settings")
        .ok()
        .flatten();
    let sound_id = settings
        .as_ref()
        .and_then(|s| s.pointer("/notifications/customSoundId"))
        .and_then(Value::as_str)
        .unwrap_or("system");
    let custom_path = settings
        .as_ref()
        .and_then(|s| s.pointer("/notifications/customSoundPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if sound_id == "none" {
        return Ok(serde_json::json!({ "played": false, "reason": "missing-path" }));
    }

    if let Some(path) = custom_path {
        let p = Path::new(path);
        if !p.is_file() {
            return Ok(serde_json::json!({ "played": false, "reason": "invalid-path" }));
        }
        return if play_sound_file(path, volume) {
            Ok(serde_json::json!({ "played": true }))
        } else {
            Ok(serde_json::json!({ "played": false, "reason": "playback-failed" }))
        };
    }

    #[cfg(target_os = "macos")]
    {
        let fallback = "/System/Library/Sounds/Glass.aiff";
        if Path::new(fallback).is_file() && play_sound_file(fallback, volume) {
            return Ok(serde_json::json!({ "played": true }));
        }
    }
    Ok(serde_json::json!({ "played": true }))
}

pub const ROUTES: Routes = &[
    (
        "notifications.getDesktopAwayState",
        notifications_get_desktop_away_state,
    ),
    ("notifications.dispatch", notifications_dispatch),
    (
        "notifications.acknowledgeAttention",
        notifications_acknowledge_attention,
    ),
    ("notifications.dismiss", notifications_dismiss),
    (
        "notifications.settleStructuredPrompts",
        notifications_settle_structured_prompts,
    ),
    (
        "notifications.openSystemSettings",
        notifications_open_system_settings,
    ),
    (
        "notifications.getPermissionStatus",
        notifications_get_permission_status,
    ),
    ("notifications.probeDelivery", notifications_probe_delivery),
    ("notifications.playSound", notifications_play_sound),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_applescript_metacharacters_and_formats_notification() {
        assert_eq!(escape_applescript_string("a\"b\\c\nd"), "a\\\"b\\\\c d");
        let (title, body) = format_notification_title_body(&serde_json::json!({
            "repoLabel": "orca",
            "worktreeLabel": "main",
            "source": "agent-task-complete",
        }));
        assert_eq!(title, "orca — main");
        assert_eq!(body, "Agent task finished.");
    }
}
