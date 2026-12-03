use serde_json::{json, Value};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const DAEMON_PROTOCOL_VERSION: u32 = 63;

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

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

pub fn resolve_daemon_runtime_dir(user_data: &Path) -> PathBuf {
    if let Some(dir) = std::env::var_os("ORCA_DAEMON_RUNTIME_DIR") {
        let trimmed = dir.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    user_data.join("daemon")
}

pub fn daemon_socket_path(runtime_dir: &Path, protocol_version: u32) -> PathBuf {
    runtime_dir.join(format!("daemon-v{protocol_version}.sock"))
}

pub fn daemon_token_path(runtime_dir: &Path, protocol_version: u32) -> PathBuf {
    runtime_dir.join(format!("daemon-v{protocol_version}.token"))
}

/// Probes a Unix domain socket without mutating, unlinking, or renaming the directory entry.
#[cfg(unix)]
#[allow(dead_code)]
pub fn probe_unix_endpoint(socket_path: &Path) -> EndpointLiveness {
    use std::os::unix::net::UnixStream;
    match UnixStream::connect(socket_path) {
        Ok(_stream) => EndpointLiveness::Occupied,
        Err(error) => classify_connect_error(error.kind()),
    }
}

/// Sends a single authenticated NDJSON control RPC request to the Terminal Daemon over a Unix
/// domain socket (macOS/Linux) using the exact `HelloMessage` + `id`/`type`/`payload` wire shape
/// from `src/main/daemon/protocol/`.
#[cfg(unix)]
pub fn send_control_rpc(
    socket_path: &Path,
    token_path: &Path,
    protocol_version: u32,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let token = std::fs::read_to_string(token_path)
        .map_err(|error| format!("read daemon token {}: {error}", token_path.display()))?
        .trim()
        .to_string();
    if token.is_empty() {
        return Err("daemon token file is empty".to_string());
    }

    let mut stream = UnixStream::connect(socket_path)
        .map_err(|error| format!("connect terminal daemon {}: {error}", socket_path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let hello = json!({
        "type": "hello",
        "version": protocol_version,
        "token": token,
        "clientId": format!("orca-tauri-{}", std::process::id()),
        "role": "control",
    });
    let mut line = serde_json::to_string(&hello)
        .map_err(|error| format!("serialize daemon hello: {error}"))?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|error| format!("write daemon hello: {error}"))?;

    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|error| format!("clone daemon stream: {error}"))?,
    );
    let mut hello_reply_line = String::new();
    reader
        .read_line(&mut hello_reply_line)
        .map_err(|error| format!("read daemon hello response: {error}"))?;
    let hello_reply: Value = serde_json::from_str(hello_reply_line.trim())
        .map_err(|error| format!("parse daemon hello response: {error}"))?;
    if hello_reply.get("ok").and_then(Value::as_bool) != Some(true) {
        let reason = hello_reply
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("hello rejected");
        return Err(format!("daemon hello failed: {reason}"));
    }

    let req_id = format!("tauri-{}", NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed));
    let mut req = serde_json::Map::new();
    req.insert("id".into(), Value::String(req_id.clone()));
    req.insert("type".into(), Value::String(request_type.to_string()));
    if let Some(payload) = payload {
        req.insert("payload".into(), payload);
    }
    let mut req_line = serde_json::to_string(&Value::Object(req))
        .map_err(|error| format!("serialize daemon request: {error}"))?;
    req_line.push('\n');
    stream
        .write_all(req_line.as_bytes())
        .map_err(|error| format!("write daemon request '{request_type}': {error}"))?;

    for _ in 0..64 {
        let mut resp_line = String::new();
        let read = reader
            .read_line(&mut resp_line)
            .map_err(|error| format!("read daemon response '{request_type}': {error}"))?;
        if read == 0 {
            return Err(format!(
                "daemon closed connection waiting for '{request_type}'"
            ));
        }
        let Ok(resp) = serde_json::from_str::<Value>(resp_line.trim()) else {
            continue;
        };
        if resp.get("id").and_then(Value::as_str) != Some(req_id.as_str()) {
            continue;
        }
        if resp.get("ok").and_then(Value::as_bool) == Some(false) {
            let err = resp
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("daemon request failed");
            return Err(err.to_string());
        }
        return Ok(resp
            .get("payload")
            .cloned()
            .or_else(|| resp.get("result").cloned())
            .unwrap_or(resp));
    }
    Err(format!(
        "timed out matching daemon response for '{request_type}'"
    ))
}

#[cfg(not(unix))]
pub fn send_control_rpc(
    _socket_path: &Path,
    _token_path: &Path,
    _protocol_version: u32,
    request_type: &str,
    _payload: Option<Value>,
) -> Result<Value, String> {
    Err(format!(
        "Windows named-pipe daemon RPC for '{request_type}' is not wired yet (D2.2)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_collapses_permission_or_timeout_errors_into_dead() {
        assert_eq!(
            classify_connect_error(ErrorKind::NotFound),
            EndpointLiveness::Dead
        );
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
        // The kernel can still complete connects queued on the closed listener for a moment.
        let mut liveness = EndpointLiveness::Occupied;
        for _ in 0..50 {
            liveness = probe_unix_endpoint(&sock);
            if liveness == EndpointLiveness::Dead {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(liveness, EndpointLiveness::Dead);
        // A connect probe must never unlink the daemon's canonical endpoint.
        assert!(sock.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn performs_hello_handshake_and_ndjson_control_rpc_round_trip() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = std::env::temp_dir().join("orca-daemon-rpc-roundtrip-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sock = daemon_socket_path(&dir, DAEMON_PROTOCOL_VERSION);
        let token = daemon_token_path(&dir, DAEMON_PROTOCOL_VERSION);
        std::fs::write(&token, "secret-test-token\n").unwrap();

        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut hello_line = String::new();
            reader.read_line(&mut hello_line).unwrap();
            let hello: Value = serde_json::from_str(hello_line.trim()).unwrap();
            assert_eq!(hello["type"], "hello");
            assert_eq!(hello["token"], "secret-test-token");
            assert_eq!(hello["role"], "control");
            stream
                .write_all(b"{\"type\":\"hello\",\"ok\":true,\"daemonIdentity\":{\"pid\":42,\"startedAtMs\":1,\"launchNonce\":\"n\"}}\n")
                .unwrap();

            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let req: Value = serde_json::from_str(req_line.trim()).unwrap();
            assert_eq!(req["type"], "listSessions");
            let reply = json!({
                "id": req["id"],
                "ok": true,
                "payload": { "sessions": [{ "sessionId": "pty-1", "state": "running" }] }
            });
            stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
        });

        let result =
            send_control_rpc(&sock, &token, DAEMON_PROTOCOL_VERSION, "listSessions", None).unwrap();
        assert_eq!(result["sessions"][0]["sessionId"], "pty-1");

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
