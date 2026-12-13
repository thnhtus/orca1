//! Session host: owns live PTYs, streams their output to the attached client's stream socket,
//! keeps a bounded scrollback per session so a reattach can replay it, and stops idle sessions.
//!
//! Ported from the shape of `daemon-session-streams.ts` + `terminal-host.ts`, without a full
//! terminal emulator yet: the snapshot is the raw scrollback tail, not a screen model.

use crate::pty;
use crate::pty_common::PtySpec;
use crate::session::{SessionRecord, SessionRegistry};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::path::PathBuf;
use std::io::Write;

/// Delivers one daemon stream event (a `data`/`exit` record) to the attached client.
pub type EventSink = Arc<Mutex<Box<dyn FnMut(&Value) + Send>>>;

/// Bytes kept per session for reattach replay; the newest bytes win.
pub const SCROLLBACK_LIMIT_BYTES: usize = 512 * 1024;

#[derive(Default)]
pub struct Scrollback {
    buffer: Vec<u8>,
}

impl Scrollback {
    pub fn push_str(&mut self, data: &str) {
        self.buffer.extend_from_slice(data.as_bytes());
        if self.buffer.len() > SCROLLBACK_LIMIT_BYTES {
            let excess = self.buffer.len() - SCROLLBACK_LIMIT_BYTES;
            self.buffer.drain(..excess);
        }
    }

    /// The retained tail as text; lossy when a trim split a UTF-8 sequence.
    pub fn snapshot(&self) -> String {
        String::from_utf8_lossy(&self.buffer).to_string()
    }
}

struct HostedSession {
    writer: Box<dyn crate::pty_common::PtyWriter>,
    pid: u32,
    sink: Arc<Mutex<Option<EventSink>>>,
    screen: Arc<Mutex<crate::screen_model::ScreenModel>>,
    /// Set by `pausePty`: the reader stops draining the PTY so the kernel buffer applies
    /// backpressure to the program until `resumePty`.
    paused: Arc<std::sync::atomic::AtomicBool>,
    cols: u32,
    rows: u32,
}

pub struct SessionHost {
    registry: Arc<SessionRegistry>,
    sessions: Arc<Mutex<HashMap<String, HostedSession>>>,
    journal_path: Option<PathBuf>,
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
    pub fn new(registry: Arc<SessionRegistry>, journal_path: Option<PathBuf>) -> Self {
        SessionHost {
            registry,
            sessions: Arc::new(Mutex::new(HashMap::new())),
            journal_path,
        }
    }

    /// Append a session record to the cold-park journal so a daemon restart can report
    /// previously live sessions for client reattach. Best-effort; failures are ignored.
    pub fn persist_session(&self, session_id: &str, pid: u32, cols: u32, rows: u32, cwd: Option<&str>) {
        let Some(path) = self.journal_path.as_ref() else { return; };
        if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
        let record = serde_json::json!({
            "sessionId": session_id,
            "pid": pid,
            "cols": cols,
            "rows": rows,
            "cwd": cwd,
            "parkedAt": crate::now_millis(),
        });
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{}", record);
            let _ = file.flush();
        }
    }

    /// Remove a session from the cold-park journal after it exits or is killed.
    pub fn forget_session(&self, session_id: &str) {
        let Some(path) = self.journal_path.as_ref() else { return; };
        let Ok(contents) = std::fs::read_to_string(path) else { return; };
        let mut kept = String::new();
        for line in contents.lines() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                if value.get("sessionId").and_then(serde_json::Value::as_str) == Some(session_id) {
                    continue;
                }
            }
            kept.push_str(line);
            kept.push('\n');
        }
        let _ = std::fs::write(path, kept);
    }

    /// Read persisted (cold-parked) session records from the journal.
    pub fn load_persisted(&self) -> Vec<serde_json::Value> {
        let Some(path) = self.journal_path.as_ref() else { return Vec::new(); };
        let Ok(contents) = std::fs::read_to_string(path) else { return Vec::new(); };
        contents.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    /// Journal records for sessions that were live before a daemon restart. The PTY processes
    /// themselves do not survive a daemon crash (master close sends SIGHUP), so these are
    /// metadata-only tombstones the client uses to offer reattach/relaunch, not live sessions.
    pub fn cold_parked_records(&self) -> Vec<Value> {
        self.load_persisted()
    }

    /// Remove a cold-park record after the client has acknowledged/relaunched it.
    pub fn acknowledge_cold_restore(&self, session_id: &str) {
        self.forget_session(session_id);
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
            "pausePty" => self.set_paused(payload, true),
            "resumePty" => self.set_paused(payload, false),
            "listColdParked" => Ok(json!({ "sessions": self.cold_parked_records() })),
            "acknowledgeColdRestore" => match require_session_id(payload) {
                Ok(session_id) => {
                    self.acknowledge_cold_restore(&session_id);
                    Ok(json!({ "acknowledged": true }))
                }
                Err(error) => Err(error),
            },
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

        if let Some(existing) = self
            .sessions
            .lock()
            .map_err(|_| "session host lock")?
            .get_mut(&session_id)
        {
            // Reattach: the newest client takes the stream and gets the retained output back.
            if let Some(sink) = stream_sink {
                if let Ok(mut slot) = existing.sink.lock() {
                    *slot = Some(sink);
                }
            }
            let _ = existing.writer.resize(cols, rows);
            existing.cols = cols;
            existing.rows = rows;
            let retained = existing
                .screen
                .lock()
                .map(|screen| screen.snapshot())
                .unwrap_or_default();
            return Ok(json!({
                "isNew": false,
                "snapshot": {
                    "data": retained,
                    "cols": cols,
                    "rows": rows,
                    "seq": 0,
                },
                "pid": existing.pid,
                "shellState": "ready",
            }));
        }

        let environment = child_environment(payload);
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
        };
        let mut spawned = pty::spawn(&spec, &environment)?;
        spawned.writer.resize(cols, rows)?;
        if let Some(command) = spec.command.as_deref() {
            let submission = crate::pty_common::build_startup_command_submission(
                command,
                crate::pty_common::is_bracketed_paste_safe_shell(&spawned.shell),
            );
            let _ = spawned.writer.write_all(submission.as_bytes());
            let _ = spawned.writer.flush();
        }

        let sink = Arc::new(Mutex::new(stream_sink));
        let screen = Arc::new(Mutex::new(crate::screen_model::ScreenModel::new(cols as usize, rows as usize)));
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.sessions
            .lock()
            .map_err(|_| "session host lock")?
            .insert(
                session_id.clone(),
                HostedSession {
                    writer: spawned.writer,
                    pid: spawned.pid,
                    sink: Arc::clone(&sink),
                    screen: Arc::clone(&screen),
                    paused: Arc::clone(&paused),
                    cols,
                    rows,
                },
            );
        self.registry.insert(SessionRecord {
            session_id: session_id.clone(),
            state: "running".into(),
            shell_state: "ready".into(),
            is_alive: true,
            pid: Some(spawned.pid),
            cwd: spec.cwd.clone(),
            cols,
            rows,
            created_at: crate::now_millis(),
        });
        self.persist_session(&session_id, spawned.pid, cols, rows, spec.cwd.as_deref());
        spawn_reader(
            spawned.reader,
            ReaderWiring {
                session_id,
                sink,
                screen: Arc::clone(&screen),
                paused,
                pid: spawned.pid,
                registry: self.registry.clone(),
                // Holding the master open here would leak one fd per exited session.
                sessions: Arc::downgrade(&self.sessions),
            },
        );
        Ok(json!({
            "isNew": true,
            "snapshot": Value::Null,
            "pid": spawned.pid,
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
        let writer = &mut session.writer;
        writer
            .write_all(data.as_bytes())
            .map_err(|error| format!("write pty {session_id}: {error}"))?;
        writer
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
        session.writer.resize(cols, rows)?;
        session.cols = cols;
        session.rows = rows;
        Ok(Value::Object(Default::default()))
    }

    fn kill(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        pty::signal_session(
            session.pid,
            crate::pty::signal_number("SIGHUP").unwrap_or(1),
        )?;
        drop(sessions);
        self.forget_session(&session_id);
        Ok(Value::Object(Default::default()))
    }

    fn signal(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let name = payload
            .and_then(|value| value.get("signal"))
            .and_then(Value::as_str)
            .unwrap_or("SIGTERM");
        let number = pty::signal_number(name).ok_or_else(|| format!("Unknown signal: {name}"))?;
        let sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        pty::signal_session(session.pid, number)?;
        Ok(Value::Object(Default::default()))
    }

    fn set_paused(&self, payload: Option<&Value>, paused: bool) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        session
            .paused
            .store(paused, std::sync::atomic::Ordering::SeqCst);
        Ok(Value::Object(Default::default()))
    }

    fn get_snapshot(&self, payload: Option<&Value>) -> Result<Value, String> {
        let session_id = require_session_id(payload)?;
        let sessions = self.sessions.lock().map_err(|_| "session host lock")?;
        let session = sessions
            .get(&session_id)
            .ok_or_else(|| format!("Unknown session: {session_id}"))?;
        let data = session
            .screen
            .lock()
            .map(|screen| screen.snapshot())
            .unwrap_or_default();
        Ok(json!({
            "snapshot": {
                "data": data,
                "cols": session.cols,
                "rows": session.rows,
                "seq": 0,
            }
        }))
    }

    /// Stops every hosted PTY when the client asked for it; otherwise leaves them to the OS.
    pub fn dispose(&self, kill_sessions: bool) {
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        for (_, session) in sessions.drain() {
            if kill_sessions {
                let _ = pty::signal_session(
                    session.pid,
                    crate::pty::signal_number("SIGHUP").unwrap_or(1),
                );
            }
        }
    }
}

/// Inherited environment minus `envToDelete`, with the request's `env` applied on top.
fn child_environment(payload: &Value) -> Vec<(String, String)> {
    let to_delete: Vec<&str> = payload
        .get("envToDelete")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut environment: Vec<(String, String)> = std::env::vars()
        .filter(|(key, _)| !to_delete.contains(&key.as_str()))
        .collect();
    if let Some(overrides) = payload.get("env").and_then(Value::as_object) {
        for (key, value) in overrides {
            let Some(value) = value.as_str() else {
                continue;
            };
            environment.retain(|(name, _)| name != key);
            environment.push((key.clone(), value.to_string()));
        }
    }
    environment
}

/// What the reader thread shares with the session it serves.
struct ReaderWiring {
    session_id: String,
    sink: Arc<Mutex<Option<EventSink>>>,
    screen: Arc<Mutex<crate::screen_model::ScreenModel>>,
    paused: Arc<std::sync::atomic::AtomicBool>,
    pid: u32,
    registry: Arc<SessionRegistry>,
    sessions: Weak<Mutex<HashMap<String, HostedSession>>>,
}

fn spawn_reader(master: Box<dyn crate::pty_common::PtyReader>, wiring: ReaderWiring) {
    let ReaderWiring {
        session_id,
        sink,
        screen,
        paused,
        pid,
        registry,
        sessions,
    } = wiring;
    std::thread::spawn(move || {
        let mut master = master;
        let mut buffer = [0u8; 8192];
        let seq = AtomicU64::new(0);
        loop {
            // Paused: stop draining so the PTY buffer pushes back on the program.
            while paused.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            match master.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let data = String::from_utf8_lossy(&buffer[..read]).to_string();
                    if let Ok(mut screen) = screen.lock() {
                        screen.write(&data);
                    }
                    emit(
                        &sink,
                        &json!({
                            "type": "event",
                            "event": "data",
                            "sessionId": session_id,
                            "payload": { "data": data, "seq": seq.fetch_add(1, Ordering::Relaxed) },
                        }),
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                // EIO on macOS/Linux is the slave side closing: the shell exited.
                Err(_) => break,
            }
        }
        // Only observed evidence is reported: the wait status is the child's own.
        let (code, exit) = pty::wait_status(pid);
        let cause = match exit {
            Some(kind) if kind.kind == "exited" => {
                json!({ "kind": "exited", "exitCode": kind.value })
            }
            Some(kind) => json!({ "kind": "signaled", "signal": kind.value }),
            None => json!({ "kind": "unknown", "reason": "cause_unreported" }),
        };
        emit(
            &sink,
            &json!({
                "type": "event",
                "event": "exit",
                "sessionId": session_id,
                "payload": { "code": code, "cause": cause },
            }),
        );
        registry.remove(&session_id);
        if let Some(sessions) = sessions.upgrade() {
            if let Ok(mut sessions) = sessions.lock() {
                sessions.remove(&session_id);
            }
        }
        if let Ok(mut slot) = sink.lock() {
            *slot = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrollback_keeps_the_newest_bytes() {
        let mut scrollback = Scrollback::default();
        scrollback.push_str(&"a".repeat(SCROLLBACK_LIMIT_BYTES));
        scrollback.push_str("tail-marker");
        let snapshot = scrollback.snapshot();
        assert!(snapshot.ends_with("tail-marker"));
        assert_eq!(snapshot.len(), SCROLLBACK_LIMIT_BYTES);
    }

    #[test]
    fn child_environment_applies_overrides_and_deletions() {
        let key = "ORCA_PTY_TEST_VAR";
        std::env::set_var(key, "inherited");
        let payload =
            json!({ "env": { key: "overridden", "ORCA_PTY_ADDED": "yes" }, "envToDelete": [key] });
        let environment = child_environment(&payload);
        // Deleted from the inherited set, then re-added from the request's overrides.
        assert_eq!(
            environment
                .iter()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>(),
            vec!["overridden"]
        );
        assert!(environment
            .iter()
            .any(|(name, value)| name == "ORCA_PTY_ADDED" && value == "yes"));
    }
}

#[cfg(test)]
mod cold_park_tests {
    use super::*;

    fn host_with_journal() -> (SessionHost, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "orca-cold-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("sessions.jsonl");
        let registry = Arc::new(crate::session::SessionRegistry::default());
        let host = SessionHost::new(registry, Some(journal.clone()));
        (host, journal)
    }

    #[test]
    fn persist_load_forget_round_trip() {
        let (host, journal) = host_with_journal();
        host.persist_session("s1", 4242, 80, 24, Some("/tmp"));
        host.persist_session("s2", 4243, 100, 30, None);
        let records = host.load_persisted();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["sessionId"], "s1");
        assert_eq!(records[0]["pid"], 4242);
        host.forget_session("s1");
        let remaining = host.load_persisted();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0]["sessionId"], "s2");
        let _ = std::fs::remove_file(&journal);
    }

    #[test]
    fn list_and_ack_routes() {
        let (host, journal) = host_with_journal();
        host.persist_session("s9", 1, 80, 24, None);
        let listed = host
            .handle_request("listColdParked", None, None)
            .unwrap()
            .unwrap();
        assert_eq!(listed["sessions"][0]["sessionId"], "s9");
        let ack = host
            .handle_request(
                "acknowledgeColdRestore",
                Some(&json!({ "sessionId": "s9" })),
                None,
            )
            .unwrap()
            .unwrap();
        assert_eq!(ack["acknowledged"], true);
        assert!(host.load_persisted().is_empty());
        let _ = std::fs::remove_file(&journal);
    }
}
