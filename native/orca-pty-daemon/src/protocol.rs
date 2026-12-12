//! Wire types for the daemon protocol, ported from `src/main/daemon/protocol/`.
//!
//! The JSON field names are the contract: the Electron daemon and every client speak them, so
//! they must stay byte-identical (camelCase on the wire).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Must match `PROTOCOL_VERSION` in `daemon-protocol-version.ts`.
pub const PROTOCOL_VERSION: u32 = 63;

/// Fire-and-forget request ids carry this prefix and get no reply.
pub const NOTIFY_PREFIX: &str = "notify_";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloMessage {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub token: String,
    pub client_id: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_framing: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonEndpointIdentity {
    pub pid: u32,
    pub started_at_ms: u64,
    pub launch_nonce: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawner_exec_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_spawn: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RpcRequest {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub payload: Option<Value>,
}

/// `{ id, ok: true, payload }` / `{ id, ok: false, error }`, matching `RpcResponse`.
pub fn ok_response(id: &str, payload: Value) -> Value {
    serde_json::json!({ "id": id, "ok": true, "payload": payload })
}

pub fn error_response(id: &str, error: &str) -> Value {
    serde_json::json!({ "id": id, "ok": false, "error": error })
}

pub fn hello_ok(identity: &DaemonEndpointIdentity) -> Value {
    serde_json::json!({
        "type": "hello",
        "ok": true,
        "daemonIdentity": identity,
    })
}

pub fn hello_error(message: &str) -> Value {
    serde_json::json!({ "type": "hello", "ok": false, "error": message })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_parses_the_client_wire_shape() {
        let line = r#"{"type":"hello","version":63,"token":"t","clientId":"orca-tauri-1","role":"control","streamFraming":"binary-frame-v1"}"#;
        let hello: HelloMessage = serde_json::from_str(line).unwrap();
        assert_eq!(hello.kind, "hello");
        assert_eq!(hello.version, 63);
        assert_eq!(hello.client_id, "orca-tauri-1");
        assert_eq!(hello.role, "control");
        assert_eq!(hello.stream_framing.as_deref(), Some("binary-frame-v1"));
    }

    #[test]
    fn hello_ok_serializes_identity_in_camel_case() {
        let identity = DaemonEndpointIdentity {
            pid: 42,
            started_at_ms: 1000,
            launch_nonce: "nonce".into(),
            entry_path: Some("/entry".into()),
            app_version: Some("1.0.0".into()),
            spawner_exec_path: None,
            provider_spawn: None,
        };
        let value = hello_ok(&identity);
        assert_eq!(value["type"], "hello");
        assert_eq!(value["ok"], true);
        assert_eq!(value["daemonIdentity"]["startedAtMs"], 1000);
        assert_eq!(value["daemonIdentity"]["launchNonce"], "nonce");
        assert!(value["daemonIdentity"].get("spawnerExecPath").is_none());
    }

    #[test]
    fn rpc_response_shapes_match_the_electron_daemon() {
        assert_eq!(
            ok_response("r1", serde_json::json!({ "pong": true })),
            serde_json::json!({ "id": "r1", "ok": true, "payload": { "pong": true } })
        );
        assert_eq!(
            error_response("r1", "boom"),
            serde_json::json!({ "id": "r1", "ok": false, "error": "boom" })
        );
    }
}
