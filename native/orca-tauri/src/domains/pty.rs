use super::api::{Ctx, Routes};
use crate::{daemon_client, storage};
use serde_json::{json, Value};

fn daemon_rpc(
    ctx: &Ctx<'_>,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
    let socket = daemon_client::daemon_socket_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    let token = daemon_client::daemon_token_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    daemon_client::send_control_rpc(
        &socket,
        &token,
        daemon_client::DAEMON_PROTOCOL_VERSION,
        request_type,
        payload,
    )
}

fn require_session_id(params: &Option<Value>, method: &str) -> Result<String, String> {
    params
        .as_ref()
        .and_then(|value| value.get("id").or_else(|| value.get("sessionId")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{method} requires a session id"))
}

fn pty_write(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.write")?;
    let data = params
        .as_ref()
        .and_then(|value| value.get("data"))
        .and_then(Value::as_str)
        .ok_or_else(|| "pty.write requires data string".to_string())?;
    daemon_rpc(
        ctx,
        "write",
        Some(json!({ "sessionId": session_id, "data": data })),
    )?;
    Ok(Value::Null)
}

fn pty_resize(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.resize")?;
    let cols = params
        .as_ref()
        .and_then(|value| value.get("cols"))
        .and_then(Value::as_u64)
        .ok_or_else(|| "pty.resize requires cols".to_string())?;
    let rows = params
        .as_ref()
        .and_then(|value| value.get("rows"))
        .and_then(Value::as_u64)
        .ok_or_else(|| "pty.resize requires rows".to_string())?;
    daemon_rpc(
        ctx,
        "resize",
        Some(json!({ "sessionId": session_id, "cols": cols, "rows": rows })),
    )?;
    Ok(Value::Null)
}

fn pty_kill(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.kill")?;
    daemon_rpc(ctx, "kill", Some(json!({ "sessionId": session_id })))?;
    Ok(Value::Null)
}

fn pty_signal(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.signal")?;
    let signal = params
        .as_ref()
        .and_then(|value| value.get("signal"))
        .and_then(Value::as_str)
        .ok_or_else(|| "pty.signal requires signal".to_string())?;
    daemon_rpc(
        ctx,
        "signal",
        Some(json!({ "sessionId": session_id, "signal": signal })),
    )?;
    Ok(Value::Null)
}

fn pty_get_cwd(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.getCwd")?;
    let reply = daemon_rpc(ctx, "getCwd", Some(json!({ "sessionId": session_id })))?;
    Ok(reply.get("cwd").cloned().unwrap_or(Value::Null))
}

fn pty_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let reply = daemon_rpc(ctx, "listSessions", None)?;
    Ok(reply
        .get("sessions")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new())))
}

pub const ROUTES: Routes = &[
    ("pty.write", pty_write),
    ("pty.resize", pty_resize),
    ("pty.kill", pty_kill),
    ("pty.signal", pty_signal),
    ("pty.getCwd", pty_get_cwd),
    ("pty.list", pty_list),
];
