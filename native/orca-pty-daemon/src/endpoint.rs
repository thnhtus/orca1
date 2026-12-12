//! Canonical endpoint publication, ported from `daemon-endpoint-ownership.ts` and
//! `daemon-endpoint-probe.ts`. Read `src/main/daemon/AGENTS.md` before changing anything here.
//!
//! Invariants:
//! - Only a daemon publishing itself may replace the canonical entry, and only after proving the
//!   incumbent dead. No actor removes a name it did not create.
//! - "Can't tell" is never "dead": only `refused`/`missing` prove death.
//! - `link` first (fails loudly on a live name), then `rename` (atomic) — never `unlink`+`link`.
//! - Identity is `dev+ino`, never birth time.

#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::io::ErrorKind;
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
const PUBLISH_ATTEMPTS: usize = 3;

/// Connected proves a listener; missing/refused prove death; unknown proves nothing.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketProbeOutcome {
    Connected,
    Missing,
    Refused,
    Unknown,
}

#[cfg(unix)]
pub fn endpoint_is_proven_dead(outcome: SocketProbeOutcome) -> bool {
    matches!(
        outcome,
        SocketProbeOutcome::Refused | SocketProbeOutcome::Missing
    )
}

/// lstat keeps dangling symlinks visible: they occupy the name but cannot serve it.
#[cfg(unix)]
fn entry_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(path)
        .ok()
        .map(|meta| (meta.dev(), meta.ino()))
}

#[cfg(unix)]
fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_socket())
        .unwrap_or(false)
}

/// Port of `probeSocketConnect`, with the same outcome mapping. A connect to a Unix socket is
/// immediate (the kernel answers), so no timeout can turn "can't tell" into "dead".
#[cfg(unix)]
pub fn probe_socket_connect(path: &Path) -> SocketProbeOutcome {
    use std::os::unix::net::UnixStream;
    if let Err(error) = fs::symlink_metadata(path) {
        return match error.kind() {
            ErrorKind::NotFound => SocketProbeOutcome::Missing,
            _ => SocketProbeOutcome::Unknown,
        };
    }
    // A non-socket entry (regular file, dangling symlink) cannot serve, exactly like ENOTSOCK.
    if !is_socket(path) {
        return SocketProbeOutcome::Refused;
    }
    match UnixStream::connect(path) {
        Ok(_socket) => SocketProbeOutcome::Connected,
        Err(error) => match error.kind() {
            // A dangling symlink occupies the name but its target is gone: the name cannot serve.
            ErrorKind::ConnectionRefused | ErrorKind::NotFound => SocketProbeOutcome::Refused,
            _ => SocketProbeOutcome::Unknown,
        },
    }
}

#[cfg(unix)]
fn probe_safely(path: &Path) -> SocketProbeOutcome {
    std::panic::catch_unwind(|| probe_socket_connect(path)).unwrap_or(SocketProbeOutcome::Unknown)
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishOutcome {
    /// `identity` is None on filesystems without stable inode identity.
    Published { identity: Option<(u64, u64)> },
    /// Adopt the live owner; never fork beside it.
    Occupied,
    /// Publication lost a race; this daemon must not serve.
    Lost,
    /// Leave an unclassified incumbent alone.
    Inconclusive,
}

#[cfg(unix)]
fn random_bind_path(canonical: &Path) -> PathBuf {
    let mut suffix = [0u8; 5];
    getrandom::fill(&mut suffix).expect("OS randomness");
    let hex: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
    canonical
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".p{hex}"))
}

#[cfg(unix)]
fn is_link_unsupported(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::Unsupported
    ) || matches!(error.raw_os_error(), Some(38) | Some(45) | Some(95))
}

#[cfg(unix)]
fn replace_proven_dead(
    bound: &Path,
    canonical: &Path,
    absent_is_stable: bool,
) -> Option<PublishOutcome> {
    // Capture before probing so a stalled probe cannot authorize replacing a different entry.
    let proven = entry_identity(canonical);
    let outcome = probe_safely(canonical);
    if outcome == SocketProbeOutcome::Connected {
        return Some(PublishOutcome::Occupied);
    }
    if !endpoint_is_proven_dead(outcome) {
        return Some(PublishOutcome::Inconclusive);
    }
    let same = match (&proven, &entry_identity(canonical)) {
        (Some(a), Some(b)) => a == b,
        (None, None) => absent_is_stable,
        _ => false,
    };
    if !same {
        // A name change invalidates the death proof; retry.
        return None;
    }
    // Re-probe: a replacement can reuse the dead entry's inode and pass continuity.
    let still_dead = probe_safely(canonical);
    if still_dead == SocketProbeOutcome::Connected {
        return Some(PublishOutcome::Occupied);
    }
    if !endpoint_is_proven_dead(still_dead) {
        return Some(PublishOutcome::Inconclusive);
    }
    if let Err(error) = fs::rename(bound, canonical) {
        return Some(if error.kind() == ErrorKind::NotFound {
            PublishOutcome::Lost
        } else {
            PublishOutcome::Inconclusive
        });
    }
    Some(confirm_published(canonical))
}

#[cfg(unix)]
fn confirm_published(canonical: &Path) -> PublishOutcome {
    match entry_identity(canonical) {
        Some(identity) => PublishOutcome::Published {
            identity: Some(identity),
        },
        None => PublishOutcome::Lost,
    }
}

/// Binds a private `.p<hex>` name, claims the canonical name, and replaces only a proven-dead
/// incumbent. `bind` must create the listening socket at the private path and keep it alive
/// (e.g. stash it in a Vec the caller owns); a dropped listener leaves a dead entry.
#[cfg(unix)]
pub fn publish_endpoint<F>(canonical: &Path, mut bind: F) -> Result<PublishOutcome, String>
where
    F: FnMut(&Path) -> Result<(), String>,
{
    for _ in 0..PUBLISH_ATTEMPTS {
        let bound = random_bind_path(canonical);
        // A stale private name from a crash is ours to clear: we just chose it.
        let _ = fs::remove_file(&bound);
        bind(&bound)?;
        match fs::hard_link(&bound, canonical) {
            Ok(()) => {
                let _ = fs::remove_file(&bound);
                return Ok(confirm_published(canonical));
            }
            Err(error)
                if error.kind() == ErrorKind::AlreadyExists || is_link_unsupported(&error) =>
            {
                let absent_is_stable = is_link_unsupported(&error);
                let outcome = replace_proven_dead(&bound, canonical, absent_is_stable);
                let _ = fs::remove_file(&bound);
                match outcome {
                    Some(outcome) => return Ok(outcome),
                    // A name change invalidated the evidence; retry.
                    None => continue,
                }
            }
            Err(error) => {
                let _ = fs::remove_file(&bound);
                return Err(format!("link {}: {error}", canonical.display()));
            }
        }
    }
    Ok(PublishOutcome::Inconclusive)
}

/// Only positive loss evidence may retire a daemon.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnershipState {
    Owned,
    Lost,
    Indeterminate,
}

#[cfg(unix)]
pub fn ownership_state(canonical: &Path, owned: Option<(u64, u64)>) -> OwnershipState {
    let Some(owned) = owned else {
        return OwnershipState::Indeterminate;
    };
    match entry_identity(canonical) {
        Some(current) if current == owned => OwnershipState::Owned,
        Some(_) => OwnershipState::Lost,
        None => OwnershipState::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    /// Unique scratch dir without a tempfile dependency.
    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new() -> Self {
            let mut suffix = [0u8; 6];
            getrandom::fill(&mut suffix).expect("OS randomness");
            let hex: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
            let path = std::env::temp_dir().join(format!("orca-pty-daemon-test-{hex}"));
            std::fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Binds and keeps the listener alive for as long as the caller's vec lives.
    fn bind_keeping(listeners: &mut Vec<UnixListener>, path: &Path) -> Result<(), String> {
        let listener = UnixListener::bind(path)
            .map_err(|error| format!("bind {}: {error}", path.display()))?;
        listeners.push(listener);
        Ok(())
    }

    #[test]
    fn only_refused_and_missing_prove_death() {
        assert!(endpoint_is_proven_dead(SocketProbeOutcome::Refused));
        assert!(endpoint_is_proven_dead(SocketProbeOutcome::Missing));
        assert!(!endpoint_is_proven_dead(SocketProbeOutcome::Connected));
        assert!(!endpoint_is_proven_dead(SocketProbeOutcome::Unknown));
    }

    #[test]
    fn publishes_over_absent_endpoint_and_probes_own_socket() {
        let dir = TempDir::new();
        let canonical = dir.path().join("daemon-v63.sock");
        let mut listeners = Vec::new();
        let outcome =
            publish_endpoint(&canonical, |path| bind_keeping(&mut listeners, path)).unwrap();
        assert!(matches!(outcome, PublishOutcome::Published { .. }));
        assert_eq!(
            probe_socket_connect(&canonical),
            SocketProbeOutcome::Connected
        );
    }

    #[test]
    fn adopts_a_live_incumbent_instead_of_replacing_it() {
        let dir = TempDir::new();
        let canonical = dir.path().join("daemon-v63.sock");
        let incumbent = UnixListener::bind(&canonical).unwrap();
        let mut listeners = Vec::new();
        let outcome =
            publish_endpoint(&canonical, |path| bind_keeping(&mut listeners, path)).unwrap();
        assert_eq!(outcome, PublishOutcome::Occupied);
        // The incumbent still owns the name and still serves it.
        assert_eq!(
            probe_socket_connect(&canonical),
            SocketProbeOutcome::Connected
        );
        drop(incumbent);
    }

    #[test]
    fn replaces_a_proven_dead_entry() {
        let dir = TempDir::new();
        let canonical = dir.path().join("daemon-v63.sock");
        drop(UnixListener::bind(&canonical).unwrap());
        // Dropping the listener leaves a dead entry behind on macOS.
        assert_eq!(
            probe_socket_connect(&canonical),
            SocketProbeOutcome::Refused
        );
        let mut listeners = Vec::new();
        let outcome =
            publish_endpoint(&canonical, |path| bind_keeping(&mut listeners, path)).unwrap();
        assert!(matches!(outcome, PublishOutcome::Published { .. }));
        assert_eq!(
            probe_socket_connect(&canonical),
            SocketProbeOutcome::Connected
        );
    }

    #[test]
    fn dangling_symlink_occupies_the_name_but_is_proven_dead() {
        let dir = TempDir::new();
        let canonical = dir.path().join("daemon-v63.sock");
        std::os::unix::fs::symlink(dir.path().join("gone"), &canonical).unwrap();
        assert_eq!(
            probe_socket_connect(&canonical),
            SocketProbeOutcome::Refused
        );
        let mut listeners = Vec::new();
        let outcome =
            publish_endpoint(&canonical, |path| bind_keeping(&mut listeners, path)).unwrap();
        assert!(matches!(outcome, PublishOutcome::Published { .. }));
    }

    #[test]
    fn ownership_is_lost_only_on_positive_evidence() {
        let dir = TempDir::new();
        let canonical = dir.path().join("daemon-v63.sock");
        let mut listeners = Vec::new();
        let outcome =
            publish_endpoint(&canonical, |path| bind_keeping(&mut listeners, path)).unwrap();
        let PublishOutcome::Published { identity } = outcome else {
            panic!("expected published");
        };
        assert_eq!(ownership_state(&canonical, identity), OwnershipState::Owned);
        assert_eq!(
            ownership_state(&canonical, None),
            OwnershipState::Indeterminate
        );
        let other = dir.path().join("other.sock");
        assert_eq!(ownership_state(&other, identity), OwnershipState::Lost);
    }
}
