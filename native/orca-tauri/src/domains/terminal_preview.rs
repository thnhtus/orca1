use super::api::{to_host_value, Ctx, Routes};
use crate::{daemon_client, storage};
use serde_json::{json, Value};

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

fn require_pty_id(params: &Option<Value>) -> Option<String> {
    params
        .as_ref()
        .and_then(|v| v.get("ptyId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn terminal_preview_connect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let empty = json!({ "snapshot": null, "replay": [] });
    let Some(pty_id) = require_pty_id(&params) else {
        return Ok(empty);
    };
    let scrollback_rows = params
        .as_ref()
        .and_then(|v| v.pointer("/opts/scrollbackRows"))
        .and_then(Value::as_u64)
        .unwrap_or(200);
    let Ok(payload) = daemon_rpc(
        ctx,
        "getPtySize",
        Some(json!({ "sessionId": pty_id })),
    ) else {
        return Ok(empty);
    };
    let cols = payload.get("cols").and_then(Value::as_u64).unwrap_or(80);
    let rows = payload.get("rows").and_then(Value::as_u64).unwrap_or(24);
    let buffer = daemon_rpc(
        ctx,
        "readBuffer",
        Some(json!({ "sessionId": pty_id, "maxRows": scrollback_rows })),
    )
    .ok()
    .and_then(|v| v.get("data").and_then(Value::as_str).map(str::to_string))
    .unwrap_or_default();
    to_host_value(json!({
        "snapshot": {
            "data": buffer,
            "cols": cols,
            "rows": rows,
        },
        "replay": [],
    }))
}

fn terminal_preview_input(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(pty_id) = require_pty_id(&params) else {
        return Ok(Value::Bool(false));
    };
    let Some(data) = params
        .as_ref()
        .and_then(|v| v.get("data"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Bool(false));
    };
    let ok = daemon_rpc(
        ctx,
        "write",
        Some(json!({ "sessionId": pty_id, "data": data })),
    )
    .is_ok();
    to_host_value(ok)
}

fn terminal_preview_fit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(pty_id) = require_pty_id(&params) else {
        return Ok(Value::Null);
    };
    let Some(cols) = params.as_ref().and_then(|v| v.get("cols")).and_then(Value::as_u64) else {
        return Ok(Value::Null);
    };
    let Some(rows) = params.as_ref().and_then(|v| v.get("rows")).and_then(Value::as_u64) else {
        return Ok(Value::Null);
    };
    let cols = cols.clamp(1, 500);
    let rows = rows.clamp(1, 500);
    if daemon_rpc(
        ctx,
        "resize",
        Some(json!({ "sessionId": pty_id, "cols": cols, "rows": rows })),
    )
    .is_ok()
    {
        Ok(json!({ "cols": cols, "rows": rows }))
    } else {
        Ok(Value::Null)
    }
}

fn terminal_preview_ack(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn terminal_preview_unsubscribe(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("terminalPreview.connect", terminal_preview_connect),
    ("terminalPreview.input", terminal_preview_input),
    ("terminalPreview.fit", terminal_preview_fit),
    ("terminalPreview.ack", terminal_preview_ack),
    ("terminalPreview.unsubscribe", terminal_preview_unsubscribe),
];
