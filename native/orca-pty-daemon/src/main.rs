//! `orca-pty-daemon`: the Rust replacement for the Node Terminal Daemon (ADR 0004, Giai đoạn 2).
//!
//! It speaks the same Unix socket / framed NDJSON protocol as `src/main/daemon/` so the
//! `orca-tauri` client and the renderer never need to change. Baseline in this crate: hello +
//! token auth, control/stream pairing, the endpoint publication protocol from
//! `src/main/daemon/AGENTS.md`, and ownership-checked artifact cleanup. PTY hosting follows.

mod args;
mod artifacts;
mod connections;
mod endpoint;
mod ndjson;
mod paths;
mod protocol;
#[cfg(unix)]
#[path = "pty.rs"]
mod pty;
#[cfg(windows)]
#[path = "pty_windows.rs"]
mod pty;
mod pty_common;
mod session;
mod session_host;
mod screen_model;

use connections::{serve_connection, ConnectionContext, Connections};
use protocol::DaemonEndpointIdentity;
use session::SessionRegistry;
use std::io::Write;
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).expect("OS randomness");
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Small append-only JSONL log, redacting anything that looks like a secret value.
struct FileLog {
    file: Option<std::fs::File>,
}

impl FileLog {
    fn open(path: Option<&Path>) -> Self {
        let file = path.and_then(|path| {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
        FileLog { file }
    }

    fn log(&mut self, event: &str, details: serde_json::Value) {
        let Some(file) = self.file.as_mut() else {
            return;
        };
        let mut details = details;
        redact(&mut details);
        let line = serde_json::json!({
            "ts": now_millis(),
            "event": event,
            "details": details,
        });
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}

fn redact(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, entry) in map.iter_mut() {
                let lower = key.to_ascii_lowercase();
                if lower.contains("token") || lower.contains("secret") || lower.contains("password")
                {
                    *entry = serde_json::Value::String("[redacted]".into());
                } else {
                    redact(entry);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn process_started_at_ms() -> u64 {
    // No uptime API without libc; the PID record's start time is advisory on this side.
    now_millis()
}

pub struct DaemonOptions {
    pub socket_path: PathBuf,
    pub token_path: PathBuf,
    pub pid_path: Option<PathBuf>,
    pub launch_nonce: Option<String>,
    pub entry_path: Option<String>,
    pub app_version: Option<String>,
    pub log_path: Option<PathBuf>,
    pub journal_path: Option<PathBuf>,
    pub protocol_version: u32,
    /// Test seam: accept TCP instead of binding a Unix socket.
    pub tcp_listener: Option<TcpListener>,
}

pub struct Daemon {
    pub identity: DaemonEndpointIdentity,
    shutdown: Arc<AtomicBool>,
    kill_sessions: Arc<AtomicBool>,
    connections: Arc<Connections>,
    host: Arc<session_host::SessionHost>,
    token: String,
    token_path: PathBuf,
    pid_path: Option<PathBuf>,
    launch_nonce: Option<String>,
}

impl Daemon {
    pub fn run(options: DaemonOptions) -> Result<Daemon, String> {
        let mut log = FileLog::open(options.log_path.as_deref());
        let token = random_hex(16);
        let launch_nonce = options
            .launch_nonce
            .clone()
            .unwrap_or_else(|| random_hex(8));
        let identity = DaemonEndpointIdentity {
            pid: std::process::id(),
            started_at_ms: process_started_at_ms(),
            launch_nonce: launch_nonce.clone(),
            entry_path: options.entry_path.clone(),
            app_version: options.app_version.clone(),
            spawner_exec_path: None,
            provider_spawn: None,
        };
        log.log(
            "startup",
            serde_json::json!({ "protocolVersion": options.protocol_version, "socketPath": options.socket_path }),
        );

        let shutdown = Arc::new(AtomicBool::new(false));
        let kill_sessions = Arc::new(AtomicBool::new(false));
        let connections = Arc::new(Connections::default());
        #[cfg(unix)]
        let endpoint_identity: Arc<std::sync::Mutex<Option<(u64, u64)>>> = Arc::default();
        let registry = Arc::new(SessionRegistry::default());
        let host = Arc::new(session_host::SessionHost::new(Arc::clone(&registry), options.journal_path.clone()));
        let restored = host.load_persisted();
        if !restored.is_empty() {
            log.log("cold_restore", serde_json::json!({ "count": restored.len() }));
        }
        let ctx = ConnectionContext {
            token: token.clone(),
            protocol_version: options.protocol_version,
            identity: identity.clone(),
            connections: Arc::clone(&connections),
            registry,
            host: Arc::clone(&host),
            shutdown_requested: Arc::clone(&shutdown),
            shutdown_kill_sessions: Arc::clone(&kill_sessions),
        };

        #[cfg(unix)]
        let mut bound_listeners: Vec<UnixListener> = Vec::new();

        if let Some(listener) = options.tcp_listener {
            let ctx = Arc::new(ctx);
            listener
                .set_nonblocking(true)
                .map_err(|error| format!("set_nonblocking: {error}"))?;
            let shutdown_probe = Arc::clone(&shutdown);
            std::thread::spawn(move || {
                while !shutdown_probe.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            // Accepted sockets can inherit O_NONBLOCK from the listener (macOS).
                            let _ = stream.set_nonblocking(false);
                            let ctx = Arc::clone(&ctx);
                            let _ = std::thread::Builder::new()
                                .spawn(move || serve_connection(ctx.as_ref(), stream));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
        } else {
            #[cfg(unix)]
            {
                if let Some(parent) = options.socket_path.parent() {
                    if let Some(uid) = current_uid() {
                        paths::ensure_socket_dir(&options.socket_path, Some(uid))
                            .or_else(|_| paths::ensure_private_dir(parent, uid))
                            .map_err(|error| format!("socket dir: {error}"))?;
                    }
                }
                let outcome = endpoint::publish_endpoint(&options.socket_path, |bind_path| {
                    let listener = UnixListener::bind(bind_path)
                        .map_err(|error| format!("bind {}: {error}", bind_path.display()))?;
                    bound_listeners.push(listener);
                    Ok(())
                })?;
                match outcome {
                    endpoint::PublishOutcome::Published {
                        identity: published,
                    } => {
                        *endpoint_identity.lock().expect("endpoint identity") = published;
                        log.log(
                            "endpoint-published",
                            serde_json::json!({ "socketPath": options.socket_path, "identity": published.map(|(dev, ino)| serde_json::json!({ "dev": dev, "ino": ino })) }),
                        );
                    }
                    endpoint::PublishOutcome::Occupied => {
                        log.log(
                            "endpoint-publish-declined",
                            serde_json::json!({ "reason": "occupied" }),
                        );
                        return Err("Daemon endpoint unavailable: occupied".to_string());
                    }
                    endpoint::PublishOutcome::Lost => {
                        log.log(
                            "endpoint-publish-declined",
                            serde_json::json!({ "reason": "lost" }),
                        );
                        return Err("Daemon endpoint unavailable: lost".to_string());
                    }
                    endpoint::PublishOutcome::Inconclusive => {
                        log.log(
                            "endpoint-publish-declined",
                            serde_json::json!({ "reason": "inconclusive" }),
                        );
                        return Err("Daemon endpoint unavailable: inconclusive".to_string());
                    }
                }
                let listener = bound_listeners
                    .pop()
                    .expect("publish_endpoint binds exactly one listener");
                listener
                    .set_nonblocking(true)
                    .map_err(|error| format!("set_nonblocking: {error}"))?;
                let ctx = Arc::new(ctx);
                let shutdown_probe = Arc::clone(&shutdown);
                // Poll ownership like DaemonEndpointLifecycle: two consecutive losses retire us.
                {
                    let socket_path = options.socket_path.clone();
                    let owned = *endpoint_identity.lock().expect("endpoint identity");
                    let shutdown_owner = Arc::clone(&shutdown);
                    std::thread::spawn(move || {
                        let mut loss_streak = 0;
                        while !shutdown_owner.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_secs(30));
                            if endpoint::ownership_state(&socket_path, owned)
                                == endpoint::OwnershipState::Lost
                            {
                                loss_streak += 1;
                                if loss_streak >= 2 {
                                    shutdown_owner.store(true, Ordering::SeqCst);
                                    break;
                                }
                            } else {
                                loss_streak = 0;
                            }
                        }
                    });
                }
                std::thread::spawn(move || {
                    while !shutdown_probe.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((stream, _)) => {
                                // Accepted sockets can inherit O_NONBLOCK from the listener (macOS).
                                let _ = stream.set_nonblocking(false);
                                let ctx = Arc::clone(&ctx);
                                let _ = std::thread::Builder::new()
                                    .spawn(move || serve_connection(ctx.as_ref(), stream));
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
        }

        // Publish the token so clients can authenticate (owners only: mode 0600).
        {
            let mut open = std::fs::OpenOptions::new();
            open.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open.mode(0o600);
            }
            let mut file = open.open(&options.token_path).map_err(|error| {
                format!("write token {}: {error}", options.token_path.display())
            })?;
            file.write_all(token.as_bytes())
                .map_err(|error| format!("write token: {error}"))?;
        }
        if let Some(pid_path) = options.pid_path.as_ref() {
            let record = serde_json::json!({
                "pid": identity.pid,
                "startedAtMs": identity.started_at_ms,
                "launchNonce": identity.launch_nonce,
            });
            let mut open = std::fs::OpenOptions::new();
            open.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                open.mode(0o600);
            }
            if let Ok(mut file) = open.open(pid_path) {
                let _ = file.write_all(record.to_string().as_bytes());
            }
        }
        log.log("ready", serde_json::json!({ "pid": identity.pid }));

        Ok(Daemon {
            identity,
            shutdown,
            kill_sessions,
            connections,
            host,
            token,
            token_path: options.token_path,
            pid_path: options.pid_path,
            launch_nonce: Some(launch_nonce),
        })
    }

    /// Blocks until a client asks the daemon to shut down, or `timeout` passes (test seam).
    pub fn wait_for_shutdown(&self, timeout: Option<Duration>) -> bool {
        let started = std::time::Instant::now();
        while !self.shutdown.load(Ordering::SeqCst) {
            if let Some(timeout) = timeout {
                if started.elapsed() > timeout {
                    return false;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    pub fn kill_sessions_requested(&self) -> bool {
        self.kill_sessions.load(Ordering::SeqCst)
    }

    pub fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }

    /// Ends the run: paired transports stop, then our own artifacts are removed if still ours.
    /// The canonical socket entry is deliberately left for the next publisher to replace.
    pub fn dispose(&self) {
        self.host.dispose(self.kill_sessions.load(Ordering::SeqCst));
        self.connections.dispose();
        if let Some(pid_path) = self.pid_path.as_ref() {
            if let Some(nonce) = self.launch_nonce.as_ref() {
                artifacts::unlink_owned_pid_record(pid_path, std::process::id(), nonce);
            }
        }
        artifacts::unlink_owned_token(&self.token_path, &self.token);
    }
}

#[cfg(unix)]
fn current_uid() -> Option<u32> {
    // getuid via the process status file avoids a libc dependency.
    let status = std::fs::read_to_string("/proc/self/status").ok();
    status
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("Uid:"))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|uid| uid.parse().ok())
        })
        .or_else(|| {
            std::process::Command::new("id")
                .arg("-u")
                .output()
                .ok()
                .and_then(|output| String::from_utf8(output.stdout).ok())
                .and_then(|text| text.trim().parse().ok())
        })
}

fn main() {
    let args = match args::parse_args(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("[orca-pty-daemon] {message}");
            std::process::exit(2);
        }
    };
    let options = DaemonOptions {
        socket_path: PathBuf::from(&args.socket_path),
        token_path: PathBuf::from(&args.token_path),
        pid_path: args.pid_path.as_ref().map(PathBuf::from),
        launch_nonce: args.launch_nonce.clone(),
        entry_path: args.entry_path.clone(),
        app_version: args.app_version.clone(),
        log_path: args.log_file_path.as_ref().map(PathBuf::from),
        journal_path: args.journal_path.as_ref().map(PathBuf::from),
        protocol_version: protocol::PROTOCOL_VERSION,
        tcp_listener: None,
    };
    match Daemon::run(options) {
        Ok(daemon) => {
            daemon.wait_for_shutdown(None);
            daemon.dispose();
        }
        Err(message) => {
            eprintln!("[orca-pty-daemon] {message}");
            std::process::exit(1);
        }
    }
}
