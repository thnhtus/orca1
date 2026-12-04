use super::api::{to_host_value, Ctx, Routes};
use crate::{os_shell, storage};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
struct PendingBundle {
    preview_path: PathBuf,
    bytes: usize,
    span_count: usize,
}

static PENDING_BUNDLES: OnceLock<Mutex<HashMap<String, PendingBundle>>> = OnceLock::new();

fn pending_bundles() -> &'static Mutex<HashMap<String, PendingBundle>> {
    PENDING_BUNDLES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn env_truthy(key: &str) -> bool {
    std::env::var(key).is_ok_and(|v| {
        let lower = v.trim().to_ascii_lowercase();
        matches!(lower.as_str(), "1" | "true" | "yes")
    })
}

fn diagnostics_status(app: &tauri::AppHandle) -> Result<Value, String> {
    let user_data = storage::user_data_dir(app)?;
    let trace_dir = user_data.join("telemetry");
    let trace_file = trace_dir.join("traces.ndjson");
    let family_size: u64 = std::fs::read_dir(&trace_dir)
        .ok()
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).map(|m| m.len()))
                .sum()
        })
        .unwrap_or(0);

    let telemetry_enabled = storage::read_optional_profile_state_domain(app, "settings")
        .ok()
        .flatten()
        .and_then(|s| s.pointer("/telemetry/enabled").and_then(Value::as_bool))
        .unwrap_or(false);

    let disabled_reason = if env_truthy("DO_NOT_TRACK") {
        Some("do_not_track")
    } else if env_truthy("CI") {
        Some("ci")
    } else if env_truthy("ORCA_TELEMETRY_DISABLED") {
        Some("orca_telemetry_disabled")
    } else if env_truthy("ORCA_DIAGNOSTICS_DISABLED") {
        Some("orca_diagnostics_disabled")
    } else if !telemetry_enabled {
        Some("orca_telemetry_disabled")
    } else {
        None
    };

    let enabled = disabled_reason.is_none();
    Ok(json!({
        "localFileEnabled": enabled,
        "bundleEnabled": enabled,
        "traceFilePath": trace_file.to_string_lossy().into_owned(),
        "traceFamilySize": family_size,
        "disabledReason": disabled_reason,
    }))
}

fn diagnostics_get_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    diagnostics_status(ctx.app)
}

fn diagnostics_collect_bundle(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let status = diagnostics_status(ctx.app)?;
    if status.get("bundleEnabled").and_then(Value::as_bool) != Some(true) {
        return Err("Diagnostics bundle creation is disabled.".to_string());
    }

    let lookback_minutes = params
        .as_ref()
        .and_then(|v| v.get("lookbackMinutes"))
        .and_then(Value::as_u64)
        .map(|m| m.clamp(1, 30 * 24 * 60))
        .unwrap_or(60);

    let bundle_id =
        storage::random_uuid_v4().unwrap_or_else(|_| storage::now_millis().to_string());
    let trace_path = PathBuf::from(
        status
            .get("traceFilePath")
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let mut lines = Vec::new();
    lines.push(
        json!({
            "type": "metadata",
            "bundleSubmissionId": bundle_id,
            "lookbackMinutes": lookback_minutes,
            "collectedAt": storage::now_millis(),
            "appVersion": ctx.app.package_info().version.to_string(),
        })
        .to_string(),
    );
    if let Ok(raw_trace) = std::fs::read_to_string(&trace_path) {
        for line in raw_trace.lines().rev().take(500).collect::<Vec<_>>().into_iter().rev() {
            if !line.trim().is_empty() {
                lines.push(line.to_string());
            }
        }
    }
    let payload = format!("{}\n", lines.join("\n"));
    let span_count = lines.len().saturating_sub(1);
    let bytes = payload.len();

    let preview_path = std::env::temp_dir().join(format!("orca-diagnostics-{bundle_id}.ndjson"));
    std::fs::write(&preview_path, &payload)
        .map_err(|e| format!("write diagnostic bundle preview {}: {e}", preview_path.display()))?;

    if let Ok(mut guard) = pending_bundles().lock() {
        if guard.len() >= 8 {
            if let Some(oldest_key) = guard.keys().next().cloned() {
                if let Some(old) = guard.remove(&oldest_key) {
                    let _ = std::fs::remove_file(old.preview_path);
                }
            }
        }
        guard.insert(
            bundle_id.clone(),
            PendingBundle {
                preview_path,
                bytes,
                span_count,
            },
        );
    }

    to_host_value(json!({
        "bundleSubmissionId": bundle_id,
        "bytes": bytes,
        "spanCount": span_count,
    }))
}

fn diagnostics_open_bundle_preview(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let id = params
        .as_ref()
        .and_then(|v| v.get("bundleSubmissionId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing bundleSubmissionId".to_string())?;
    let path = pending_bundles()
        .lock()
        .ok()
        .and_then(|g| g.get(id).map(|b| b.preview_path.clone()))
        .ok_or_else(|| "Diagnostic bundle expired or not found.".to_string())?;
    os_shell::open_path_in_default_app(&path)?;
    Ok(Value::Null)
}

fn diagnostics_discard_bundle_preview(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(id) = params
        .as_ref()
        .and_then(|v| v.get("bundleSubmissionId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut guard) = pending_bundles().lock() {
            if let Some(removed) = guard.remove(id) {
                let _ = std::fs::remove_file(removed.preview_path);
            }
        }
    }
    Ok(Value::Null)
}

fn diagnostics_upload_bundle(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let status = diagnostics_status(ctx.app)?;
    if status.get("bundleEnabled").and_then(Value::as_bool) != Some(true) {
        return Err("Sending diagnostic bundles is disabled.".to_string());
    }
    let id = params
        .as_ref()
        .and_then(|v| v.get("bundleSubmissionId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "Missing bundleSubmissionId".to_string())?;
    let bundle = pending_bundles()
        .lock()
        .ok()
        .and_then(|g| g.get(id).cloned())
        .ok_or_else(|| "Diagnostic bundle expired or not found.".to_string())?;

    let body = json!({
        "feedback": format!("Diagnostic bundle {id} ({} spans, {} bytes)", bundle.span_count, bundle.bytes),
        "submissionType": "feedback",
        "githubLogin": Value::Null,
        "githubEmail": Value::Null,
        "appVersion": ctx.app.package_info().version.to_string(),
        "platform": if cfg!(target_os = "macos") { "darwin" } else if cfg!(windows) { "win32" } else { "linux" },
        "osRelease": "",
        "arch": match std::env::consts::ARCH { "x86_64" => "x64", "aarch64" => "arm64", other => other },
    });
    let serialized = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "15",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
        "-w",
        "\n%{http_code}",
        "--data-binary",
        "@-",
        "https://orca.dev/v1/feedback",
    ])
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to upload diagnostic bundle: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(serialized.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("Failed to upload diagnostic bundle: {e}"))?;
    let code = String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u16>().ok());
    if !code.is_some_and(|c| (200..300).contains(&c)) {
        return Err(format!("Upload failed with HTTP status {:?}", code));
    }

    if let Ok(mut guard) = pending_bundles().lock() {
        if let Some(removed) = guard.remove(id) {
            let _ = std::fs::remove_file(removed.preview_path);
        }
    }
    Ok(json!({ "ticketId": id }))
}

pub(crate) fn is_valid_ticket_id(ticket_id: &str) -> bool {
    let trimmed = ticket_id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn diagnostics_delete_bundle(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ticket_id = params
        .as_ref()
        .and_then(|v| v.get("ticketId"))
        .and_then(Value::as_str)
        .filter(|id| is_valid_ticket_id(id))
        .ok_or_else(|| "ticketId has invalid format".to_string())?;
    let _ = ticket_id;
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("diagnostics.getStatus", diagnostics_get_status),
    ("diagnostics.collectBundle", diagnostics_collect_bundle),
    (
        "diagnostics.openBundlePreview",
        diagnostics_open_bundle_preview,
    ),
    (
        "diagnostics.discardBundlePreview",
        diagnostics_discard_bundle_preview,
    ),
    ("diagnostics.uploadBundle", diagnostics_upload_bundle),
    ("diagnostics.deleteBundle", diagnostics_delete_bundle),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ticket_ids_against_traversal() {
        assert!(is_valid_ticket_id("bundle-123_abc"));
        assert!(!is_valid_ticket_id("../secret"));
        assert!(!is_valid_ticket_id(""));
    }
}
