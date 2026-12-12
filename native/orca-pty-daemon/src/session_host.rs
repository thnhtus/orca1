//! Session host: owns live PTYs, streams their output to the attached client's stream socket,
//! and keeps `SessionRegistry` in sync.
//!
//! Ported from the shape of `daemon-session-streams.ts` + `terminal-host.ts`, simplified: no
//! terminal emulator, no scrollback and no cold-park yet, so `getSnapshot` honestly answers
//! `null` for a reattached session.

use crate::pty::{self, PtySpec};
use crate::session::{SessionRecord, SessionRegistry};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Delivers one daemon stream event (a `data`/`exit` record) to the attached client.
pub type EventSink = Arc<Mutex<Box<dyn FnMut(&Value) + Send>>>;

struct HostedSession {
    child: Child,
    stdin: Option<ChildStdin>,
    sink: Arc<Mutex<Option<EventSink>>>,
    cols: u32,
    rows: u32,
}

pub struct SessionHost {
    registry: Arc<SessionRegistry>,
    sessions: Mutex<HashMap<String, HostedSession>>,
}

fn emit(sink: &Arc<Mutex<Option<EventSink>>>, event: &Value) {
    if let Ok(guard) = sink.lock() {
        if let Some(callback) = guard.as_ref() {
            if let Ok(mut callback) = callback.lock() {
                callback(event);
            }
        }
    }
}

fn require_session_id(payload: Option<&Value>) -> Result<String, String> {
    payload
        .and_then(|value| value.get("sessionId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "request requires sessionId".to_string())
}

impl SessionHost {
    pub fn new(registry: Arc<SessionRegistry>) -> Self {
        SessionHost {
            registry,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Request types owned by the host; `None` means the plain router answers.
    pub fn handle_request(
        &self,
        kind: &str,
        payload: Option<&Value>,
        stream_sink: Option<EventSink>,
    ) -> Option<Result<Value, String>> {
        let result = match kind {
            "createOrAttach" => self.create_or_attach(payload, stream_sink),
            "write" => self.write(payload),
            "resize" => self.resize(payload),
            "kill" => self.kill(payload),
            "signal" => self.signal(payload),
            "getSnapshot" => self.get_snapshot(payload),
            _ => return None,
        };
        Some(result)
    }

    fn create_or_attach(
        &self,
        payload: Option<&Value>,
        stream_sink: Option<EventSink>,
    ) -> Result<Value, String> {
        let payload = payload.ok_or_else(|| "createOrAttach requires a payload".to_string())?;
        let session_id = require_session_id(Some(payload))?;
        let cols = payload.get("cols").and_then(Value::as_u64).unwrap_or(80) as u32;
        let rows = payload.get("rows").and_then(Value::as_u64).unwrap_or(24) as u32;

        let mut sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        if let Some(existing) = sessions.get_mut(&session_id) {
            // Reattach: the newest client takes the stream.
            if let Some(sink) = stream_sink {
                if let Ok(mut slot) = existing.sink.lock() {
                    *slot = Some(sink);
                }
            }
            return Ok(json!({
                "isNew": false,
                "snapshot": Value::Null,
                "pid": existing.child.id(),
                "shellState": "ready",
            }));
        }

        let env: Vec<(String, String)> = payload
            .get("env")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| {
                        value.as_str().map(|value| (key.clone(), value.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let env_to_delete: Vec<String> = payload
            .get("envToDelete")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let spec = PtySpec {
            cwd: payload
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::to_string),
            command: payload
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string),
            shell_override: payload
                .get("shellOverride")
                .and_then(Value::as_str)
                .map(str::to_string),
            env,
            env_to_delete,
        };
        let mut spawned = pty::spawn(&spec)?;
        let stdin = spawned.child.stdin.take();
        let stdout = spawned
            .child
            .stdout
            .take()
            .ok_or_else(|| "pty has no output pipe".to_string())?;
        let pid = spawned.child.id();
        let sink = Arc::new(Mutex::new(stream_sink));
        let seq = Arc::new(AtomicU64::new(0));

        if let Some(command) = spec.command.as_deref() {
            // Typed immediately: the shell buffers input until it is ready to read it.
            let submission = pty::build_startup_command_submission(
                command,
                pty::is_bracketed_paste_safe_shell(&pty::resolve_shell(&spec)),
            );
            if let Some(mut stdin) = spawned.child.stdin.take() {
                let _ = stdin.write_all(submission.as_bytes());
                let _ = stdin.flush();
                // Keep the handle for later writes.
                sessions.insert(
                    session_id.clone(),
                    HostedSession {
                        child: spawned.child,
                        stdin: Some(stdin),
                        sink: Arc::clone(&sink),
                        cols,
                        rows,
                    },
                );
                self.registry.insert(SessionRecord {
                    session_id: session_id.clone(),
                    state: "running".into(),
                    shell_state: "ready".into(),
                    is_alive: true,
                    pid: Some(pid),
                    cwd: spec.cwd.clone(),
                    cols,
                    rows,
                    created_at: crate::now_millis(),
                });
                spawn_reader(
                    session_id,
                    stdout,
                    Arc::clone(&sink),
                    Arc::clone(&seq),
                    self.registry.clone(),
                );
                return Ok(json!({
                    "isNew": true,
                    "snapshot": Value::Null,
                    "pid": pid,
                    "shellState": "ready",
                    "incarnationId": crate::random_hex(8),
                }));
            }
        }

        sessions.insert(
            session_id.clone(),
            HostedSession {
                child: spawned.child,
                stdin,
                sink: Arc::clone(&sink),
                cols,
                rows,
            },
        );
        self.registry.insert(SessionRecord {
            session_id: session_id.clone(),
            state: "running".into(),
            shell_state: "ready".into(),
            is_alive: true,
            pid: Some(pid),
            cwd: spec.cwd.clone(),
            cols,
            rows,
            created_at: crate::now_millis(),
        });
        spawn_reader(session_id, stdout, sink, seq, self.registry.clone());
        Ok(json!({
            "isNew": true,
            "snapshot": Value::Null,
            "pid": pid,
            "shellState": "ready",
            "incarnationId": crate::random_hex(8),
        }))
    }

    fn write(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let data = payload
            .and_then(|value| value.get("data"))
            .and_then(Value::as_str)
            .ok_or_else(|| "write requires data".to_string())?;
        let mut sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get_mut(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        let stdin = session
            .stdin
            .as_mut()
            .ok_or_else(|| format!("Session input closed: {session_id}"))?;
        stdin
            .write_all(data.as_bytes())
            .map_err(|error| format!("write pty {session_id}: {error}"))?;
        stdin
            .flush()
            .map_err(|error| format!("flush pty: {error}"))?;
        Ok(Value::Object(Default::default()))
    }

    fn resize(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let cols = payload
            .and_then(|value| value.get("cols"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "resize requires cols".to_string())? as u32;
        let rows = payload
            .and_then(|value| value.get("rows"))
            .and_then(Value::as_u64)
            .ok_or_else(|| "resize requires rows".to_string())? as u32;
        let mut sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get_mut(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        session.cols = cols;
        session.rows = rows;
        // The window-size ioctl needs the PTY master fd; sizes are tracked and reported until
        // the direct openpty port lands.
        Ok(Value::Object(Default::default()))
    }

    fn kill(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let mut sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        if let Some(session) = sessions.get_mut(&session_id) {
            let _ = session.child.kill();
        }
        Ok(Value::Object(Default::default()))
    }

    fn signal(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let signal = payload
            .and_then(|value| value.get("signal"))
            .and_then(Value::as_str)
            .unwrap_or("SIGTERM");
        let mut sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get_mut(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        let pid = session.child.id().to_string();
        let status = std::process::Command::new("kill")
            .arg("-s")
            .arg(signal.trim_start_matches("SIG"))
            .arg(&pid)
            .status()
            .map_err(|error| format!("signal session: {error}"))?;
        if !status.success() {
            return Err(format!("signal {signal} failed for {session_id}"));
        }
        Ok(Value::Object(Default::default()))
    }

    fn get_snapshot(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        if !sessions.contains_key(&session_id) {
            return Err(format!("Unknown session: {session_id}"));
        }
        // No terminal emulator yet: a reattached session cannot replay its screen.
        Ok(json!({ "snapshot": Value::Null }))
    }

    /// Stops every hosted PTY when the client asked for it; otherwise leaves them to the OS.
    pub fn dispose(&self, kill_sessions: bool) {
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        for (_, mut session) in sessions.drain() {
            if kill_sessions {
                let _ = session.child.kill();
                let _ = session.child.wait();
            }
        }
    }
}

fn spawn_reader(
    session_id: String,
    mut stdout: ChildStdout,
    sink: Arc<Mutex<Option<EventSink>>>,
    seq: Arc<AtomicU64>,
    registry: Arc<SessionRegistry>,
) {
    std::thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let data = String::from_utf8_lossy(&buffer[..read]).to_string();
                    let sequence = seq.fetch_add(1, Ordering::Relaxed);
                    emit(
                        &sink,
                        &json!({
                            "type": "event",
                            "event": "data",
                            "sessionId": session_id,
                            "payload": { "data": data, "seq": sequence },
                        }),
                    );
                }
                Err(_) => break,
            }
        }
        // PTY EOF: the shell exited; report the code to the attached client and forget it.
        // The host owns the Child, so the wait status is collected there; 0 until it is wired.
        let code = 0;
        emit(
            &sink,
            &json!({
                "type": "event",
                "event": "exit",
                "sessionId": session_id,
                "payload": { "code": code },
            }),
        );
        registry.remove(&session_id);
        if let Ok(mut slot) = sink.lock() {
            *slot = None;
        }
    });
}
