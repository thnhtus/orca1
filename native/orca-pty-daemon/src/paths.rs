//! Runtime artifact paths, ported from `daemon-socket-endpoint-path.ts` and
//! `daemon-runtime-dir.ts`. The canonical names must stay byte-identical to the Electron
//! daemon's so both hosts address the same endpoint.
//!
//! `resolve_socket_path` is the relocation entry point for callers that compute the endpoint
//! themselves; the daemon receives `--socket` from its launcher today.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Must match `SHORT_DAEMON_SOCKET_DIR_PREFIX` in `daemon-socket-endpoint-path.ts`.
pub const SHORT_DAEMON_SOCKET_DIR_PREFIX: &str = "/tmp/.orca-daemon-";

pub fn daemon_runtime_dir(user_data: &Path) -> PathBuf {
    user_data.join("daemon")
}

pub fn socket_file_name(protocol_version: u32) -> String {
    format!("daemon-v{protocol_version}.sock")
}

pub fn token_file_name(protocol_version: u32) -> String {
    format!("daemon-v{protocol_version}.token")
}

pub fn pid_file_name(protocol_version: u32) -> String {
    format!("daemon-v{protocol_version}.pid")
}

/// sun_path is 104 bytes on macOS (including the NUL) and 108 on Linux.
fn unix_socket_path_limit(platform: &str) -> usize {
    if platform == "darwin" {
        103
    } else {
        107
    }
}

/// Same hash and layout as `shortDaemonSocketDir`: `/tmp/.orca-daemon-<uid>/<sha256[:12]>`.
pub fn short_daemon_socket_dir(runtime_dir: &Path, uid: u32) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(runtime_dir.to_string_lossy().as_bytes());
    let hash: String = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    PathBuf::from(format!("{SHORT_DAEMON_SOCKET_DIR_PREFIX}{uid}/{hash}"))
}

/// Relocates only when the preferred path cannot fit, exactly like `resolveDaemonUnixSocketPath`.
pub fn resolve_socket_path(
    runtime_dir: &Path,
    socket_name: &str,
    platform: &str,
    uid: Option<u32>,
) -> PathBuf {
    let preferred = runtime_dir.join(socket_name);
    let Some(uid) = uid else {
        return preferred;
    };
    if preferred.to_string_lossy().len() <= unix_socket_path_limit(platform) {
        return preferred;
    }
    short_daemon_socket_dir(runtime_dir, uid).join(socket_name)
}

/// Refuses untrusted directories instead of repairing their permissions.
#[cfg(unix)]
pub fn ensure_private_dir(dir: &Path, uid: u32) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|error| format!("create {}: {error}", dir.display()))?;
    }
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|error| format!("stat {}: {error}", dir.display()))?;
    if !meta.is_dir() || meta.uid() != uid || meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{} is not a private directory owned by this user",
            dir.display()
        ));
    }
    Ok(())
}

/// Guards against a planted listener at the predictable short path receiving the hello token.
#[cfg(unix)]
pub fn ensure_socket_dir(socket_path: &Path, uid: Option<u32>) -> Result<(), String> {
    let Some(uid) = uid else {
        return Ok(());
    };
    let text = socket_path.to_string_lossy();
    let prefix = format!("{SHORT_DAEMON_SOCKET_DIR_PREFIX}{uid}/");
    if !text.starts_with(&prefix) {
        return Ok(());
    }
    let Some(runtime_dir) = socket_path.parent() else {
        return Ok(());
    };
    let Some(parent) = runtime_dir.parent() else {
        return Ok(());
    };
    ensure_private_dir(parent, uid)?;
    ensure_private_dir(runtime_dir, uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_preferred_path_when_it_fits() {
        let runtime = Path::new("/Users/test/Library/Application Support/orca/daemon");
        assert_eq!(
            resolve_socket_path(runtime, "daemon-v63.sock", "darwin", Some(501)),
            runtime.join("daemon-v63.sock")
        );
    }

    #[test]
    fn relocates_overlong_path_into_uid_scoped_hashed_dir() {
        let runtime = Path::new("/Users/someone/Library/Application Support/orca/profiles/a-long-profile-identifier/daemon");
        let resolved = resolve_socket_path(runtime, "daemon-v63.sock", "darwin", Some(501));
        let text = resolved.to_string_lossy();
        assert!(text.starts_with("/tmp/.orca-daemon-501/"), "{text}");
        assert!(text.ends_with("/daemon-v63.sock"));
        let hash_dir = resolved.parent().unwrap().file_name().unwrap();
        assert_eq!(hash_dir.to_string_lossy().len(), 12);
        assert_eq!(
            resolved,
            resolve_socket_path(runtime, "daemon-v63.sock", "darwin", Some(501)),
            "hash must be deterministic"
        );
    }

    #[test]
    fn canonical_artifact_names_match_the_electron_daemon() {
        assert_eq!(socket_file_name(63), "daemon-v63.sock");
        assert_eq!(token_file_name(63), "daemon-v63.token");
        assert_eq!(pid_file_name(63), "daemon-v63.pid");
    }
}
