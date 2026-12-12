//! Ownership-checked cleanup of the daemon's own token/PID artifacts, ported from
//! `claimAndUnlinkOwnedFile` in `daemon-spawner.ts`: claim the entry by rename first, inspect the
//! claimed copy, delete only if it is ours, otherwise put it back. The canonical endpoint is
//! never removed on shutdown (see `endpoint.rs`).

use std::fs;
use std::path::Path;

fn claim_and_unlink_owned(file_path: &Path, owns_content: impl Fn(&str) -> bool) -> bool {
    let claimed = file_path.with_file_name(format!(
        "{}.hold-{}-{}",
        file_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        std::process::id(),
        crate::random_hex(8)
    ));
    if fs::rename(file_path, &claimed).is_err() {
        return false;
    }
    let owned = fs::read_to_string(&claimed)
        .map(|content| owns_content(&content))
        .unwrap_or(false);
    if owned {
        let _ = fs::remove_file(&claimed);
        return true;
    }
    // Preserve ownership evidence when validation fails.
    let _ = fs::rename(&claimed, file_path);
    false
}

/// Unlinks the token file only if it still holds `expected_token`.
pub fn unlink_owned_token(token_path: &Path, expected_token: &str) -> bool {
    claim_and_unlink_owned(token_path, |content| content.trim() == expected_token)
}

/// Unlinks the PID record only if it still names this process and launch nonce.
pub fn unlink_owned_pid_record(pid_path: &Path, expected_pid: u32, launch_nonce: &str) -> bool {
    claim_and_unlink_owned(pid_path, |content| {
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(content.trim()) else {
            return false;
        };
        parsed.get("pid").and_then(serde_json::Value::as_u64) == Some(u64::from(expected_pid))
            && parsed
                .get("launchNonce")
                .and_then(serde_json::Value::as_str)
                == Some(launch_nonce)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir() -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("orca-pty-daemon-cleanup-{}", crate::random_hex(6)));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn removes_only_artifacts_that_are_ours() {
        let dir = scratch_dir();
        let token = dir.join("daemon-v63.token");
        fs::write(&token, "mine").unwrap();
        assert!(!unlink_owned_token(&token, "someone-else"));
        assert!(token.exists(), "a foreign token must survive cleanup");
        assert!(unlink_owned_token(&token, "mine"));
        assert!(!token.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pid_record_must_match_pid_and_nonce() {
        let dir = scratch_dir();
        let pid = dir.join("daemon-v63.pid");
        fs::write(&pid, r#"{"pid":42,"launchNonce":"n1"}"#).unwrap();
        assert!(!unlink_owned_pid_record(&pid, 42, "other"));
        assert!(!unlink_owned_pid_record(&pid, 7, "n1"));
        assert!(unlink_owned_pid_record(&pid, 42, "n1"));
        assert!(!pid.exists());
        let _ = fs::remove_dir_all(dir);
    }
}
