use super::api::{Ctx, Routes};
use crate::{daemon_client, storage};
use serde_json::{json, Map, Value};

fn daemon_rpc(
    ctx: &Ctx<'_>,
    request_type: &str,
    payload: Option<Value>,
) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
    let socket =
        daemon_client::daemon_socket_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    let token =
        daemon_client::daemon_token_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    daemon_client::send_paired_rpc(
        ctx.app,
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

fn pty_spawn(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let opts = params
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| "pty.spawn requires an options object".to_string())?;

    let cols = opts
        .get("cols")
        .and_then(Value::as_u64)
        .filter(|&c| c > 0)
        .ok_or_else(|| "pty.spawn requires positive cols".to_string())?;
    let rows = opts
        .get("rows")
        .and_then(Value::as_u64)
        .filter(|&r| r > 0)
        .ok_or_else(|| "pty.spawn requires positive rows".to_string())?;

    let session_id = opts
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .map(Ok)
        .unwrap_or_else(storage::random_uuid_v4)?;

    let mut payload = Map::new();
    payload.insert("sessionId".into(), Value::String(session_id.clone()));
    payload.insert("cols".into(), Value::from(cols));
    payload.insert("rows".into(), Value::from(rows));

    for (src_key, dst_key) in [
        ("cwd", "cwd"),
        ("env", "env"),
        ("envToDelete", "envToDelete"),
        ("command", "command"),
        ("shellOverride", "shellOverride"),
        ("attachOnlyView", "attachOnly"),
        ("launchAgent", "launchAgent"),
        ("startupCommandDelivery", "startupCommandDelivery"),
        ("spawnIntent", "spawnIntent"),
    ] {
        if let Some(value) = opts.get(src_key) {
            if !value.is_null() {
                payload.insert(dst_key.into(), value.clone());
            }
        }
    }

    let reply = daemon_rpc(ctx, "createOrAttach", Some(Value::Object(payload)))?;
    let mut out = Map::new();
    out.insert("id".into(), Value::String(session_id));

    if let Some(incarnation_id) = reply.get("incarnationId").filter(|v| !v.is_null()) {
        out.insert("incarnationId".into(), incarnation_id.clone());
    }
    if let Some(is_new) = reply.get("isNew").and_then(Value::as_bool) {
        out.insert("isReattach".into(), Value::Bool(!is_new));
    }
    if let Some(launch_agent) = reply.get("launchAgent").filter(|v| !v.is_null()) {
        out.insert("launchAgent".into(), launch_agent.clone());
    }
    if let Some(shell_state) = reply.get("shellState").and_then(Value::as_str) {
        out.insert(
            "shellReadyArmed".into(),
            Value::Bool(shell_state == "ready"),
        );
    }

    if let Some(snapshot) = reply.get("snapshot").and_then(Value::as_object) {
        if let Some(data) = snapshot.get("data").filter(|v| !v.is_null()) {
            out.insert("snapshot".into(), data.clone());
        }
        if let Some(scols) = snapshot.get("cols").filter(|v| !v.is_null()) {
            out.insert("snapshotCols".into(), scols.clone());
        }
        if let Some(srows) = snapshot.get("rows").filter(|v| !v.is_null()) {
            out.insert("snapshotRows".into(), srows.clone());
        }
        if let Some(alt) = snapshot.get("alternateScreen").filter(|v| !v.is_null()) {
            out.insert("isAlternateScreen".into(), alt.clone());
        }
        if let Some(seq) = snapshot.get("seq").filter(|v| !v.is_null()) {
            out.insert("snapshotSeq".into(), seq.clone());
        }
        if let Some(kitty) = snapshot
            .get("kittyKeyboardFlags")
            .filter(|v| !v.is_null())
        {
            out.insert("snapshotKittyKeyboardFlags".into(), kitty.clone());
        }
        if let Some(owner) = snapshot.get("terminalOwner").filter(|v| !v.is_null()) {
            out.insert("snapshotTerminalOwner".into(), owner.clone());
        }
    }

    Ok(Value::Object(out))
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

fn pty_get_size(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.getSize")?;
    let reply = daemon_rpc(ctx, "getSize", Some(json!({ "sessionId": session_id })))?;
    if reply.get("cols").is_some() && reply.get("rows").is_some() {
        return Ok(json!({ "cols": reply["cols"], "rows": reply["rows"] }));
    }
    if let Some(size) = reply.get("size") {
        if size.is_object() {
            return Ok(size.clone());
        }
    }
    Ok(Value::Null)
}

fn pty_has_pty(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.hasPty")?;
    let reply = daemon_rpc(ctx, "listSessions", None)?;
    let exists = reply
        .get("sessions")
        .and_then(Value::as_array)
        .is_some_and(|sessions| {
            sessions.iter().any(|session| {
                let id_matches = session
                    .get("sessionId")
                    .or_else(|| session.get("id"))
                    .and_then(Value::as_str)
                    == Some(session_id.as_str());
                let is_alive = session
                    .get("isAlive")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                id_matches && is_alive
            })
        });
    Ok(Value::Bool(exists))
}

fn pty_clear_buffer(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.clearBuffer")?;
    daemon_rpc(
        ctx,
        "clearScrollback",
        Some(json!({ "sessionId": session_id })),
    )?;
    Ok(Value::Null)
}

fn pty_reset_input_modes(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.resetInputModes")?;
    daemon_rpc(
        ctx,
        "resetInputModes",
        Some(json!({ "sessionId": session_id })),
    )?;
    Ok(Value::Null)
}

fn pty_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let reply = daemon_rpc(ctx, "listSessions", None)?;
    Ok(reply
        .get("sessions")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new())))
}

pub const ROUTES: Routes = &[
    ("pty.spawn", pty_spawn),
    ("pty.write", pty_write),
    ("pty.resize", pty_resize),
    ("pty.kill", pty_kill),
    ("pty.signal", pty_signal),
    ("pty.getCwd", pty_get_cwd),
    ("pty.getSize", pty_get_size),
    ("pty.hasPty", pty_has_pty),
    ("pty.clearBuffer", pty_clear_buffer),
    ("pty.resetInputModes", pty_reset_input_modes),
    ("pty.list", pty_list),
];
