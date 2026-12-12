//! Client side of the Rust daemon fallback: discovers and launches `orca-pty-daemon` when the
//! Node daemon is not serving this endpoint. ADR 0004 keeps both daemons on the same protocol,
//! so callers never learn which one answered.

use crate::daemon_client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The binary shipped beside the app: `<exe dir>/orca-pty-daemon`, or `<exe dir>/bin/...`.
pub fn resolve_daemon_binary() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("ORCA_PTY_DAEMON_PATH") {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return Some(path);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [
        dir.join("orca-pty-daemon"),
        dir.join("bin").join("orca-pty-daemon"),
    ]
    .into_iter()
    .find(|candidate| candidate.is_file())
}

fn launched_child() -> &'static Mutex<Option<std::process::Child>> {
    static CHILD: OnceLock<Mutex<Option<std::process::Child>>> = OnceLock::new();
    CHILD.get_or_init(|| Mutex::new(None))
}

/// Starts the daemon detached from this process's stdin/stdout. Returns false when another
/// launch already happened or the binary is missing.
pub fn launch_daemon(binary: &Path, socket_path: &Path, token_path: &Path) -> Result<(), String> {
    let mut guard = launched_child()
        .lock()
        .map_err(|_| "daemon launch lock poisoned".to_string())?;
    if let Some(child) = guard.as_mut() {
        // A finished child can be forgotten; a live one means we already launched.
        if child.try_wait().ok().flatten().is_none() {
            return Ok(());
        }
    }
    let runtime_dir = socket_path.parent().unwrap_or_else(|| Path::new("."));
    let pid_path = runtime_dir.join(format!(
        "daemon-v{}.pid",
        daemon_client::DAEMON_PROTOCOL_VERSION
    ));
    let launch_nonce = format!("{}-{}", std::process::id(), crate::storage::now_millis());
    let mut command = std::process::Command::new(binary);
    command
        .arg("--socket")
        .arg(socket_path)
        .arg("--token")
        .arg(token_path)
        .arg("--pid-record")
        .arg(&pid_path)
        .arg("--launch-nonce")
        .arg(&launch_nonce)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let child = command
        .spawn()
        .map_err(|error| format!("spawn {}: {error}", binary.display()))?;
    *guard = Some(child);
    Ok(())
}

/// Probes the endpoint, launching the Rust daemon once if nothing serves it.
pub fn ensure_daemon_running(socket_path: &Path, token_path: &Path) {
    if daemon_client::probe_daemon_endpoint(
        socket_path.parent().unwrap_or_else(|| Path::new(".")),
        daemon_client::DAEMON_PROTOCOL_VERSION,
    ) == daemon_client::EndpointLiveness::Occupied
    {
        return;
    }
    let Some(binary) = resolve_daemon_binary() else {
        return;
    };
    let _ = launch_daemon(&binary, socket_path, token_path);
    // Publication and token write happen before the daemon serves; give it a bounded moment.
    for _ in 0..100 {
        if daemon_client::probe_daemon_endpoint(
            socket_path.parent().unwrap_or_else(|| Path::new(".")),
            daemon_client::DAEMON_PROTOCOL_VERSION,
        ) == daemon_client::EndpointLiveness::Occupied
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// `send_paired_rpc` with the Rust daemon as a fallback when the Node daemon is absent.
pub fn send_rpc_with_fallback(
    app: &tauri::AppHandle,
    socket_path: &Path,
    token_path: &Path,
    protocol_version: u32,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    match daemon_client::send_paired_rpc(
        app,
        socket_path,
        token_path,
        protocol_version,
        request_type,
        payload.clone(),
    ) {
        Ok(value) => Ok(value),
        Err(first_error) => {
            ensure_daemon_running(socket_path, token_path);
            daemon_client::send_paired_rpc(
                app,
                socket_path,
                token_path,
                protocol_version,
                request_type,
                payload,
            )
            .map_err(|second_error| {
                format!("{first_error}; after starting orca-pty-daemon: {second_error}")
            })
        }
    }
}
