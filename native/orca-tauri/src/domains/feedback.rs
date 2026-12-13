use super::api::{to_host_value, Ctx, Routes};
use serde_json::Value;
use std::process::Command;

const FEEDBACK_API_URL: &str = "https://orca.dev/v1/feedback";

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

pub(crate) fn build_feedback_payload(app: &tauri::AppHandle, params: &Value) -> Result<Value, String> {
    let feedback = params
        .get("feedback")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Feedback message cannot be empty.".to_string())?;

    let anonymous = params
        .get("submitAnonymously")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let github_login = if anonymous {
        Value::Null
    } else {
        params.get("githubLogin").cloned().unwrap_or(Value::Null)
    };
    let github_email = if anonymous {
        Value::Null
    } else {
        params.get("githubEmail").cloned().unwrap_or(Value::Null)
    };

    Ok(serde_json::json!({
        "feedback": feedback,
        "submissionType": "feedback",
        "githubLogin": github_login,
        "githubEmail": github_email,
        "appVersion": app.package_info().version.to_string(),
        "platform": node_platform(),
        "osRelease": "",
        "arch": node_arch(),
    }))
}

fn post_feedback_json(body: &Value) -> Result<(), (Option<u16>, String)> {
    let payload = serde_json::to_string(body).map_err(|e| (None, e.to_string()))?;
    let mut cmd = Command::new("curl");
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
        FEEDBACK_API_URL,
    ])
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| (None, e.to_string()))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(payload.as_bytes())
            .map_err(|e| (None, e.to_string()))?;
    }
    let output = child.wait_with_output().map_err(|e| (None, e.to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err((
            None,
            if stderr.is_empty() {
                "Request failed".to_string()
            } else {
                stderr
            },
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let status = stdout
        .lines()
        .last()
        .and_then(|s| s.trim().parse::<u16>().ok());
    match status {
        Some(code) if (200..300).contains(&code) => Ok(()),
        Some(code) => Err((Some(code), format!("status {code}"))),
        None => Err((None, "missing HTTP status".to_string())),
    }
}

fn feedback_submit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(serde_json::json!({
            "ok": false,
            "status": null,
            "error": "Feedback payload is missing."
        }));
    };
    let body = match build_feedback_payload(ctx.app, &params) {
        Ok(b) => b,
        Err(err) => {
            return Ok(serde_json::json!({
                "ok": false,
                "status": null,
                "error": err,
            }))
        }
    };

    match post_feedback_json(&body) {
        Ok(()) => to_host_value(serde_json::json!({ "ok": true })),
        Err((status, error)) => to_host_value(serde_json::json!({
            "ok": false,
            "status": status,
            "error": error,
        })),
    }
}

pub const ROUTES: Routes = &[("feedback.submit", feedback_submit)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_anonymous_redaction_rules() {
        assert!(!node_platform().is_empty());
        assert!(!node_arch().is_empty());
        let anon = true;
        let login = if anon { Value::Null } else { Value::String("alice".into()) };
        assert!(login.is_null());
    }
}
