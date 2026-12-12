use super::api::{to_host_value, Ctx, Routes};
use crate::{daemon_client, pty_daemon_fallback, storage};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const MAX_SERIALIZED_BUFFERS: usize = 64;

#[derive(Default)]
struct PtyHostState {
    started_at_ms: u64,
    last_ack_ms: Option<u64>,
    last_user_input_ms: u64,
    renderer_dispatcher_ready: bool,
    requested_sizes: HashMap<String, (u64, u64)>,
    active_ptys: HashSet<String>,
    visible_ptys: HashSet<String>,
    hidden_ptys: HashSet<String>,
    delivery_interest_ptys: HashSet<String>,
    processed_chars_by_pty: HashMap<String, u64>,
    received_chars_by_pty: HashMap<String, u64>,
    serializer_gen_counter: u64,
    pending_serializer_by_pane: HashMap<String, u64>,
    ready_serializers: HashSet<String>,
    serialized_buffer_order: VecDeque<String>,
    serialized_buffers: HashMap<String, Value>,
    view_attributes: Option<Value>,
}

static PTY_HOST_STATE: OnceLock<Mutex<PtyHostState>> = OnceLock::new();
static NEXT_FALLBACK_GEN: AtomicU64 = AtomicU64::new(1);

fn host_state() -> &'static Mutex<PtyHostState> {
    PTY_HOST_STATE.get_or_init(|| {
        Mutex::new(PtyHostState {
            started_at_ms: storage::now_millis(),
            ..Default::default()
        })
    })
}

fn daemon_rpc(ctx: &Ctx<'_>, request_type: &str, payload: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
    let socket =
        daemon_client::daemon_socket_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    let token =
        daemon_client::daemon_token_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    pty_daemon_fallback::send_rpc_with_fallback(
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
        if let Some(kitty) = snapshot.get("kittyKeyboardFlags").filter(|v| !v.is_null()) {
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
    if let Ok(mut state) = host_state().lock() {
        state
            .requested_sizes
            .insert(session_id.clone(), (cols, rows));
    }
    daemon_rpc(
        ctx,
        "resize",
        Some(json!({ "sessionId": session_id, "cols": cols, "rows": rows })),
    )?;
    Ok(Value::Null)
}

fn pty_kill(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.kill")?;
    daemon_rpc(
        ctx,
        "kill",
        Some(json!({ "sessionId": session_id, "immediate": true })),
    )?;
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
    let cwd = daemon_rpc(ctx, "getCwd", Some(json!({ "sessionId": session_id })))
        .ok()
        .and_then(|reply| reply.get("cwd").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    Ok(Value::String(cwd))
}

fn pty_get_size(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.getSize")?;
    if let Ok(reply) = daemon_rpc(ctx, "getSize", Some(json!({ "sessionId": session_id }))) {
        if reply.get("cols").is_some() && reply.get("rows").is_some() {
            return Ok(json!({ "cols": reply["cols"], "rows": reply["rows"] }));
        }
        if let Some(size) = reply.get("size") {
            if size.is_object() {
                return Ok(size.clone());
            }
        }
    }
    if let Ok(state) = host_state().lock() {
        if let Some(&(cols, rows)) = state.requested_sizes.get(&session_id) {
            return Ok(json!({ "cols": cols, "rows": rows }));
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

fn pty_note_user_input(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut state) = host_state().lock() {
        state.last_user_input_ms = storage::now_millis();
    }
    Ok(Value::Null)
}

fn pty_write_accepted(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.writeAccepted")?;
    let data = params
        .as_ref()
        .and_then(|value| value.get("data"))
        .and_then(Value::as_str)
        .ok_or_else(|| "pty.writeAccepted requires data string".to_string())?;
    match daemon_rpc(
        ctx,
        "write",
        Some(json!({ "sessionId": session_id, "data": data })),
    ) {
        Ok(_) => Ok(Value::Bool(true)),
        Err(_) => {
            let _ = ctx
                .window
                .emit("host:pty:writeUnavailable", json!({ "id": session_id }));
            Ok(Value::Bool(false))
        }
    }
}

fn pty_claim_viewport(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.claimViewport")?;
    if let (Some(cols), Some(rows)) = (
        params
            .as_ref()
            .and_then(|v| v.get("cols"))
            .and_then(Value::as_u64),
        params
            .as_ref()
            .and_then(|v| v.get("rows"))
            .and_then(Value::as_u64),
    ) {
        if let Ok(mut state) = host_state().lock() {
            state
                .requested_sizes
                .insert(session_id.clone(), (cols, rows));
        }
        let _ = daemon_rpc(
            ctx,
            "resize",
            Some(json!({ "sessionId": session_id, "cols": cols, "rows": rows })),
        );
    }
    Ok(Value::Null)
}

fn pty_report_geometry(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let (Ok(session_id), Some(cols), Some(rows)) = (
        require_session_id(&params, "pty.reportGeometry"),
        params
            .as_ref()
            .and_then(|v| v.get("cols"))
            .and_then(Value::as_u64),
        params
            .as_ref()
            .and_then(|v| v.get("rows"))
            .and_then(Value::as_u64),
    ) {
        if let Ok(mut state) = host_state().lock() {
            state.requested_sizes.insert(session_id, (cols, rows));
        }
    }
    Ok(Value::Null)
}

fn pty_get_terminal_attention(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({}))
}

fn validate_fenced_kill_request(params: Option<&Value>) -> Option<(String, String, bool, bool)> {
    let obj = params?.as_object()?;
    let id = obj.get("id").and_then(Value::as_str)?.trim();
    let expected = obj
        .get("expectedIncarnationId")
        .and_then(Value::as_str)?
        .trim();
    let require_no_agent_owner = obj.get("requireNoAgentOwner").and_then(Value::as_bool)?;
    let require_unattached = obj.get("requireUnattached").and_then(Value::as_bool)?;
    if id.is_empty() || expected.is_empty() {
        return None;
    }
    Some((
        id.to_string(),
        expected.to_string(),
        require_no_agent_owner,
        require_unattached,
    ))
}

fn pty_kill_fenced(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some((session_id, expected_incarnation_id, require_no_agent_owner, require_unattached)) =
        validate_fenced_kill_request(params.as_ref())
    else {
        return Ok(json!({ "outcome": "refused", "reason": "unsupported" }));
    };

    let payload = json!({
        "sessionId": session_id,
        "immediate": true,
        "expectedIncarnationId": expected_incarnation_id,
        "requireNoAgentOwner": require_no_agent_owner,
        "requireUnattached": require_unattached,
    });
    match daemon_rpc(ctx, "kill", Some(payload)) {
        Ok(reply) => {
            if let Some(outcome) = reply.get("outcome").and_then(Value::as_str) {
                if outcome == "refused" {
                    let reason = reply
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("unverifiable");
                    return Ok(json!({ "outcome": "refused", "reason": reason }));
                }
                if outcome == "ended" || outcome == "already_exited" {
                    return Ok(json!({ "outcome": outcome }));
                }
            }
            Ok(json!({ "outcome": "ended" }))
        }
        Err(err) => {
            let lower = err.to_ascii_lowercase();
            if lower.contains("not found") || lower.contains("already_exited") {
                Ok(json!({ "outcome": "already_exited" }))
            } else if lower.contains("unknown") || lower.contains("unsupported") {
                Ok(json!({ "outcome": "refused", "reason": "unsupported" }))
            } else {
                Ok(json!({ "outcome": "refused", "reason": "unverifiable" }))
            }
        }
    }
}

fn pty_sleep_admitted(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let id = require_session_id(&params, "pty.sleepAdmitted").unwrap_or_default();
    let pane_key = params
        .as_ref()
        .and_then(|v| v.get("paneKey"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let admitted = !id.is_empty() && !pane_key.trim().is_empty();
    Ok(json!({
        "admitted": admitted,
        "terminalHandle": Value::Null,
    }))
}

fn pty_ack_cold_restore(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut state) = host_state().lock() {
        state.last_ack_ms = Some(storage::now_millis());
    }
    Ok(Value::Null)
}

fn pty_ack_hidden_output_restore_applied(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(mut state) = host_state().lock() {
        state.last_ack_ms = Some(storage::now_millis());
    }
    Ok(Value::Null)
}

fn pty_ack_data(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let (Ok(session_id), Some(obj)) = (
        require_session_id(&params, "pty.ackData"),
        params.as_ref().and_then(Value::as_object),
    ) {
        let processed = obj
            .get("processedChars")
            .and_then(Value::as_u64)
            .or_else(|| obj.get("charCount").and_then(Value::as_u64));
        if let Ok(mut state) = host_state().lock() {
            state.last_ack_ms = Some(storage::now_millis());
            if let Some(count) = processed {
                let entry = state.processed_chars_by_pty.entry(session_id).or_insert(0);
                *entry = (*entry).max(count);
            }
        }
    }
    Ok(Value::Null)
}

fn pty_respond_delivery_resync(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(processed) = params
        .as_ref()
        .and_then(|v| v.get("processedCharsByPty"))
        .and_then(Value::as_object)
    {
        if let Ok(mut state) = host_state().lock() {
            state.last_ack_ms = Some(storage::now_millis());
            for (pty_id, val) in processed {
                if let Some(count) = val.as_u64() {
                    let entry = state
                        .processed_chars_by_pty
                        .entry(pty_id.clone())
                        .or_insert(0);
                    *entry = (*entry).max(count);
                }
            }
        }
    }
    Ok(Value::Null)
}

fn build_delivery_health_reply(
    state: &mut PtyHostState,
    received: &Map<String, Value>,
    processed: &Map<String, Value>,
    now_ms: u64,
) -> Value {
    state.last_ack_ms = Some(now_ms);
    for (id, val) in received {
        if let Some(count) = val.as_u64() {
            let entry = state.received_chars_by_pty.entry(id.clone()).or_insert(0);
            *entry = (*entry).max(count);
        }
    }
    for (id, val) in processed {
        if let Some(count) = val.as_u64() {
            let entry = state.processed_chars_by_pty.entry(id.clone()).or_insert(0);
            *entry = (*entry).max(count);
        }
    }
    let mut in_flight_total: u64 = 0;
    let mut in_flight_count: u64 = 0;
    for (id, &rx) in &state.received_chars_by_pty {
        let ack = state.processed_chars_by_pty.get(id).copied().unwrap_or(0);
        if rx > ack {
            in_flight_total = in_flight_total.saturating_add(rx - ack);
            in_flight_count += 1;
        }
    }
    json!({
        "inFlightTotalChars": in_flight_total,
        "inFlightPtyCount": in_flight_count,
        "msSinceLastAck": 0,
    })
}

fn pty_report_renderer_delivery_state(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let empty = Map::new();
    let received = params
        .as_ref()
        .and_then(|v| v.get("receivedCharsByPty"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let processed = params
        .as_ref()
        .and_then(|v| v.get("processedCharsByPty"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut state = host_state()
        .lock()
        .map_err(|_| "pty host state lock poisoned".to_string())?;
    Ok(build_delivery_health_reply(
        &mut state,
        received,
        processed,
        storage::now_millis(),
    ))
}

fn pty_renderer_dispatcher_ready(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut state) = host_state().lock() {
        state.renderer_dispatcher_ready = true;
    }
    Ok(Value::Null)
}

fn pty_set_active_renderer_pty(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.setActiveRendererPty")?;
    let active = params
        .as_ref()
        .and_then(|v| v.get("active"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Ok(mut state) = host_state().lock() {
        if active {
            state.active_ptys.insert(session_id.clone());
        } else {
            state.active_ptys.remove(&session_id);
        }
    }
    let _ = daemon_rpc(
        ctx,
        "setSessionBackground",
        Some(json!({ "sessionId": session_id, "background": !active })),
    );
    Ok(Value::Null)
}

fn pty_set_renderer_pty_visible(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.setRendererPtyVisible")?;
    let visible = params
        .as_ref()
        .and_then(|v| v.get("visible"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Ok(mut state) = host_state().lock() {
        if visible {
            state.visible_ptys.insert(session_id);
        } else {
            state.visible_ptys.remove(&session_id);
        }
    }
    Ok(Value::Null)
}

fn pty_set_hidden_renderer_pty(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.setHiddenRendererPty")?;
    let hidden = params
        .as_ref()
        .and_then(|v| v.get("hidden"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Ok(mut state) = host_state().lock() {
        if hidden {
            state.hidden_ptys.insert(session_id);
        } else {
            state.hidden_ptys.remove(&session_id);
        }
    }
    Ok(Value::Null)
}

fn pty_set_pty_delivery_interest(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = require_session_id(&params, "pty.setPtyDeliveryInterest")?;
    let interested = params
        .as_ref()
        .and_then(|v| v.get("interested"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if let Ok(mut state) = host_state().lock() {
        if interested {
            state.delivery_interest_ptys.insert(session_id);
        } else {
            state.delivery_interest_ptys.remove(&session_id);
        }
    }
    Ok(Value::Null)
}

fn pty_publish_terminal_view_attributes(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(attrs) = params.as_ref() {
        if let Ok(mut state) = host_state().lock() {
            state.view_attributes = Some(attrs.clone());
        }
        let _ = daemon_rpc(ctx, "setColorQueryReplyColors", Some(attrs.clone()));
    }
    Ok(Value::Null)
}

fn pty_get_renderer_delivery_debug_snapshot(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let state = host_state()
        .lock()
        .map_err(|_| "pty host state lock poisoned".to_string())?;
    let now = storage::now_millis();
    let ms_since_last_ack = state.last_ack_ms.map(|ack| now.saturating_sub(ack));
    let uptime_ms = now.saturating_sub(state.started_at_ms);

    let mut per_pty = Vec::new();
    for (id, &rx) in &state.received_chars_by_pty {
        let ack = state.processed_chars_by_pty.get(id).copied().unwrap_or(0);
        let in_flight = rx.saturating_sub(ack);
        per_pty.push(json!({
            "id": id,
            "sentChars": rx,
            "ackedChars": ack,
            "inFlightChars": in_flight,
            "pendingChars": 0,
            "hidden": state.hidden_ptys.contains(id),
            "visible": state.visible_ptys.contains(id),
            "active": state.active_ptys.contains(id),
            "msSinceLastSend": Value::Null,
            "msSinceLastAck": ms_since_last_ack,
        }));
    }

    Ok(json!({
        "pendingPtyCount": 0,
        "pendingChars": 0,
        "maxPendingCharsByPty": 0,
        "rendererInFlightPtyCount": 0,
        "rendererInFlightChars": 0,
        "maxRendererInFlightCharsByPty": 0,
        "activeRendererPtyCount": state.active_ptys.len(),
        "flushScheduled": false,
        "peakPendingChars": 0,
        "peakMaxPendingCharsByPty": 0,
        "peakRendererInFlightChars": 0,
        "peakMaxRendererInFlightCharsByPty": 0,
        "ackGatedFlushSkipCount": 0,
        "hiddenDeliveryGatedPtyCount": state.hidden_ptys.len(),
        "hiddenDeliveryGatedVisiblePtyCount": 0,
        "hiddenDeliveryGatedActivePtyCount": 0,
        "deliveryInterestPtyCount": state.delivery_interest_ptys.len(),
        "hiddenDeliveryDroppedChars": 0,
        "hiddenDeliveryDroppedChunks": 0,
        "pendingDroppedChars": 0,
        "diagnostics": {
            "appVersion": env!("CARGO_PKG_VERSION"),
            "mainUptimeMs": uptime_ms,
            "windowFocused": Value::Null,
            "windowVisible": Value::Null,
            "windowMinimized": Value::Null,
            "msSinceLastPowerSuspend": Value::Null,
            "msSinceLastPowerResume": Value::Null,
            "perPty": per_pty,
            "breadcrumbs": [],
        },
        "rendererLifecycleResetCount": 0,
        "lastLifecycleResetClearedChars": 0,
        "rendererPtyDispatcherReady": state.renderer_dispatcher_ready,
        "rendererDispatcherReadyForcedCount": 0,
    }))
}

fn pty_reset_renderer_delivery_debug(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(mut state) = host_state().lock() {
        state.processed_chars_by_pty.clear();
        state.received_chars_by_pty.clear();
        state.last_ack_ms = None;
    }
    Ok(Value::Null)
}

fn client_only_unverifiable_inspection(reason: &str) -> Value {
    json!({
        "foregroundProcess": Value::Null,
        "hasChildProcesses": false,
        "verdict": "unverifiable",
        "reason": reason,
    })
}

fn pty_has_child_processes(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Ok(session_id) = require_session_id(&params, "pty.hasChildProcesses") else {
        return Ok(Value::Bool(false));
    };
    let has = daemon_rpc(
        ctx,
        "inspectProcess",
        Some(json!({ "sessionId": session_id })),
    )
    .ok()
    .and_then(|reply| reply.get("hasChildProcesses").and_then(Value::as_bool))
    .unwrap_or(false);
    Ok(Value::Bool(has))
}

fn extract_foreground_process(reply: &Value) -> Option<String> {
    reply
        .get("foregroundProcess")
        .or_else(|| reply.get("processName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn pty_get_foreground_process(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Ok(session_id) = require_session_id(&params, "pty.getForegroundProcess") else {
        return Ok(Value::Null);
    };
    let name = daemon_rpc(
        ctx,
        "getForegroundProcess",
        Some(json!({ "sessionId": session_id })),
    )
    .ok()
    .and_then(|reply| extract_foreground_process(&reply));
    Ok(match name {
        Some(s) => Value::String(s),
        None => Value::Null,
    })
}

fn pty_inspect_process(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Ok(session_id) = require_session_id(&params, "pty.inspectProcess") else {
        return Ok(client_only_unverifiable_inspection("terminal_gone"));
    };
    let mut payload = Map::new();
    payload.insert("sessionId".into(), Value::String(session_id));
    if let Some(opts) = params.as_ref().and_then(Value::as_object) {
        for key in [
            "expectedIncarnationId",
            "scanChildProcesses",
            "steadyState",
            "jobMembershipOnly",
            "foregroundOnly",
        ] {
            if let Some(val) = opts.get(key) {
                payload.insert(key.into(), val.clone());
            }
        }
    }
    match daemon_rpc(ctx, "inspectProcess", Some(Value::Object(payload))) {
        Ok(reply) if reply.is_object() => Ok(reply),
        _ => Ok(client_only_unverifiable_inspection("transport_loss")),
    }
}

fn pty_confirm_foreground_process(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Ok(session_id) = require_session_id(&params, "pty.confirmForegroundProcess") else {
        return Ok(Value::Null);
    };
    let name = daemon_rpc(
        ctx,
        "confirmForegroundProcess",
        Some(json!({ "sessionId": session_id })),
    )
    .ok()
    .and_then(|reply| extract_foreground_process(&reply));
    Ok(match name {
        Some(s) => Value::String(s),
        None => Value::Null,
    })
}

fn pty_is_codex_on_shared_server(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "joined": false }))
}

fn pty_disable_codex_shared_server_auto_start(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let ok = Command::new("codex")
        .args(["features", "disable", "daemon_auto_start"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    Ok(Value::Bool(ok))
}

fn pty_stop_codex_shared_server(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let ok = Command::new("codex")
        .args(["app-server", "daemon", "stop"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    Ok(Value::Bool(ok))
}

fn pty_opened_before_claude_accounts(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn pty_claude_diff_panel_may_auto_open(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let is_host = params
        .as_ref()
        .and_then(|v| v.get("target"))
        .and_then(|t| t.get("runtime"))
        .and_then(Value::as_str)
        == Some("host");
    if !is_host {
        return Ok(Value::Bool(false));
    }
    let Ok(session_id) = require_session_id(&params, "pty.claudeDiffPanelMayAutoOpen") else {
        return Ok(Value::Bool(false));
    };
    let cols = daemon_rpc(ctx, "getSize", Some(json!({ "sessionId": session_id })))
        .ok()
        .and_then(|r| r.get("cols").and_then(Value::as_u64))
        .unwrap_or(0);
    let claude_json = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join(".claude.json").is_file())
        .unwrap_or(false);
    Ok(Value::Bool(claude_json && cols >= 140))
}

fn pty_read_newer_daemon_held_screen(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

fn pty_reopen_newer_daemon_terminals(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "reopened": false }))
}

fn sanitize_pty_ids(params: Option<&Value>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    let Some(arr) = params
        .and_then(|v| v.get("ids").or(Some(v)))
        .and_then(Value::as_array)
    else {
        return ids;
    };
    for val in arr.iter().take(512) {
        if let Some(id) = val.as_str().map(str::trim) {
            if !id.is_empty() && id.len() <= 512 && seen.insert(id.to_string()) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

fn compute_snapshot_capabilities(ids: &[String], daemon_reachable: bool) -> Vec<Value> {
    ids.iter()
        .map(|id| {
            json!({
                "id": id,
                "authoritative": if daemon_reachable { Value::Bool(true) } else { Value::Null },
            })
        })
        .collect()
}

fn pty_get_authoritative_buffer_snapshot_capabilities(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let ids = sanitize_pty_ids(params.as_ref());
    let reachable = storage::user_data_dir(ctx.app).ok().is_some_and(|ud| {
        let rt = daemon_client::resolve_daemon_runtime_dir(&ud);
        daemon_client::probe_daemon_endpoint(&rt, daemon_client::DAEMON_PROTOCOL_VERSION)
            == daemon_client::EndpointLiveness::Occupied
    });
    Ok(Value::Array(compute_snapshot_capabilities(&ids, reachable)))
}

fn filter_gone_session_ids(ids: &[String], live_sessions: &[Value]) -> Vec<String> {
    let live: HashSet<&str> = live_sessions
        .iter()
        .filter(|s| s.get("isAlive").and_then(Value::as_bool).unwrap_or(true))
        .filter_map(|s| {
            s.get("sessionId")
                .or_else(|| s.get("id"))
                .and_then(Value::as_str)
        })
        .collect();
    ids.iter()
        .filter(|id| !id.starts_with("remote-") && !live.contains(id.as_str()))
        .cloned()
        .collect()
}

fn pty_get_gone_session_ids(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let ids = sanitize_pty_ids(params.as_ref());
    if ids.is_empty() {
        return Ok(Value::Array(Vec::new()));
    }
    // Never mark sessions gone if the daemon itself cannot answer.
    let Ok(reply) = daemon_rpc(ctx, "listSessions", None) else {
        return Ok(Value::Array(Vec::new()));
    };
    let Some(sessions) = reply.get("sessions").and_then(Value::as_array) else {
        return Ok(Value::Array(Vec::new()));
    };
    to_host_value(filter_gone_session_ids(&ids, sessions))
}

fn pty_move_leaf_to_new_tab(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(obj) = params.as_ref().and_then(Value::as_object) else {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    };
    let Some(source_tab_id) = obj.get("sourceTabId").and_then(Value::as_str) else {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    };
    let Some(target_tab_id) = obj.get("targetTabId").and_then(Value::as_str) else {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    };
    let Some(leaf_id) = obj.get("leafId").and_then(Value::as_str) else {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    };
    let Some(worktree_id) = obj.get("worktreeId").and_then(Value::as_str) else {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    };
    if source_tab_id.is_empty()
        || target_tab_id.is_empty()
        || leaf_id.is_empty()
        || worktree_id.is_empty()
        || source_tab_id == target_tab_id
    {
        return Ok(json!({ "status": "refused", "reason": "invalid_request" }));
    }

    let Some(Value::Object(mut session)) =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
    else {
        return Ok(json!({ "status": "not_held" }));
    };
    let layouts = session
        .get("terminalLayoutsByTabId")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if layouts.contains_key(target_tab_id) {
        return Ok(json!({ "status": "refused", "reason": "target_tab_exists" }));
    }
    if !layouts.contains_key(source_tab_id) {
        return Ok(json!({ "status": "not_held" }));
    }

    let pty_id = obj.get("ptyId").cloned().unwrap_or(Value::Null);
    let mut tabs = session
        .get("tabsByWorktree")
        .and_then(Value::as_object)
        .and_then(|m| m.get(worktree_id))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if tabs
        .iter()
        .any(|t| t.get("id").and_then(Value::as_str) == Some(target_tab_id))
    {
        return Ok(json!({ "status": "refused", "reason": "target_tab_exists" }));
    }
    tabs.push(json!({ "id": target_tab_id, "title": "Terminal" }));
    let mut tabs_by_wt = session
        .get("tabsByWorktree")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    tabs_by_wt.insert(worktree_id.to_string(), Value::Array(tabs));
    session.insert("tabsByWorktree".to_string(), Value::Object(tabs_by_wt));
    storage::write_profile_state_domain(
        ctx.app,
        "workspaceSession",
        &Value::Object(session),
        None,
    )?;
    Ok(json!({
        "status": "moved",
        "ptyId": pty_id,
        "tabId": target_tab_id,
    }))
}

fn pty_get_main_buffer_snapshot(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Ok(session_id) = require_session_id(&params, "pty.getMainBufferSnapshot") else {
        return Ok(Value::Null);
    };
    let mut payload = Map::new();
    payload.insert("sessionId".into(), Value::String(session_id));
    if let Some(rows) = params
        .as_ref()
        .and_then(|v| v.get("opts"))
        .and_then(|o| o.get("scrollbackRows"))
        .and_then(Value::as_u64)
    {
        payload.insert("scrollbackRows".into(), Value::from(rows.min(50_000)));
    }
    let Ok(reply) = daemon_rpc(ctx, "getSnapshot", Some(Value::Object(payload))) else {
        return Ok(Value::Null);
    };
    let snapshot = reply.get("snapshot").cloned().unwrap_or(reply);
    if snapshot.get("data").is_some() && snapshot.get("cols").is_some() {
        Ok(snapshot)
    } else {
        Ok(Value::Null)
    }
}

fn pty_get_side_effect_snapshot(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn pty_send_serialized_buffer(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(obj) = params.as_ref().and_then(Value::as_object) {
        if let Some(req_id) = obj.get("requestId").and_then(Value::as_str) {
            if let Ok(mut state) = host_state().lock() {
                if !state.serialized_buffers.contains_key(req_id)
                    && state.serialized_buffer_order.len() >= MAX_SERIALIZED_BUFFERS
                {
                    if let Some(old) = state.serialized_buffer_order.pop_front() {
                        state.serialized_buffers.remove(&old);
                    }
                }
                state.serialized_buffer_order.push_back(req_id.to_string());
                state.serialized_buffers.insert(
                    req_id.to_string(),
                    obj.get("snapshot").cloned().unwrap_or(Value::Null),
                );
            }
        }
    }
    Ok(Value::Null)
}

fn declare_serializer_gen(state: &mut PtyHostState, pane_key: &str) -> Result<u64, String> {
    if pane_key.trim().is_empty() || pane_key.len() > 512 {
        return Err("Invalid paneKey".to_string());
    }
    state.serializer_gen_counter = state.serializer_gen_counter.saturating_add(1);
    let gen = state.serializer_gen_counter;
    state
        .pending_serializer_by_pane
        .insert(pane_key.to_string(), gen);
    Ok(gen)
}

fn settle_serializer_gen(state: &mut PtyHostState, pane_key: &str, gen: u64) -> bool {
    if state.pending_serializer_by_pane.get(pane_key).copied() == Some(gen) {
        state.pending_serializer_by_pane.remove(pane_key);
        true
    } else {
        false
    }
}

fn pty_declare_pending_pane_serializer(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let pane_key = params
        .as_ref()
        .and_then(|v| {
            v.as_str()
                .or_else(|| v.get("paneKey").and_then(Value::as_str))
        })
        .unwrap_or_default();
    if let Ok(mut state) = host_state().lock() {
        return Ok(Value::from(declare_serializer_gen(&mut state, pane_key)?));
    }
    Ok(Value::from(
        NEXT_FALLBACK_GEN.fetch_add(1, Ordering::Relaxed),
    ))
}

fn pty_settle_pane_serializer(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let (Some(pane_key), Some(gen)) = (
        params
            .as_ref()
            .and_then(|v| v.get("paneKey"))
            .and_then(Value::as_str),
        params
            .as_ref()
            .and_then(|v| v.get("gen"))
            .and_then(Value::as_u64),
    ) {
        if let Ok(mut state) = host_state().lock() {
            settle_serializer_gen(&mut state, pane_key, gen);
        }
    }
    Ok(Value::Null)
}

fn pty_clear_pending_pane_serializer(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    pty_settle_pane_serializer(_ctx, params)
}

fn pty_report_renderer_serializer_ready(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(pty_id) = require_session_id(&params, "pty.reportRendererSerializerReady") {
        if let Ok(mut state) = host_state().lock() {
            state.ready_serializers.insert(pty_id);
        }
    }
    Ok(Value::Null)
}

fn pty_management_async_io_health(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match daemon_rpc(ctx, "asyncIoHealth", None) {
        Ok(reply) if reply.get("state").is_some() => Ok(reply),
        _ => Ok(json!({ "state": "unverifiable" })),
    }
}

fn pty_management_list_sessions(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match daemon_rpc(ctx, "listSessions", None) {
        Ok(reply) => {
            let mut sessions = reply
                .get("sessions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for item in &mut sessions {
                if let Some(obj) = item.as_object_mut() {
                    obj.entry("protocolVersion".to_string())
                        .or_insert_with(|| Value::from(daemon_client::DAEMON_PROTOCOL_VERSION));
                }
            }
            Ok(json!({ "sessions": sessions, "degraded": false }))
        }
        Err(_) => Ok(json!({ "sessions": [], "degraded": true })),
    }
}

fn pty_management_kill_all(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Ok(reply) = daemon_rpc(ctx, "listSessions", None) else {
        return Ok(json!({
            "killedCount": 0,
            "remainingCount": 0,
            "killedSessionIds": [],
            "listingIncomplete": true,
        }));
    };
    let sessions = reply
        .get("sessions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let initial_ids: Vec<String> = sessions
        .iter()
        .filter_map(|s| {
            s.get("sessionId")
                .or_else(|| s.get("id"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
        .collect();
    if initial_ids.is_empty() {
        return Ok(json!({ "killedCount": 0, "remainingCount": 0, "killedSessionIds": [] }));
    }
    let mut killed_ids = Vec::new();
    for id in &initial_ids {
        if daemon_rpc(
            ctx,
            "kill",
            Some(json!({ "sessionId": id, "immediate": true })),
        )
        .is_ok()
        {
            killed_ids.push(id.clone());
        }
    }
    let remaining_count = initial_ids.len().saturating_sub(killed_ids.len());
    Ok(json!({
        "killedCount": killed_ids.len(),
        "remainingCount": remaining_count,
        "killedSessionIds": killed_ids,
    }))
}

fn pty_management_kill_one(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(session_id) = params
        .as_ref()
        .and_then(|v| v.get("sessionId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(json!({ "success": false }));
    };
    let ok = daemon_rpc(
        ctx,
        "kill",
        Some(json!({ "sessionId": session_id, "immediate": true })),
    )
    .is_ok();
    Ok(json!({ "success": ok }))
}

fn pty_management_restart(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let ok = daemon_rpc(ctx, "shutdown", Some(json!({ "killSessions": false }))).is_ok();
    Ok(json!({ "success": ok }))
}

/// Host teardown: drop renderer-side buffers and close the shared daemon connections. Sessions stay
/// alive in the daemon so a relaunch reattaches warm, matching Electron's normal quit path.
/// `kill_sessions` is reserved for explicit full-cleanup paths.
pub fn shutdown_host_connections(kill_sessions: bool) {
    if let Ok(mut state) = host_state().lock() {
        state.active_ptys.clear();
        state.visible_ptys.clear();
        state.hidden_ptys.clear();
        state.delivery_interest_ptys.clear();
        state.processed_chars_by_pty.clear();
        state.received_chars_by_pty.clear();
        state.pending_serializer_by_pane.clear();
        state.ready_serializers.clear();
        state.serialized_buffer_order.clear();
        state.serialized_buffers.clear();
        state.requested_sizes.clear();
        if kill_sessions {
            state.renderer_dispatcher_ready = false;
            state.view_attributes = None;
        }
    }
    daemon_client::disconnect_paired_client();
}

fn pty_management_mac_tcc_attribution(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let health = if std::env::consts::OS == "macos" {
        let occupied = storage::user_data_dir(ctx.app).ok().is_some_and(|ud| {
            let rt = daemon_client::resolve_daemon_runtime_dir(&ud);
            daemon_client::probe_daemon_endpoint(&rt, daemon_client::DAEMON_PROTOCOL_VERSION)
                == daemon_client::EndpointLiveness::Occupied
        });
        if occupied {
            "intact"
        } else {
            "unknown"
        }
    } else {
        "unknown"
    };
    Ok(json!({ "health": health, "folderAccessMismatch": Value::Null }))
}

fn pty_management_reset_folder_access(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "outcome": "unsupported" }))
}

fn pty_management_severed_daemon(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "severed": Value::Null }))
}

fn pty_management_restart_severed_daemon(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let valid = params.as_ref().and_then(Value::as_object).is_some_and(|o| {
        o.get("pid").and_then(Value::as_i64).is_some_and(|p| p > 0)
            && o.get("linuxStartTicks").and_then(Value::as_str).is_some()
            && o.get("bootId").and_then(Value::as_str).is_some()
    });
    let reason = if valid { "not-severed" } else { "unverifiable" };
    Ok(json!({ "status": "refused", "reason": reason }))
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
    ("pty.noteUserInput", pty_note_user_input),
    ("pty.writeAccepted", pty_write_accepted),
    ("pty.claimViewport", pty_claim_viewport),
    ("pty.reportGeometry", pty_report_geometry),
    ("pty.getTerminalAttention", pty_get_terminal_attention),
    ("pty.killFenced", pty_kill_fenced),
    ("pty.sleepAdmitted", pty_sleep_admitted),
    ("pty.ackColdRestore", pty_ack_cold_restore),
    (
        "pty.ackHiddenOutputRestoreApplied",
        pty_ack_hidden_output_restore_applied,
    ),
    ("pty.ackData", pty_ack_data),
    ("pty.respondDeliveryResync", pty_respond_delivery_resync),
    (
        "pty.reportRendererDeliveryState",
        pty_report_renderer_delivery_state,
    ),
    ("pty.rendererDispatcherReady", pty_renderer_dispatcher_ready),
    ("pty.setActiveRendererPty", pty_set_active_renderer_pty),
    ("pty.setRendererPtyVisible", pty_set_renderer_pty_visible),
    ("pty.setHiddenRendererPty", pty_set_hidden_renderer_pty),
    ("pty.setPtyDeliveryInterest", pty_set_pty_delivery_interest),
    (
        "pty.publishTerminalViewAttributes",
        pty_publish_terminal_view_attributes,
    ),
    (
        "pty.getRendererDeliveryDebugSnapshot",
        pty_get_renderer_delivery_debug_snapshot,
    ),
    (
        "pty.resetRendererDeliveryDebug",
        pty_reset_renderer_delivery_debug,
    ),
    ("pty.hasChildProcesses", pty_has_child_processes),
    ("pty.getForegroundProcess", pty_get_foreground_process),
    ("pty.inspectProcess", pty_inspect_process),
    (
        "pty.confirmForegroundProcess",
        pty_confirm_foreground_process,
    ),
    ("pty.isCodexOnSharedServer", pty_is_codex_on_shared_server),
    (
        "pty.disableCodexSharedServerAutoStart",
        pty_disable_codex_shared_server_auto_start,
    ),
    ("pty.stopCodexSharedServer", pty_stop_codex_shared_server),
    (
        "pty.openedBeforeClaudeAccounts",
        pty_opened_before_claude_accounts,
    ),
    (
        "pty.claudeDiffPanelMayAutoOpen",
        pty_claude_diff_panel_may_auto_open,
    ),
    (
        "pty.readNewerDaemonHeldScreen",
        pty_read_newer_daemon_held_screen,
    ),
    (
        "pty.reopenNewerDaemonTerminals",
        pty_reopen_newer_daemon_terminals,
    ),
    (
        "pty.getAuthoritativeBufferSnapshotCapabilities",
        pty_get_authoritative_buffer_snapshot_capabilities,
    ),
    ("pty.getGoneSessionIds", pty_get_gone_session_ids),
    ("pty.moveLeafToNewTab", pty_move_leaf_to_new_tab),
    ("pty.getMainBufferSnapshot", pty_get_main_buffer_snapshot),
    ("pty.getSideEffectSnapshot", pty_get_side_effect_snapshot),
    ("pty.sendSerializedBuffer", pty_send_serialized_buffer),
    (
        "pty.declarePendingPaneSerializer",
        pty_declare_pending_pane_serializer,
    ),
    ("pty.settlePaneSerializer", pty_settle_pane_serializer),
    (
        "pty.clearPendingPaneSerializer",
        pty_clear_pending_pane_serializer,
    ),
    (
        "pty.reportRendererSerializerReady",
        pty_report_renderer_serializer_ready,
    ),
    (
        "pty.managementAsyncIoHealth",
        pty_management_async_io_health,
    ),
    ("pty.managementListSessions", pty_management_list_sessions),
    ("pty.managementKillAll", pty_management_kill_all),
    ("pty.managementKillOne", pty_management_kill_one),
    ("pty.managementRestart", pty_management_restart),
    (
        "pty.managementMacTccAttribution",
        pty_management_mac_tcc_attribution,
    ),
    (
        "pty.managementResetFolderAccess",
        pty_management_reset_folder_access,
    ),
    ("pty.managementSeveredDaemon", pty_management_severed_daemon),
    (
        "pty.managementRestartSeveredDaemon",
        pty_management_restart_severed_daemon,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializer_generations_and_delivery_report_track_state() {
        let mut state = PtyHostState::default();
        let gen1 = declare_serializer_gen(&mut state, "tab1:leaf1").unwrap();
        let gen2 = declare_serializer_gen(&mut state, "tab1:leaf1").unwrap();
        assert_eq!(gen2, gen1 + 1);
        assert!(!settle_serializer_gen(&mut state, "tab1:leaf1", gen1));
        assert!(settle_serializer_gen(&mut state, "tab1:leaf1", gen2));
        assert!(declare_serializer_gen(&mut state, "  ").is_err());

        let mut rx = Map::new();
        rx.insert("p1".into(), Value::from(100));
        let mut ack = Map::new();
        ack.insert("p1".into(), Value::from(40));
        let reply = build_delivery_health_reply(&mut state, &rx, &ack, 1_000);
        assert_eq!(reply["inFlightTotalChars"], 60);
        assert_eq!(reply["inFlightPtyCount"], 1);
    }

    #[test]
    fn gone_session_filtering_and_capabilities_respect_bounds() {
        let ids = vec![
            "local-alive".to_string(),
            "local-gone".to_string(),
            "remote-abc".to_string(),
        ];
        let live = vec![
            json!({ "sessionId": "local-alive", "isAlive": true }),
            json!({ "sessionId": "local-gone", "isAlive": false }),
        ];
        assert_eq!(filter_gone_session_ids(&ids, &live), vec!["local-gone"]);

        let caps = compute_snapshot_capabilities(&ids, true);
        assert_eq!(caps.len(), 3);
        assert_eq!(caps[0]["authoritative"], true);
        let unreach = compute_snapshot_capabilities(&ids, false);
        assert!(unreach[0]["authoritative"].is_null());
    }

    #[test]
    fn fenced_termination_validation_and_unverifiable_inspection() {
        assert!(validate_fenced_kill_request(None).is_none());
        assert!(validate_fenced_kill_request(Some(&json!({ "id": "p1" }))).is_none());
        assert!(validate_fenced_kill_request(Some(&json!({
            "id": "p1",
            "expectedIncarnationId": "inc1",
            "requireNoAgentOwner": true,
            "requireUnattached": false,
        })))
        .is_some());

        let inspect = client_only_unverifiable_inspection("transport_loss");
        assert_eq!(inspect["verdict"], "unverifiable");
        assert_eq!(inspect["reason"], "transport_loss");
        assert_eq!(inspect["hasChildProcesses"], false);
    }
}
