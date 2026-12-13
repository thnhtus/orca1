//! Session registry and request router.
//!
//! Session lifecycle (spawn/write/resize/kill) lands with the PTY layer; the registry and the
//! router contract are here first so clients can address sessions by the same ids and the same
//! request types as the Electron daemon (`src/main/daemon/server/daemon-request-router.ts`).

use crate::protocol::{error_response, ok_response};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub session_id: String,
    pub state: String,
    pub shell_state: String,
    pub is_alive: bool,
    pub pid: Option<u32>,
    pub cwd: Option<String>,
    pub cols: u32,
    pub rows: u32,
    pub created_at: u64,
}

impl SessionRecord {
    /// The `SessionInfo` wire shape from `daemon-session-info.ts`.
    pub fn to_wire(&self) -> Value {
        json!({
            "sessionId": self.session_id,
            "state": self.state,
            "shellState": self.shell_state,
            "isAlive": self.is_alive,
            "pid": self.pid,
            "cwd": self.cwd,
            "cols": self.cols,
            "rows": self.rows,
            "createdAt": self.created_at,
        })
    }
}

#[derive(Default)]
pub struct SessionRegistry {
    sessions: Mutex<BTreeMap<String, SessionRecord>>,
}

impl SessionRegistry {
    // Registry mutation lands with the PTY session host; the router already reads it.
    #[allow(dead_code)]
    pub fn insert(&self, record: SessionRecord) {
        self.sessions
            .lock()
            .expect("session registry")
            .insert(record.session_id.clone(), record);
    }

    #[allow(dead_code)]
    pub fn remove(&self, session_id: &str) -> Option<SessionRecord> {
        self.sessions
            .lock()
            .expect("session registry")
            .remove(session_id)
    }

    pub fn get(&self, session_id: &str) -> Option<SessionRecord> {
        self.sessions
            .lock()
            .expect("session registry")
            .get(session_id)
            .cloned()
    }

    pub fn list(&self) -> Vec<SessionRecord> {
        self.sessions
            .lock()
            .expect("session registry")
            .values()
            .cloned()
            .collect()
    }

    #[allow(dead_code)]
    pub fn live_count(&self) -> usize {
        self.sessions
            .lock()
            .expect("session registry")
            .values()
            .filter(|session| session.is_alive)
            .count()
    }
}

/// What the server must do after routing one request.
#[derive(Debug, PartialEq, Eq)]
pub enum RouteOutcome {
    Reply(Value),
    /// No reply, exactly like a `notify_` request id.
    Silent,
    Shutdown {
        kill_sessions: bool,
    },
}

pub struct Router<'a> {
    pub registry: &'a SessionRegistry,
}

impl Router<'_> {
    pub fn route(&self, id: &str, kind: &str, payload: Option<&Value>) -> RouteOutcome {
        if kind == "shutdown" {
            let kill_sessions = payload
                .and_then(|value| value.get("killSessions"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            return RouteOutcome::Shutdown { kill_sessions };
        }
        let result = self.route_result(kind, payload);
        if id.starts_with(crate::protocol::NOTIFY_PREFIX) {
            return RouteOutcome::Silent;
        }
        RouteOutcome::Reply(match result {
            Ok(payload) => ok_response(id, payload),
            Err(error) => error_response(id, &error),
        })
    }

    fn route_result(&self, kind: &str, payload: Option<&Value>) -> Result<Value, String> {
        match kind {
            "ping" => Ok(json!({ "pong": true })),
            "listSessions" => {
                let sessions: Vec<Value> = self
                    .registry
                    .list()
                    .iter()
                    .map(SessionRecord::to_wire)
                    .collect();
                Ok(json!({ "sessions": sessions, "liveRelays": 0, "runningRelays": 0 }))
            }
            "getSize" => {
                let session_id = payload
                    .and_then(|value| value.get("sessionId"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| "getSize requires sessionId".to_string())?;
                let session = self
                    .registry
                    .get(session_id)
                    .ok_or_else(|| format!("Unknown session: {session_id}"))?;
                Ok(json!({ "cols": session.cols, "rows": session.rows }))
            }
            "getCwd" => {
                let session_id = payload
                    .and_then(|value| value.get("sessionId"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| "getCwd requires sessionId".to_string())?;
                let session = self
                    .registry
                    .get(session_id)
                    .ok_or_else(|| format!("Unknown session: {session_id}"))?;
                Ok(json!({ "cwd": session.cwd }))
            }
            other => Err(format!("Unknown request type: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry_with_one_session() -> SessionRegistry {
        let registry = SessionRegistry::default();
        registry.insert(SessionRecord {
            session_id: "pty-1".into(),
            state: "running".into(),
            shell_state: "ready".into(),
            is_alive: true,
            pid: Some(99),
            cwd: Some("/tmp".into()),
            cols: 80,
            rows: 24,
            created_at: 5,
        });
        registry
    }

    #[test]
    fn list_sessions_serializes_the_wire_shape() {
        let registry = registry_with_one_session();
        let router = Router {
            registry: &registry,
        };
        let RouteOutcome::Reply(reply) = router.route("r1", "listSessions", None) else {
            panic!("expected reply");
        };
        assert_eq!(reply["id"], "r1");
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["payload"]["sessions"][0]["sessionId"], "pty-1");
        assert_eq!(reply["payload"]["sessions"][0]["shellState"], "ready");
        assert_eq!(reply["payload"]["liveRelays"], 0);
    }

    #[test]
    fn ping_answers_pong_and_unknown_types_error() {
        let registry = SessionRegistry::default();
        let router = Router {
            registry: &registry,
        };
        assert_eq!(
            router.route("r1", "ping", None),
            RouteOutcome::Reply(ok_response("r1", json!({ "pong": true })))
        );
        assert_eq!(
            router.route("r2", "createOrAttach", None),
            RouteOutcome::Reply(error_response("r2", "Unknown request type: createOrAttach"))
        );
    }

    #[test]
    fn notify_ids_never_reply() {
        let registry = SessionRegistry::default();
        let router = Router {
            registry: &registry,
        };
        assert_eq!(router.route("notify_1", "ping", None), RouteOutcome::Silent);
    }

    #[test]
    fn get_size_reports_the_session_geometry() {
        let registry = registry_with_one_session();
        let router = Router {
            registry: &registry,
        };
        let RouteOutcome::Reply(reply) =
            router.route("r1", "getSize", Some(&json!({ "sessionId": "pty-1" })))
        else {
            panic!("expected reply");
        };
        assert_eq!(reply["payload"], json!({ "cols": 80, "rows": 24 }));
    }
}
