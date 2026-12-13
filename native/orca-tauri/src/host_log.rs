use crate::storage;
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_string();
    for prefix in ["ghp_", "github_pat_", "glpat-", "sk-", "xoxb-", "xoxp-"] {
        while let Some(idx) = out.find(prefix) {
            let end = out[idx..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
                .map_or(out.len(), |rel| idx + rel);
            out.replace_range(idx..end, "[REDACTED]");
        }
    }
    for key in [
        "deviceToken",
        "apiKey",
        "password",
        "accessToken",
        "refreshToken",
        "secret",
        "token",
        "authorization",
        "cookie",
        "privateKey",
        "clientSecret",
    ] {
        let needle = format!("\"{key}\":\"");
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(&needle) {
            let val_start = search_from + rel + needle.len();
            if let Some(val_end_rel) = out[val_start..].find('"') {
                let val_end = val_start + val_end_rel;
                out.replace_range(val_start..val_end, "[REDACTED]");
                search_from = val_start + "[REDACTED]".len();
            } else {
                break;
            }
        }
    }
    if let Some(idx) = out.find("Bearer ") {
        let tok_start = idx + "Bearer ".len();
        let tok_end = out[tok_start..]
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .map_or(out.len(), |rel| tok_start + rel);
        if tok_end > tok_start {
            out.replace_range(tok_start..tok_end, "[REDACTED]");
        }
    }
    out
}

pub fn log_event_to_dir(logs_dir: &Path, level: &str, event: &str, detail: &str) {
    let _ = fs::create_dir_all(logs_dir);
    let log_path = logs_dir.join("tauri-host.log");
    if let Ok(meta) = fs::metadata(&log_path) {
        if meta.len() >= MAX_LOG_BYTES {
            let rotated = logs_dir.join("tauri-host.1.log");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(&log_path, &rotated);
        }
    }
    let line = json!({
        "ts": storage::now_millis(),
        "level": level,
        "event": event,
        "detail": redact_secrets(detail),
    });
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn log_event(level: &str, event: &str, detail: &str) {
    if let Some(dir) = storage::fallback_logs_dir() {
        log_event_to_dir(&dir, level, event, detail);
    }
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .is_ok_and(|o| {
                let s = String::from_utf8_lossy(&o.stdout);
                s.contains(&pid.to_string())
            })
    }
}

pub struct SingleInstanceGuard {
    lock_path: PathBuf,
}

impl SingleInstanceGuard {
    pub fn acquire_in_dir(dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("create lock dir {}: {e}", dir.display()))?;
        let lock_path = dir.join("orca-tauri.lock");
        if lock_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&lock_path) {
                if let Ok(existing_pid) = raw.trim().parse::<u32>() {
                    if existing_pid != std::process::id() && is_pid_alive(existing_pid) {
                        return Err(format!(
                            "Another Orca Tauri instance is already running (pid {existing_pid})"
                        ));
                    }
                }
            }
            let _ = fs::remove_file(&lock_path);
        }
        fs::write(&lock_path, std::process::id().to_string())
            .map_err(|e| format!("write lockfile {}: {e}", lock_path.display()))?;
        Ok(Self { lock_path })
    }

    pub fn acquire_for_app() -> Result<Option<Self>, String> {
        let smoke = std::env::var("ORCA_TAURI_SMOKE").is_ok_and(|v| !v.trim().is_empty());
        let headless = std::env::var("ORCA_E2E_HEADLESS").is_ok_and(|v| v == "1");
        if smoke || headless {
            return Ok(None);
        }
        let Some(logs_dir) = storage::fallback_logs_dir() else {
            return Ok(None);
        };
        let user_data = logs_dir.parent().unwrap_or(&logs_dir).to_path_buf();
        Self::acquire_in_dir(&user_data).map(Some)
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_json_secret_fields() {
        let sample = r#"auth failed for Bearer sec_tok_123 and ghp_secret123456 with {"deviceToken":"my-secret","other":"ok"}"#;
        let clean = redact_secrets(sample);
        assert!(!clean.contains("ghp_secret123456"));
        assert!(!clean.contains("sec_tok_123"));
        assert!(!clean.contains("my-secret"));
        assert!(clean.contains("[REDACTED]"));
        assert!(clean.contains("\"other\":\"ok\""));
    }

    #[test]
    fn single_instance_lock_creates_reclaims_stale_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!(
            "orca-lock-test-{}-{}",
            std::process::id(),
            storage::now_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Stale PID should be reclaimed cleanly.
        fs::write(dir.join("orca-tauri.lock"), "99999999").unwrap();
        {
            let guard = SingleInstanceGuard::acquire_in_dir(&dir).unwrap();
            let raw = fs::read_to_string(&guard.lock_path).unwrap();
            assert_eq!(raw, std::process::id().to_string());
        }
        assert!(!dir.join("orca-tauri.lock").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod redact_extra_tests {
    use super::redact_secrets;

    #[test]
    fn redacts_bearer_and_extra_json_keys() {
        let sample = r#"authorization: Bearer abc.def-123 token={"secret":"shh","cookie":"sid=1","clientSecret":"cs","normal":"keep"}"#;
        let clean = redact_secrets(sample);
        assert!(!clean.contains("abc.def-123"));
        assert!(!clean.contains("shh"));
        assert!(!clean.contains("sid=1"));
        assert!(!clean.contains("\"cs\""));
        assert!(clean.contains("keep"));
    }
}
