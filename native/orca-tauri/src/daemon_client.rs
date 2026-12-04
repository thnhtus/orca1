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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    Data {
        session_id: String,
        data: String,
        seq: Option<u64>,
        raw_length: Option<u64>,
        transformed: Option<bool>,
    },
    Exit {
        session_id: String,
        code: i64,
        incarnation_id: Option<String>,
    },
}

pub fn parse_stream_event(value: &Value) -> Option<StreamEvent> {
    if value.get("type").and_then(Value::as_str) != Some("event") {
        return None;
    }
    let event = value.get("event").and_then(Value::as_str)?;
    let session_id = value.get("sessionId").and_then(Value::as_str)?.to_string();
    let payload = value.get("payload")?;
    match event {
        "data" => {
            let data = payload.get("data").and_then(Value::as_str)?.to_string();
            Some(StreamEvent::Data {
                session_id,
                data,
                seq: payload.get("seq").and_then(Value::as_u64),
                raw_length: payload.get("rawLength").and_then(Value::as_u64),
                transformed: payload.get("transformed").and_then(Value::as_bool),
            })
        }
        "exit" => {
            let code = payload.get("code").and_then(Value::as_i64).unwrap_or(0);
            let incarnation_id = payload
                .get("incarnationId")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(StreamEvent::Exit {
                session_id,
                code,
                incarnation_id,
            })
        }
        _ => None,
    }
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

#[cfg(any(test, windows))]
pub fn windows_daemon_pipe_path(runtime_dir: &Path, protocol_version: u32) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(runtime_dir.to_string_lossy().as_bytes());
    let suffix: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    PathBuf::from(format!(
        r"\\?\pipe\orca-terminal-host-v{protocol_version}-{suffix}"
    ))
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

pub fn probe_daemon_endpoint(runtime_dir: &Path, protocol_version: u32) -> EndpointLiveness {
    #[cfg(unix)]
    {
        probe_unix_endpoint(&daemon_socket_path(runtime_dir, protocol_version))
    }
    #[cfg(windows)]
    {
        let pipe_path = windows_daemon_pipe_path(runtime_dir, protocol_version);
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pipe_path)
        {
            Ok(_) => EndpointLiveness::Occupied,
            Err(error) => classify_connect_error(error.kind()),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (runtime_dir, protocol_version);
        EndpointLiveness::Indeterminate
    }
}

fn read_daemon_token(token_path: &Path) -> Result<String, String> {
    let token = std::fs::read_to_string(token_path)
        .map_err(|error| format!("read daemon token {}: {error}", token_path.display()))?
        .trim()
        .to_string();
    if token.is_empty() {
        return Err("daemon token file is empty".to_string());
    }
    Ok(token)
}

fn send_hello_and_verify<W: std::io::Write, R: std::io::BufRead>(
    writer: &mut W,
    reader: &mut R,
    token: &str,
    protocol_version: u32,
    client_id: &str,
    role: &str,
) -> Result<(), String> {
    let hello = json!({
        "type": "hello",
        "version": protocol_version,
        "token": token,
        "clientId": client_id,
        "role": role,
    });
    let mut line = serde_json::to_string(&hello)
        .map_err(|error| format!("serialize daemon hello: {error}"))?;
    line.push('\n');
    writer
        .write_all(line.as_bytes())
        .map_err(|error| format!("write daemon hello: {error}"))?;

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
    Ok(())
}

#[cfg(unix)]
fn perform_hello(
    socket_path: &Path,
    token: &str,
    protocol_version: u32,
    client_id: &str,
    role: &str,
) -> Result<
    (
        std::os::unix::net::UnixStream,
        std::io::BufReader<std::os::unix::net::UnixStream>,
    ),
    String,
> {
    use std::io::BufReader;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = UnixStream::connect(socket_path)
        .map_err(|error| format!("connect terminal daemon {}: {error}", socket_path.display()))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|error| format!("clone daemon stream: {error}"))?,
    );
    send_hello_and_verify(
        &mut stream,
        &mut reader,
        token,
        protocol_version,
        client_id,
        role,
    )?;
    Ok((stream, reader))
}

fn write_and_read_rpc<W: std::io::Write, R: std::io::BufRead>(
    writer: &mut W,
    reader: &mut R,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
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
    writer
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

/// Sends a single authenticated NDJSON control RPC request to the Terminal Daemon over a Unix
/// domain socket (macOS/Linux) using the exact `HelloMessage` + `id`/`type`/`payload` wire shape
/// from `src/main/daemon/protocol/`.
#[cfg(unix)]
#[allow(dead_code)]
pub fn send_control_rpc(
    socket_path: &Path,
    token_path: &Path,
    protocol_version: u32,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    let token = read_daemon_token(token_path)?;
    let client_id = format!("orca-tauri-{}", std::process::id());
    let (mut writer, mut reader) =
        perform_hello(socket_path, &token, protocol_version, &client_id, "control")?;
    write_and_read_rpc(&mut writer, &mut reader, request_type, payload)
}

#[cfg(unix)]
pub struct PersistentDaemonClient {
    socket_path: PathBuf,
    protocol_version: u32,
    control_writer: std::os::unix::net::UnixStream,
    control_reader: std::io::BufReader<std::os::unix::net::UnixStream>,
    stream_handle: std::os::unix::net::UnixStream,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(unix)]
impl PersistentDaemonClient {
    pub fn connect(
        socket_path: &Path,
        token_path: &Path,
        protocol_version: u32,
        on_event: std::sync::Arc<dyn Fn(StreamEvent) + Send + Sync>,
    ) -> Result<Self, String> {
        use std::io::BufRead;
        use std::sync::{
            atomic::{AtomicBool, Ordering as AtomicOrdering},
            Arc,
        };

        let token = read_daemon_token(token_path)?;
        let client_id = format!(
            "orca-tauri-{}-{}",
            std::process::id(),
            NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed)
        );
        let (stream_handle, mut stream_reader) =
            perform_hello(socket_path, &token, protocol_version, &client_id, "stream")?;
        // Stream sockets block indefinitely waiting for PTY output between bursts.
        let _ = stream_handle.set_read_timeout(None);
        let (control_writer, control_reader) =
            perform_hello(socket_path, &token, protocol_version, &client_id, "control")?;

        let alive = Arc::new(AtomicBool::new(true));
        let thread_alive = Arc::clone(&alive);
        std::thread::spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                match stream_reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                            if let Some(event) = parse_stream_event(&value) {
                                on_event(event);
                            }
                        }
                    }
                }
            }
            thread_alive.store(false, AtomicOrdering::Relaxed);
        });

        Ok(Self {
            socket_path: socket_path.to_path_buf(),
            protocol_version,
            control_writer,
            control_reader,
            stream_handle,
            alive,
        })
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn matches(&self, socket_path: &Path, protocol_version: u32) -> bool {
        self.protocol_version == protocol_version && self.socket_path == socket_path
    }

    pub fn request(&mut self, request_type: &str, payload: Option<Value>) -> Result<Value, String> {
        let result = write_and_read_rpc(
            &mut self.control_writer,
            &mut self.control_reader,
            request_type,
            payload,
        );
        if result.is_err() {
            self.alive
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
        result
    }
}

#[cfg(unix)]
impl Drop for PersistentDaemonClient {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let _ = self.stream_handle.shutdown(std::net::Shutdown::Both);
        let _ = self.control_writer.shutdown(std::net::Shutdown::Both);
    }
}

fn make_stream_emitter(
    app: &tauri::AppHandle,
) -> std::sync::Arc<dyn Fn(StreamEvent) + Send + Sync> {
    use std::sync::Arc;
    use tauri::Emitter;

    let app_for_emit = app.clone();
    Arc::new(move |event| match event {
        StreamEvent::Data {
            session_id,
            data,
            seq,
            raw_length,
            transformed,
        } => {
            let mut map = serde_json::Map::new();
            map.insert("id".into(), Value::String(session_id));
            map.insert("data".into(), Value::String(data));
            if let Some(seq) = seq {
                map.insert("seq".into(), Value::from(seq));
            }
            if let Some(raw_length) = raw_length {
                map.insert("rawLength".into(), Value::from(raw_length));
            }
            if let Some(transformed) = transformed {
                map.insert("transformed".into(), Value::from(transformed));
            }
            let _ = app_for_emit.emit("host:pty:data", Value::Object(map));
        }
        StreamEvent::Exit {
            session_id,
            code,
            incarnation_id,
        } => {
            let mut map = serde_json::Map::new();
            map.insert("id".into(), Value::String(session_id));
            map.insert("code".into(), Value::from(code));
            if let Some(incarnation_id) = incarnation_id {
                map.insert("incarnationId".into(), Value::String(incarnation_id));
            }
            let _ = app_for_emit.emit("host:pty:exit", Value::Object(map));
        }
    })
}

#[cfg(unix)]
fn paired_client_cell() -> &'static std::sync::Mutex<Option<PersistentDaemonClient>> {
    static CLIENT: std::sync::OnceLock<std::sync::Mutex<Option<PersistentDaemonClient>>> =
        std::sync::OnceLock::new();
    CLIENT.get_or_init(|| std::sync::Mutex::new(None))
}

/// Closes the shared control/stream connections so the daemon can exit once its sessions end.
/// Quit keeps sessions alive unless the caller kills them, mirroring Electron's warm reattach.
#[cfg(unix)]
pub fn disconnect_paired_client() {
    if let Ok(mut guard) = paired_client_cell().lock() {
        // Dropping the client shuts both sockets down.
        *guard = None;
    }
}

#[cfg(not(unix))]
pub fn disconnect_paired_client() {}

#[cfg(unix)]
pub fn send_paired_rpc(
    app: &tauri::AppHandle,
    socket_path: &Path,
    token_path: &Path,
    protocol_version: u32,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    let cell = paired_client_cell();
    let mut guard = cell
        .lock()
        .map_err(|_| "daemon client lock poisoned".to_string())?;

    let needs_reconnect = guard
        .as_ref()
        .is_none_or(|c| !c.is_alive() || !c.matches(socket_path, protocol_version));
    if needs_reconnect {
        *guard = Some(PersistentDaemonClient::connect(
            socket_path,
            token_path,
            protocol_version,
            make_stream_emitter(app),
        )?);
    }

    let first_attempt = guard
        .as_mut()
        .expect("client initialized")
        .request(request_type, payload.clone());
    match first_attempt {
        Ok(val) => Ok(val),
        Err(err)
            if err.contains("daemon closed connection")
                || err.contains("write daemon request")
                || err.contains("read daemon response") =>
        {
            *guard = Some(PersistentDaemonClient::connect(
                socket_path,
                token_path,
                protocol_version,
                make_stream_emitter(app),
            )?);
            guard
                .as_mut()
                .expect("client re-initialized")
                .request(request_type, payload)
        }
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
pub fn send_paired_rpc(
    app: &tauri::AppHandle,
    socket_path: &Path,
    token_path: &Path,
    protocol_version: u32,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    use std::io::{BufRead, BufReader};

    let pipe_path = windows_daemon_pipe_path(
        socket_path.parent().unwrap_or(socket_path),
        protocol_version,
    );
    let token = read_daemon_token(token_path)?;
    let client_id = format!(
        "orca-tauri-{}-{}",
        std::process::id(),
        NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed)
    );

    let mut stream_conn = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe_path)
        .map_err(|error| format!("open daemon stream pipe {}: {error}", pipe_path.display()))?;
    let mut stream_reader = BufReader::new(
        stream_conn
            .try_clone()
            .map_err(|error| format!("clone daemon stream pipe: {error}"))?,
    );
    send_hello_and_verify(
        &mut stream_conn,
        &mut stream_reader,
        &token,
        protocol_version,
        &client_id,
        "stream",
    )?;
    let emitter = make_stream_emitter(app);
    std::thread::spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            match stream_reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                        if let Some(event) = parse_stream_event(&value) {
                            emitter(event);
                        }
                    }
                }
            }
        }
    });

    let mut control_writer = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pipe_path)
        .map_err(|error| format!("open daemon control pipe {}: {error}", pipe_path.display()))?;
    let mut control_reader = BufReader::new(
        control_writer
            .try_clone()
            .map_err(|error| format!("clone daemon control pipe: {error}"))?,
    );
    send_hello_and_verify(
        &mut control_writer,
        &mut control_reader,
        &token,
        protocol_version,
        &client_id,
        "control",
    )?;
    write_and_read_rpc(
        &mut control_writer,
        &mut control_reader,
        request_type,
        payload,
    )
}

#[cfg(not(any(unix, windows)))]
pub fn send_paired_rpc(
    _app: &tauri::AppHandle,
    _socket_path: &Path,
    _token_path: &Path,
    _protocol_version: u32,
    request_type: &str,
    _payload: Option<Value>,
) -> Result<Value, String> {
    Err(format!(
        "daemon RPC for '{request_type}' is not supported on this OS"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_pipe_path_formats_with_protocol_and_hash() {
        let pipe = windows_daemon_pipe_path(Path::new("/Users/test/AppData/orca/daemon"), 63);
        let text = pipe.to_string_lossy();
        assert!(text.starts_with(r"\\?\pipe\orca-terminal-host-v63-"));
        assert_eq!(text.len(), r"\\?\pipe\orca-terminal-host-v63-".len() + 12);
    }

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

    #[test]
    fn parses_daemon_data_and_exit_stream_events() {
        let data_evt = json!({
            "type": "event",
            "event": "data",
            "sessionId": "pty-7",
            "payload": {
                "data": "hello\r\n",
                "seq": 12,
                "rawLength": 7,
                "transformed": false
            }
        });
        assert_eq!(
            parse_stream_event(&data_evt),
            Some(StreamEvent::Data {
                session_id: "pty-7".to_string(),
                data: "hello\r\n".to_string(),
                seq: Some(12),
                raw_length: Some(7),
                transformed: Some(false),
            })
        );

        let exit_evt = json!({
            "type": "event",
            "event": "exit",
            "sessionId": "pty-7",
            "payload": {
                "code": 0,
                "incarnationId": "inc-1"
            }
        });
        assert_eq!(
            parse_stream_event(&exit_evt),
            Some(StreamEvent::Exit {
                session_id: "pty-7".to_string(),
                code: 0,
                incarnation_id: Some("inc-1".to_string()),
            })
        );

        assert_eq!(
            parse_stream_event(&json!({ "type": "hello", "ok": true })),
            None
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

    #[cfg(unix)]
    #[test]
    fn paired_control_and_stream_client_delivers_events_and_rpc() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::{Arc, Mutex};

        let dir = std::env::temp_dir().join("orca-daemon-paired-stream-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let sock = daemon_socket_path(&dir, DAEMON_PROTOCOL_VERSION);
        let token = daemon_token_path(&dir, DAEMON_PROTOCOL_VERSION);
        std::fs::write(&token, "paired-secret-token\n").unwrap();

        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream_sock, _) = listener.accept().unwrap();
            let mut stream_reader = BufReader::new(stream_sock.try_clone().unwrap());
            let mut stream_hello_line = String::new();
            stream_reader.read_line(&mut stream_hello_line).unwrap();
            let stream_hello: Value = serde_json::from_str(stream_hello_line.trim()).unwrap();
            assert_eq!(stream_hello["role"], "stream");
            stream_sock
                .write_all(b"{\"type\":\"hello\",\"ok\":true}\n")
                .unwrap();

            let (mut ctrl_sock, _) = listener.accept().unwrap();
            let mut ctrl_reader = BufReader::new(ctrl_sock.try_clone().unwrap());
            let mut ctrl_hello_line = String::new();
            ctrl_reader.read_line(&mut ctrl_hello_line).unwrap();
            let ctrl_hello: Value = serde_json::from_str(ctrl_hello_line.trim()).unwrap();
            assert_eq!(ctrl_hello["role"], "control");
            assert_eq!(ctrl_hello["clientId"], stream_hello["clientId"]);
            ctrl_sock
                .write_all(b"{\"type\":\"hello\",\"ok\":true}\n")
                .unwrap();

            let mut req_line = String::new();
            ctrl_reader.read_line(&mut req_line).unwrap();
            let req: Value = serde_json::from_str(req_line.trim()).unwrap();
            assert_eq!(req["type"], "createOrAttach");
            let reply = json!({
                "id": req["id"],
                "ok": true,
                "payload": { "isNew": true, "snapshot": null, "pid": 123, "shellState": "ready" }
            });
            ctrl_sock
                .write_all(format!("{reply}\n").as_bytes())
                .unwrap();

            stream_sock
                .write_all(
                    b"{\"type\":\"event\",\"event\":\"data\",\"sessionId\":\"s1\",\"payload\":{\"data\":\"hi\"}}\n",
                )
                .unwrap();
            stream_sock
                .write_all(
                    b"{\"type\":\"event\",\"event\":\"exit\",\"sessionId\":\"s1\",\"payload\":{\"code\":0}}\n",
                )
                .unwrap();
        });

        let events = Arc::new(Mutex::new(Vec::<StreamEvent>::new()));
        let events_sink = Arc::clone(&events);
        let mut client = PersistentDaemonClient::connect(
            &sock,
            &token,
            DAEMON_PROTOCOL_VERSION,
            Arc::new(move |evt| {
                events_sink.lock().unwrap().push(evt);
            }),
        )
        .unwrap();

        let res = client
            .request(
                "createOrAttach",
                Some(json!({ "sessionId": "s1", "cols": 80, "rows": 24 })),
            )
            .unwrap();
        assert_eq!(res["isNew"], true);

        for _ in 0..50 {
            if events.lock().unwrap().len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let captured = events.lock().unwrap();
        assert_eq!(captured.len(), 2);
        assert!(matches!(
            &captured[0],
            StreamEvent::Data { session_id, data, .. } if session_id == "s1" && data == "hi"
        ));
        assert!(matches!(
            &captured[1],
            StreamEvent::Exit { session_id, code: 0, .. } if session_id == "s1"
        ));

        drop(captured);
        drop(client);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
