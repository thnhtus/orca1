#![allow(dead_code)]

use std::io::ErrorKind;
use std::path::Path;

/// Non-destructive endpoint liveness classification following `src/main/daemon/AGENTS.md`:
/// - Only `Connected` proves an active daemon holds the endpoint.
/// - Only `NotFound` / `ConnectionRefused` prove the endpoint is dead.
/// - `PermissionDenied` / `TimedOut` / other errors are `Indeterminate` and MUST NEVER be
///   collapsed into `Dead` (doing so would unlink a live daemon's socket).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointLiveness {
    Occupied,
    Dead,
    Indeterminate,
}

pub fn classify_connect_error(kind: ErrorKind) -> EndpointLiveness {
    match kind {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => EndpointLiveness::Dead,
        _ => EndpointLiveness::Indeterminate,
    }
}

/// Probes a Unix domain socket without mutating, unlinking, or renaming the directory entry.
#[cfg(unix)]
pub fn probe_unix_endpoint(socket_path: &Path) -> EndpointLiveness {
    use std::os::unix::net::UnixStream;
    match UnixStream::connect(socket_path) {
        Ok(_stream) => EndpointLiveness::Occupied,
        Err(error) => classify_connect_error(error.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_collapses_permission_or_timeout_errors_into_dead() {
        assert_eq!(classify_connect_error(ErrorKind::NotFound), EndpointLiveness::Dead);
        assert_eq!(
            classify_connect_error(ErrorKind::ConnectionRefused),
            EndpointLiveness::Dead
        );
        assert_eq!(
            classify_connect_error(ErrorKind::PermissionDenied),
            EndpointLiveness::Indeterminate
        );
        assert_eq!(
            classify_connect_error(ErrorKind::TimedOut),
            EndpointLiveness::Indeterminate
        );
        assert_eq!(
            classify_connect_error(ErrorKind::Interrupted),
            EndpointLiveness::Indeterminate
        );
    }

    #[cfg(unix)]
    #[test]
    fn probes_missing_and_live_unix_socket_without_removing_entry() {
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join("orca-daemon-probe-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sock = dir.join("daemon.sock");
        assert_eq!(probe_unix_endpoint(&sock), EndpointLiveness::Dead);

        let listener = UnixListener::bind(&sock).unwrap();
        assert_eq!(probe_unix_endpoint(&sock), EndpointLiveness::Occupied);
        drop(listener);
        // Socket file still exists on disk after listener drops, and probe reports Dead without unlinking it.
        assert_eq!(probe_unix_endpoint(&sock), EndpointLiveness::Dead);
        assert!(sock.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
