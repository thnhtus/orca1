use super::api::{to_host_value, Ctx, Routes};
use crate::{os_clipboard, storage};
use serde_json::{Map, Value};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_BREADCRUMBS: usize = 60;
const CRASH_REPORTS_FILE: &str = "crash-reports.json";

static BREADCRUMBS: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();

fn breadcrumbs() -> &'static Mutex<Vec<Value>> {
    BREADCRUMBS.get_or_init(|| Mutex::new(Vec::new()))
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

fn node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

fn reports_file_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(storage::user_data_dir(app)?
        .join("crash-reports")
        .join(CRASH_REPORTS_FILE))
}

fn load_reports(path: &PathBuf) -> Vec<Value> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<Value>>(&raw).unwrap_or_default()
}

fn save_reports(path: &PathBuf, reports: &[Value]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create crash reports dir {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(reports)
        .map_err(|e| format!("serialize crash reports: {e}"))?;
    std::fs::write(path, format!("{json}\n"))
        .map_err(|e| format!("write crash reports {}: {e}", path.display()))
}

pub(crate) fn sanitize_redacted_text(input: &str, max_len: usize) -> String {
    let trimmed = input.trim();
    if trimmed.len() <= max_len {
        trimmed.to_string()
    } else {
        trimmed.chars().take(max_len).collect()
    }
}

fn crash_get_latest_pending(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let reports = load_reports(&reports_file_path(ctx.app)?);
    let found = reports
        .into_iter()
        .find(|r| r.get("status").and_then(Value::as_str) == Some("pending"));
    to_host_value(found)
}

fn crash_get_latest_report(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let reports = load_reports(&reports_file_path(ctx.app)?);
    let found = reports
        .into_iter()
        .find(|r| r.get("status").and_then(Value::as_str) == Some("pending"));
    to_host_value(found)
}

fn crash_dismiss(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let report_id = params
        .as_ref()
        .and_then(|v| v.get("reportId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "crashReports.dismiss requires reportId".to_string())?;
    let path = reports_file_path(ctx.app)?;
    let mut reports = load_reports(&path);
    let mut updated = Value::Null;
    for item in &mut reports {
        if item.get("id").and_then(Value::as_str) == Some(report_id) {
            if let Some(obj) = item.as_object_mut() {
                if obj.get("status").and_then(Value::as_str) != Some("sent") {
                    obj.insert("status".to_string(), Value::String("dismissed".to_string()));
                }
            }
            updated = item.clone();
            break;
        }
    }
    save_reports(&path, &reports)?;
    Ok(updated)
}

fn crash_record_breadcrumb(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    let Some(name) = params
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(Value::Null);
    };
    let crumb = serde_json::json!({
        "createdAt": storage::now_millis().to_string(),
        "name": sanitize_redacted_text(name, 200),
        "data": params.get("data").cloned().unwrap_or(Value::Null),
    });
    if let Ok(mut guard) = breadcrumbs().lock() {
        guard.push(crumb);
        if guard.len() > MAX_BREADCRUMBS {
            let drain = guard.len() - MAX_BREADCRUMBS;
            guard.drain(0..drain);
        }
    }
    Ok(Value::Null)
}

fn crash_record_renderer_error(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(serde_json::json!({ "ok": false, "error": "Missing error report args" }));
    };
    let path = reports_file_path(ctx.app)?;
    let mut reports = load_reports(&path);
    let id = storage::random_uuid_v4().unwrap_or_else(|_| storage::now_millis().to_string());
    let mut details = Map::new();
    for key in [
        "boundaryId",
        "surface",
        "errorName",
        "errorMessage",
        "activeView",
    ] {
        if let Some(val) = params.get(key).and_then(Value::as_str) {
            details.insert(key.to_string(), Value::String(sanitize_redacted_text(val, 2000)));
        }
    }
    let recorded_crumbs = breadcrumbs()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    let report = serde_json::json!({
        "id": id,
        "createdAt": storage::now_millis().to_string(),
        "status": "pending",
        "source": "renderer",
        "processType": "react-render",
        "reason": "react-error-boundary",
        "exitCode": null,
        "appVersion": ctx.app.package_info().version.to_string(),
        "platform": node_platform(),
        "osRelease": "",
        "arch": node_arch(),
        "electronVersion": "tauri",
        "chromeVersion": "webview",
        "details": Value::Object(details),
        "breadcrumbs": recorded_crumbs,
    });
    reports.insert(0, report.clone());
    if reports.len() > 20 {
        reports.truncate(20);
    }
    save_reports(&path, &reports)?;
    Ok(serde_json::json!({
        "ok": true,
        "report": report,
        "deduped": false,
    }))
}

fn format_report_text(report: Option<&Value>, notes: Option<&str>) -> String {
    let mut out = String::from("Orca Crash Diagnostics\n");
    if let Some(n) = notes.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("\nUser notes:\n");
        out.push_str(&sanitize_redacted_text(n, 8000));
        out.push('\n');
    }
    if let Some(rep) = report {
        if let Ok(pretty) = serde_json::to_string_pretty(rep) {
            out.push_str("\nReport:\n");
            out.push_str(&pretty);
        }
    }
    out
}

fn crash_copy_latest_diagnostics(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let reports = load_reports(&reports_file_path(ctx.app)?);
    let requested_id = params
        .as_ref()
        .and_then(|v| v.get("reportId"))
        .and_then(Value::as_str);
    let report = requested_id
        .and_then(|id| reports.iter().find(|r| r.get("id").and_then(Value::as_str) == Some(id)))
        .or_else(|| reports.first());
    let notes = params
        .as_ref()
        .and_then(|v| v.get("notes"))
        .and_then(Value::as_str);
    let text = format_report_text(report, notes);
    os_clipboard::write_text(&text)?;
    Ok(serde_json::json!({ "ok": true }))
}

fn crash_submit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let path = reports_file_path(ctx.app)?;
    let mut reports = load_reports(&path);
    let requested_id = params
        .as_ref()
        .and_then(|v| v.get("reportId"))
        .and_then(Value::as_str);
    let notes = params
        .as_ref()
        .and_then(|v| v.get("notes"))
        .and_then(Value::as_str);
    let target_idx = requested_id
        .and_then(|id| {
            reports
                .iter()
                .position(|r| r.get("id").and_then(Value::as_str) == Some(id))
        })
        .or_else(|| (!reports.is_empty()).then_some(0));

    let feedback_text = format_report_text(target_idx.map(|i| &reports[i]), notes);
    let anonymous = params
        .as_ref()
        .and_then(|v| v.get("submitAnonymously"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let body = serde_json::json!({
        "feedback": feedback_text,
        "submissionType": "crash",
        "githubLogin": if anonymous { Value::Null } else { params.as_ref().and_then(|v| v.get("githubLogin")).cloned().unwrap_or(Value::Null) },
        "githubEmail": if anonymous { Value::Null } else { params.as_ref().and_then(|v| v.get("githubEmail")).cloned().unwrap_or(Value::Null) },
        "appVersion": ctx.app.package_info().version.to_string(),
        "platform": node_platform(),
        "osRelease": "",
        "arch": node_arch(),
    });
    let serialized = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "10",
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

    let Ok(mut child) = cmd.spawn() else {
        return Ok(serde_json::json!({ "ok": false, "status": null, "error": "curl unavailable" }));
    };
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(serialized.as_bytes());
    }
    let Ok(out) = child.wait_with_output() else {
        return Ok(serde_json::json!({ "ok": false, "status": null, "error": "Request failed" }));
    };
    let status = String::from_utf8_lossy(&out.stdout)
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u16>().ok());

    if let Some(code) = status.filter(|c| (200..300).contains(c)) {
        let _ = code;
        let mut updated_report = Value::Null;
        if let Some(idx) = target_idx {
            if let Some(obj) = reports[idx].as_object_mut() {
                obj.insert("status".to_string(), Value::String("sent".to_string()));
            }
            updated_report = reports[idx].clone();
            let _ = save_reports(&path, &reports);
        }
        Ok(serde_json::json!({ "ok": true, "report": updated_report }))
    } else {
        Ok(serde_json::json!({
            "ok": false,
            "status": status,
            "error": status.map(|c| format!("status {c}")).unwrap_or_else(|| "Request failed".to_string()),
        }))
    }
}

pub const ROUTES: Routes = &[
    ("crashReports.getLatestPending", crash_get_latest_pending),
    ("crashReports.getLatestReport", crash_get_latest_report),
    ("crashReports.dismiss", crash_dismiss),
    ("crashReports.recordRendererError", crash_record_renderer_error),
    ("crashReports.recordBreadcrumb", crash_record_breadcrumb),
    ("crashReports.submit", crash_submit),
    (
        "crashReports.copyLatestDiagnostics",
        crash_copy_latest_diagnostics,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_sanitized_notes_and_formats_report_text() {
        assert_eq!(sanitize_redacted_text("  hello  ", 3), "hel");
        let text = format_report_text(Some(&serde_json::json!({ "id": "r1" })), Some("note"));
        assert!(text.contains("User notes:\nnote"));
        assert!(text.contains("\"id\": \"r1\""));
    }
}
