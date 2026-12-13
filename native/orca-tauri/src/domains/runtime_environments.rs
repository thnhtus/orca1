use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_dialogs, storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::Emitter;

const PAIRING_INPUT_MAX_CHARS: usize = 32_768;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParsedPairingOffer {
    v: u64,
    endpoint: String,
    device_token: String,
    public_key_b64: String,
    #[serde(default)]
    paired_device_id: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Default)]
struct EnvRuntimeState {
    snapshots: HashMap<String, Value>,
    status_seq: u64,
    restored_moves: Vec<Value>,
    leave_behind_targets: HashSet<String>,
    keep_server_targets: HashSet<String>,
    active_subscriptions: HashSet<String>,
}

fn state() -> &'static Mutex<EnvRuntimeState> {
    static STATE: OnceLock<Mutex<EnvRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(EnvRuntimeState::default()))
}

fn atomic_write_json(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let text =
        serde_json::to_string_pretty(value).map_err(|e| format!("serialize json: {e}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    std::fs::write(&tmp, text)
        .map_err(|e| format!("write temp {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), path.display()))
}

fn read_json_or_null(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null)
}

fn environments_file_path(user_data: &Path) -> PathBuf {
    user_data.join("orca-environments.json")
}

fn sidecar_file_path(user_data: &Path) -> PathBuf {
    user_data.join("orca-environments-sidecar.json")
}

fn port_forwards_file_path(user_data: &Path) -> PathBuf {
    user_data.join("orca-environment-port-forwards.json")
}

fn load_catalog_in_dir(user_data: &Path) -> Result<(Vec<Value>, Map<String, Value>), String> {
    let raw = read_json_or_null(&environments_file_path(user_data));
    let envs = raw
        .get("environments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let sidecar = read_json_or_null(&sidecar_file_path(user_data))
        .as_object()
        .cloned()
        .unwrap_or_default();

    let merged = envs
        .into_iter()
        .map(|mut env| {
            if let (Some(id), Some(obj)) = (
                env.get("id").and_then(Value::as_str).map(str::to_string),
                env.as_object_mut(),
            ) {
                if let Some(extra) = sidecar.get(&id).and_then(Value::as_object) {
                    for (k, v) in extra {
                        obj.insert(k.clone(), v.clone());
                    }
                }
            }
            env
        })
        .collect();
    Ok((merged, sidecar))
}

fn save_catalog_in_dir(
    user_data: &Path,
    envs: &[Value],
    sidecar: &Map<String, Value>,
) -> Result<(), String> {
    let mut persisted_envs = Vec::with_capacity(envs.len());
    let mut next_sidecar = sidecar.clone();

    for env in envs {
        let Some(obj) = env.as_object() else {
            continue;
        };
        let mut persisted = Map::new();
        for key in [
            "id",
            "name",
            "createdAt",
            "updatedAt",
            "pairingRevision",
            "pairedDeviceId",
            "lastUsedAt",
            "runtimeId",
            "source",
            "connectionDependency",
            "endpoints",
            "preferredEndpointId",
        ] {
            if let Some(v) = obj.get(key) {
                persisted.insert(key.to_string(), v.clone());
            }
        }
        if let Some(id) = obj.get("id").and_then(Value::as_str) {
            let mut extra = next_sidecar
                .get(id)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for skey in [
                "sshAccess",
                "pendingSshAccessOperation",
                "orcadDeployment",
                "orcadMigratedAt",
                "reconciliation",
            ] {
                if let Some(v) = obj.get(skey) {
                    extra.insert(skey.to_string(), v.clone());
                } else {
                    extra.remove(skey);
                }
            }
            if extra.is_empty() {
                next_sidecar.remove(id);
            } else {
                next_sidecar.insert(id.to_string(), Value::Object(extra));
            }
        }
        persisted_envs.push(Value::Object(persisted));
    }

    let store_doc = json!({
        "version": 1,
        "environments": persisted_envs,
    });
    atomic_write_json(&environments_file_path(user_data), &store_doc)?;
    atomic_write_json(
        &sidecar_file_path(user_data),
        &Value::Object(next_sidecar),
    )?;
    Ok(())
}

fn normalize_base64url(raw: &str) -> String {
    let mut s: String = raw
        .trim()
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    while !s.len().is_multiple_of(4) {
        s.push('=');
    }
    s
}

fn fingerprint_public_key(pub_b64: &str) -> String {
    let normalized = normalize_base64url(pub_b64);
    let bytes = os_dialogs::decode_base64(&normalized)
        .unwrap_or_else(|_| pub_b64.as_bytes().to_vec());
    let digest = Sha256::digest(&bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn redact_environment(env: &Value) -> Value {
    let mut cloned = env.clone();
    if let Some(obj) = cloned.as_object_mut() {
        let mut first_pub_key: Option<String> = None;
        if let Some(endpoints) = obj.get_mut("endpoints").and_then(Value::as_array_mut) {
            for ep in endpoints {
                if let Some(ep_obj) = ep.as_object_mut() {
                    if first_pub_key.is_none() {
                        first_pub_key = ep_obj
                            .get("publicKeyB64")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                    }
                    ep_obj.remove("deviceToken");
                    ep_obj.remove("publicKeyB64");
                }
            }
        }
        if let Some(pk) = first_pub_key {
            obj.insert(
                "hostKeyFingerprint".to_string(),
                Value::String(fingerprint_public_key(&pk)),
            );
        }
    }
    cloned
}

fn parse_pairing_code_str(raw: &str) -> Result<ParsedPairingOffer, (String, String)> {
    if raw.len() > PAIRING_INPUT_MAX_CHARS {
        return Err((
            "access-link-invalid".to_string(),
            "Pairing code exceeds safe size.".to_string(),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err((
            "access-link-invalid".to_string(),
            "Pairing code is empty.".to_string(),
        ));
    }

    let b64_part = if trimmed.to_ascii_lowercase().starts_with("orca://") {
        let after_scheme = &trimmed["orca://".len()..];
        let (authority, rest) = match after_scheme.find(['?', '#', '/']) {
            Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
            None => (after_scheme, ""),
        };
        if !authority.eq_ignore_ascii_case("pair") {
            return Err((
                "access-link-invalid".to_string(),
                "Invalid pairing URL host.".to_string(),
            ));
        }
        let code_from_query = rest.split('?').nth(1).and_then(|q| {
            let query_only = q.split('#').next().unwrap_or(q);
            query_only.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == "code" && !v.is_empty()).then_some(v)
            })
        });
        let code_from_hash = rest
            .split('#')
            .nth(1)
            .filter(|h| !h.is_empty());
        code_from_query
            .or(code_from_hash)
            .ok_or_else(|| {
                (
                    "access-link-invalid".to_string(),
                    "Pairing URL does not contain a pairing code.".to_string(),
                )
            })?
            .to_string()
    } else {
        trimmed.to_string()
    };

    let decoded = os_dialogs::decode_base64(&normalize_base64url(&b64_part)).map_err(|_| {
        (
            "access-link-invalid".to_string(),
            "Pairing code is not valid base64.".to_string(),
        )
    })?;
    let text = String::from_utf8(decoded).map_err(|_| {
        (
            "access-link-invalid".to_string(),
            "Pairing code payload is not UTF-8.".to_string(),
        )
    })?;
    let offer: ParsedPairingOffer = serde_json::from_str(&text).map_err(|_| {
        (
            "access-link-invalid".to_string(),
            "Pairing code payload is invalid JSON.".to_string(),
        )
    })?;

    if offer.v != 2 {
        return Err((
            "access-link-invalid".to_string(),
            format!("Unsupported pairing offer version: {}", offer.v),
        ));
    }
    if offer.endpoint.trim().is_empty()
        || offer.device_token.trim().is_empty()
        || offer.public_key_b64.trim().is_empty()
    {
        return Err((
            "access-link-invalid".to_string(),
            "Pairing offer is missing required fields.".to_string(),
        ));
    }
    if offer.scope.as_deref() == Some("mobile") {
        return Err((
            "access-link-invalid".to_string(),
            "This link grants mobile-only access. Generate a link for another Orca client."
                .to_string(),
        ));
    }
    Ok(offer)
}

fn extract_host_port(endpoint: &str) -> Option<(String, u16)> {
    let trimmed = endpoint.trim();
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("wss://") {
        (443u16, r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else if let Some(r) = trimmed.strip_prefix("ws://") {
        (80u16, r)
    } else {
        let r = trimmed.strip_prefix("http://")?;
        (80u16, r)
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let end_bracket = after_bracket.find(']')?;
        let host = &after_bracket[..end_bracket];
        let port = after_bracket[end_bracket + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return (!host.is_empty()).then(|| (host.to_string(), port));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => p
            .parse::<u16>()
            .ok()
            .filter(|_| !h.is_empty())
            .map(|port| (h.to_string(), port)),
        None => Some((authority.to_string(), default_port)),
    }
}

fn check_tcp_reachable(endpoint: &str) -> Result<(), String> {
    let Some((host, port)) = extract_host_port(endpoint) else {
        return Err(format!("Unsupported runtime endpoint URL: {endpoint}"));
    };
    let addrs = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| format!("Cannot resolve {host}:{port}: {e}"))?;
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
            Ok(_) => return Ok(()),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.map_or_else(
        || format!("No address found for {host}:{port}"),
        |e| format!("Cannot connect to {host}:{port}: {e}"),
    ))
}

fn build_environment_from_offer(id: &str, name: &str, offer: &ParsedPairingOffer) -> Result<Value, String> {
    let now = catalog::now_ms();
    let endpoint_id = catalog::random_id()?;
    let mut obj = json!({
        "id": id,
        "name": name.trim(),
        "createdAt": now,
        "updatedAt": now,
        "pairingRevision": 1,
        "lastUsedAt": Value::Null,
        "runtimeId": Value::Null,
        "source": "manual",
        "endpoints": [
            {
                "id": endpoint_id,
                "kind": "websocket",
                "label": "Default",
                "endpoint": offer.endpoint,
                "deviceToken": offer.device_token,
                "publicKeyB64": offer.public_key_b64,
            }
        ],
        "preferredEndpointId": endpoint_id,
    });
    if let (Some(pid), Some(map)) = (offer.paired_device_id.as_ref(), obj.as_object_mut()) {
        map.insert("pairedDeviceId".to_string(), Value::String(pid.clone()));
    }
    Ok(obj)
}

fn resolve_env_in_list<'a>(envs: &'a [Value], selector: &str) -> Result<(usize, &'a Value), String> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Err("Runtime environment selector is required".to_string());
    }
    if let Some((idx, env)) = envs
        .iter()
        .enumerate()
        .find(|(_, e)| e.get("id").and_then(Value::as_str) == Some(trimmed))
    {
        return Ok((idx, env));
    }
    let matches: Vec<(usize, &Value)> = envs
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.eq_ignore_ascii_case(trimmed))
        })
        .collect();
    match matches.len() {
        0 => Err(format!("Runtime environment not found: {trimmed}")),
        1 => Ok(matches[0]),
        _ => Err(format!("Ambiguous runtime environment selector: {trimmed}")),
    }
}

fn make_snapshot(env: &Value, seq: u64, verification: &str, transport: &str) -> Value {
    let id = env
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let rev = env
        .get("pairingRevision")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    json!({
        "environmentId": id,
        "pairingRevision": rev,
        "sequence": seq,
        "checkedAt": catalog::now_ms(),
        "status": Value::Null,
        "verification": verification,
        "transport": transport,
    })
}

fn env_desktop_created_chat_ids(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

fn env_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    Ok(Value::Array(envs.iter().map(redact_environment).collect()))
}

fn env_resolve(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.resolve")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.resolve")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    Ok(redact_environment(env))
}

fn env_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.remove")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.remove")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (mut envs, mut sidecar) = load_catalog_in_dir(&user_data)?;
    let (idx, _) = resolve_env_in_list(&envs, &selector)?;
    let removed = envs.remove(idx);
    if let Some(id) = removed.get("id").and_then(Value::as_str) {
        sidecar.remove(id);
        if let Ok(mut guard) = state().lock() {
            guard.snapshots.remove(id);
        }
    }
    save_catalog_in_dir(&user_data, &envs, &sidecar)?;
    let _ = ctx.window.emit("host:runtime-environments:catalog-changed", ());
    Ok(json!({ "removed": redact_environment(&removed) }))
}

fn env_add_from_pairing_code(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.addFromPairingCode")?;
    let name = catalog::required_text(args, "name", "runtimeEnvironments.addFromPairingCode")?;
    let pairing_code = catalog::required_text(
        args,
        "pairingCode",
        "runtimeEnvironments.addFromPairingCode",
    )?;
    let offer = parse_pairing_code_str(&pairing_code).map_err(|(_, msg)| msg)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (mut envs, sidecar) = load_catalog_in_dir(&user_data)?;
    let env_id = catalog::random_id()?;
    let env = build_environment_from_offer(&env_id, &name, &offer)?;
    let public_env = redact_environment(&env);
    envs.push(env);
    save_catalog_in_dir(&user_data, &envs, &sidecar)?;
    let _ = ctx.window.emit("host:runtime-environments:catalog-changed", ());
    Ok(json!({ "environment": public_env }))
}

fn env_verify_and_add_from_pairing_code(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.verifyAndAddFromPairingCode")?;
    let _name = catalog::required_text(
        args,
        "name",
        "runtimeEnvironments.verifyAndAddFromPairingCode",
    )?;
    let pairing_code = catalog::required_text(
        args,
        "pairingCode",
        "runtimeEnvironments.verifyAndAddFromPairingCode",
    )?;
    let allow_loopback = args
        .get("allowLoopback")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let offer = match parse_pairing_code_str(&pairing_code) {
        Ok(o) => o,
        Err((kind, message)) => {
            return Ok(json!({
                "ok": false,
                "kind": kind,
                "message": message,
            }));
        }
    };
    if !allow_loopback
        && (offer.endpoint.contains("127.0.0.1") || offer.endpoint.contains("localhost"))
    {
        return Ok(json!({
            "ok": false,
            "kind": "host-unreachable",
            "message": "Loopback pairing endpoint is disabled unless allowLoopback is set.",
        }));
    }
    if let Err(err) = check_tcp_reachable(&offer.endpoint) {
        return Ok(json!({
            "ok": false,
            "kind": "host-unreachable",
            "message": err,
        }));
    }
    Ok(json!({
        "ok": false,
        "kind": "connection-interrupted",
        "message": "Remote E2EE pairing handshake is not yet implemented in the Tauri host; use addFromPairingCode or an Electron-paired catalog.",
    }))
}

fn env_repair_from_pairing_code(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.repairFromPairingCode")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.repairFromPairingCode")?;
    let pairing_code = catalog::required_text(
        args,
        "pairingCode",
        "runtimeEnvironments.repairFromPairingCode",
    )?;
    let offer = match parse_pairing_code_str(&pairing_code) {
        Ok(o) => o,
        Err((kind, message)) => {
            return Ok(json!({ "ok": false, "kind": kind, "message": message }));
        }
    };
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let _ = resolve_env_in_list(&envs, &selector)?;
    if let Err(err) = check_tcp_reachable(&offer.endpoint) {
        return Ok(json!({
            "ok": false,
            "kind": "host-unreachable",
            "message": err,
        }));
    }
    Ok(json!({
        "ok": false,
        "kind": "connection-interrupted",
        "message": "Remote E2EE re-pair handshake is not yet implemented in the Tauri host.",
    }))
}

fn env_get_status_snapshots(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let mut guard = state().lock().map_err(|_| "env state lock poisoned")?;
    let mut list = Vec::with_capacity(envs.len());
    for env in &envs {
        let id = env.get("id").and_then(Value::as_str).unwrap_or_default();
        if let Some(existing) = guard.snapshots.get(id) {
            list.push(existing.clone());
        } else {
            guard.status_seq += 1;
            let seq = guard.status_seq;
            let snap = make_snapshot(env, seq, "unavailable", "disconnected");
            guard.snapshots.insert(id.to_string(), snap.clone());
            list.push(snap);
        }
    }
    Ok(Value::Array(list))
}

fn emit_env_status(ctx: &Ctx<'_>, env: &Value, verification: &str, transport: &str) -> Value {
    let snap = if let Ok(mut guard) = state().lock() {
        guard.status_seq += 1;
        let seq = guard.status_seq;
        let s = make_snapshot(env, seq, verification, transport);
        if let Some(id) = env.get("id").and_then(Value::as_str) {
            guard.snapshots.insert(id.to_string(), s.clone());
        }
        s
    } else {
        make_snapshot(env, 1, verification, transport)
    };
    let _ = ctx
        .window
        .emit("host:runtime-environments:status-changed", snap.clone());
    snap
}

fn env_disconnect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.disconnect")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.disconnect")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    let _ = emit_env_status(ctx, env, "unavailable", "disconnected");
    Ok(json!({ "disconnected": redact_environment(env) }))
}

fn env_connect_or_status(ctx: &Ctx<'_>, params: Option<Value>, method_name: &str) -> Result<Value, String> {
    let args = catalog::object_of(&params, method_name)?;
    let selector = catalog::required_text(args, "selector", method_name)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    let endpoint = env
        .get("endpoints")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|e| e.get("endpoint"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let reachable = !endpoint.is_empty() && check_tcp_reachable(endpoint).is_ok();
    let _ = emit_env_status(
        ctx,
        env,
        "unavailable",
        if reachable { "connecting" } else { "disconnected" },
    );
    Ok(json!({
        "id": method_name,
        "ok": false,
        "error": {
            "code": if reachable { "not_connected" } else { "host_unreachable" },
            "message": if reachable {
                "Remote runtime WebSocket E2EE session transport is not connected."
            } else {
                "Remote runtime environment is unreachable."
            },
        },
        "_meta": { "runtimeId": Value::Null },
    }))
}

fn env_connect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    env_connect_or_status(ctx, params, "runtimeEnvironments.connect")
}

fn env_get_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    env_connect_or_status(ctx, params, "runtimeEnvironments.getStatus")
}

fn env_call(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.call")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.call")?;
    let method = catalog::required_text(args, "method", "runtimeEnvironments.call")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    let runtime_id = env.get("runtimeId").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "id": catalog::random_id()?,
        "ok": false,
        "error": {
            "code": "not_connected",
            "message": format!("Remote RPC '{method}' requires an active E2EE runtime connection."),
        },
        "_meta": { "runtimeId": runtime_id },
    }))
}

fn env_prepare_browser_placement(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let pref = params
        .as_ref()
        .and_then(|v| v.get("preference"))
        .and_then(Value::as_str)
        .unwrap_or("auto");
    if pref == "client" {
        return Ok(json!({
            "kind": "client",
            "browserHostClientId": "tauri-desktop",
        }));
    }
    Ok(json!({ "kind": "server" }))
}

fn env_retry_connections_now(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn env_subscribe(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.subscribe")?;
    let sub_id = catalog::trimmed_text(args, "subscriptionId")
        .unwrap_or_else(|| catalog::random_id().unwrap_or_else(|_| "sub".to_string()));
    if let Ok(mut guard) = state().lock() {
        guard.active_subscriptions.insert(sub_id.clone());
    }
    Ok(json!({ "subscriptionId": sub_id }))
}

fn env_subscribe_crew_attempt(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.subscribeCrewAttempt")?;
    let sub_id = catalog::required_text(
        args,
        "subscriptionId",
        "runtimeEnvironments.subscribeCrewAttempt",
    )?;
    Ok(json!({
        "subscriptionId": sub_id,
        "ok": false,
        "failure": {
            "message": "Remote E2EE subscription channel is not connected on this host.",
            "code": "not_connected",
            "fact": { "kind": "operation", "operation": "subscription" },
        },
    }))
}

fn env_cancel_subscription(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.cancelSubscription")?;
    let sub_id = catalog::required_text(
        args,
        "subscriptionId",
        "runtimeEnvironments.cancelSubscription",
    )?;
    if let Ok(mut guard) = state().lock() {
        guard.active_subscriptions.remove(&sub_id);
    }
    Ok(Value::Null)
}

// --- ManagedOrcad sub-API ---

fn managed_orcad_get_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadGetStatus")?;
    let selector = catalog::required_text(
        args,
        "selector",
        "runtimeEnvironments.managedOrcadGetStatus",
    )?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    let env_id = env.get("id").and_then(Value::as_str).unwrap_or_default();
    let ssh_target_id = env
        .pointer("/orcadDeployment/sshTargetId")
        .or_else(|| env.pointer("/sshAccess/sshTargetId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "environmentId": env_id,
        "sshTargetId": ssh_target_id,
        "activeVersion": Value::Null,
        "previousVersion": Value::Null,
        "activatedAt": Value::Null,
        "rollbackAvailable": false,
        "recovery": Value::Null,
        "terminals": { "kind": "unverifiable", "count": Value::Null },
        "migration": Value::Null,
        "deferredUpdate": Value::Null,
    }))
}

fn managed_orcad_defer(code: &str, reason: &str) -> Value {
    json!({
        "outcome": "deferred",
        "candidateVersion": env!("CARGO_PKG_VERSION"),
        "code": code,
        "reason": reason,
        "forceable": false,
    })
}

fn managed_orcad_refuse(code: &str, reason: &str) -> Value {
    json!({
        "outcome": "refused",
        "verdict": "unverifiable",
        "code": code,
        "reason": reason,
    })
}

fn managed_orcad_deploy(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(managed_orcad_defer(
        "orcad_deploy_unavailable",
        "Managed orcad remote deployment over SSH is not yet available in the Tauri host.",
    ))
}

fn managed_orcad_update(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(managed_orcad_defer(
        "orcad_update_unavailable",
        "Managed orcad update over SSH is not yet available in the Tauri host.",
    ))
}

fn managed_orcad_rollback(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "outcome": "refused",
        "code": "orcad_rollback_unavailable",
        "reason": "Managed orcad rollback is not yet available in the Tauri host.",
    }))
}

fn managed_orcad_recover(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "outcome": "none" }))
}

fn managed_orcad_restart(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "outcome": "not-restarted",
        "reason": "Managed orcad restart over SSH is not yet available in the Tauri host.",
    }))
}

fn managed_orcad_reclaim_stale_lock(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "status": "unsupported",
        "message": "Remote orcad stale lock reclaim is not available in the Tauri host.",
    }))
}

fn managed_orcad_stop(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(managed_orcad_refuse(
        "orcad_stop_unverifiable",
        "Cannot verify remote orcad daemon exit without an active SSH control session.",
    ))
}

fn managed_orcad_cancel_stop(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "outcome": "none" }))
}

fn managed_orcad_forget(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadForget")?;
    let selector = catalog::required_text(args, "selector", "runtimeEnvironments.managedOrcadForget")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let (mut envs, mut sidecar) = load_catalog_in_dir(&user_data)?;
    let (idx, _) = resolve_env_in_list(&envs, &selector)?;
    let env_id = envs[idx]
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let ssh_target_id = envs[idx]
        .pointer("/orcadDeployment/sshTargetId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if let Some(obj) = envs[idx].as_object_mut() {
        obj.remove("orcadDeployment");
        if obj.get("connectionDependency").and_then(Value::as_str) == Some("ssh-tunnel")
            && !obj.contains_key("sshAccess")
        {
            obj.remove("connectionDependency");
        }
    }
    sidecar.remove(&env_id);
    save_catalog_in_dir(&user_data, &envs, &sidecar)?;
    let _ = ctx.window.emit("host:runtime-environments:catalog-changed", ());
    Ok(json!({
        "outcome": "forgotten",
        "verdict": "unverifiable",
        "environmentId": env_id,
        "sshTargetId": ssh_target_id,
    }))
}

fn managed_orcad_link_ssh_access(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadLinkSshAccess")?;
    let selector = args
        .get("selector")
        .or_else(|| args.get("environmentId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("linkSshAccess requires selector or environmentId")?
        .to_string();
    let user_data = storage::user_data_dir(ctx.app)?;
    let (envs, _) = load_catalog_in_dir(&user_data)?;
    let (_, env) = resolve_env_in_list(&envs, &selector)?;
    Ok(redact_environment(env))
}

fn managed_orcad_unlink_ssh_access(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadUnlinkSshAccess")?;
    let selector = args
        .get("selector")
        .or_else(|| args.get("environmentId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("unlinkSshAccess requires selector or environmentId")?
        .to_string();
    let user_data = storage::user_data_dir(ctx.app)?;
    let (mut envs, sidecar) = load_catalog_in_dir(&user_data)?;
    let (idx, _) = resolve_env_in_list(&envs, &selector)?;
    if let Some(obj) = envs[idx].as_object_mut() {
        obj.remove("sshAccess");
        if obj.get("connectionDependency").and_then(Value::as_str) == Some("ssh-tunnel")
            && !obj.contains_key("orcadDeployment")
        {
            obj.remove("connectionDependency");
        }
    }
    let updated = redact_environment(&envs[idx]);
    save_catalog_in_dir(&user_data, &envs, &sidecar)?;
    let _ = ctx.window.emit("host:runtime-environments:catalog-changed", ());
    Ok(updated)
}

fn managed_orcad_convert_ssh_host(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(managed_orcad_refuse(
        "orcad_convert_unavailable",
        "Converting an SSH host into a managed orcad server is not yet implemented in the Tauri host.",
    ))
}

fn managed_orcad_list_pending_migrations(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

fn managed_orcad_preview_delta_move(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadPreviewDeltaMove")?;
    let ssh_target_id = catalog::required_text(
        args,
        "sshTargetId",
        "runtimeEnvironments.managedOrcadPreviewDeltaMove",
    )?;
    Ok(json!({
        "sshTargetId": ssh_target_id,
        "environmentId": "",
        "added": [],
        "notReflected": { "edited": [], "removed": [] },
        "blockers": [],
    }))
}

fn managed_orcad_move_delta(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "outcome": "refused",
        "code": "orcad_delta_move_unavailable",
        "reason": "Managed orcad delta move requires an active SSH managed deployment.",
        "blockers": [],
    }))
}

fn managed_orcad_keep_server_version(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.managedOrcadKeepServerVersion")?;
    let ssh_target_id = catalog::required_text(
        args,
        "sshTargetId",
        "runtimeEnvironments.managedOrcadKeepServerVersion",
    )?;
    if let Ok(mut guard) = state().lock() {
        guard.keep_server_targets.insert(ssh_target_id);
    }
    Ok(Value::Null)
}

fn managed_orcad_allow_move_leaving_behind(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(
        &params,
        "runtimeEnvironments.managedOrcadAllowMoveLeavingBehind",
    )?;
    let ssh_target_id = catalog::required_text(
        args,
        "sshTargetId",
        "runtimeEnvironments.managedOrcadAllowMoveLeavingBehind",
    )?;
    if let Ok(mut guard) = state().lock() {
        guard.leave_behind_targets.insert(ssh_target_id);
    }
    Ok(Value::Null)
}

// --- PortForwards sub-API ---

fn read_env_port_forwards(user_data: &Path) -> Vec<Value> {
    read_json_or_null(&port_forwards_file_path(user_data))
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn write_env_port_forwards(ctx: &Ctx<'_>, user_data: &Path, forwards: &[Value], env_id: &str) -> Result<(), String> {
    let arr = Value::Array(forwards.to_vec());
    atomic_write_json(&port_forwards_file_path(user_data), &arr)?;
    let env_forwards: Vec<Value> = forwards
        .iter()
        .filter(|f| f.get("connectionId").and_then(Value::as_str) == Some(env_id))
        .cloned()
        .collect();
    let _ = ctx.window.emit(
        "host:runtime-environments:port-forwards-changed",
        json!({ "environmentId": env_id, "forwards": env_forwards }),
    );
    Ok(())
}

fn port_forwards_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    Ok(Value::Array(read_env_port_forwards(&user_data)))
}

fn port_forwards_add(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.portForwardsAdd")?;
    let env_id = catalog::required_text(args, "environmentId", "runtimeEnvironments.portForwardsAdd")?;
    let local_port = super::ssh::validate_port(
        args.get("localPort")
            .and_then(Value::as_u64)
            .ok_or("localPort is required")?,
        "localPort",
    )?;
    let remote_host = super::ssh::validate_ssh_token(
        &catalog::required_text(args, "remoteHost", "runtimeEnvironments.portForwardsAdd")?,
        "remoteHost",
    )?;
    let remote_port = super::ssh::validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("remotePort is required")?,
        "remotePort",
    )?;
    let label = catalog::trimmed_text(args, "label");

    let user_data = storage::user_data_dir(ctx.app)?;
    let mut list = read_env_port_forwards(&user_data);
    let mut entry = json!({
        "id": catalog::random_id()?,
        "connectionId": env_id,
        "localPort": local_port,
        "remoteHost": remote_host,
        "remotePort": remote_port,
    });
    if let (Some(lbl), Some(m)) = (label, entry.as_object_mut()) {
        m.insert("label".to_string(), Value::String(lbl));
    }
    list.push(entry.clone());
    write_env_port_forwards(ctx, &user_data, &list, &env_id)?;
    Ok(entry)
}

fn port_forwards_update(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.portForwardsUpdate")?;
    let id = catalog::required_text(args, "id", "runtimeEnvironments.portForwardsUpdate")?;
    let env_id = catalog::required_text(
        args,
        "environmentId",
        "runtimeEnvironments.portForwardsUpdate",
    )?;
    let local_port = super::ssh::validate_port(
        args.get("localPort")
            .and_then(Value::as_u64)
            .ok_or("localPort is required")?,
        "localPort",
    )?;
    let remote_host = super::ssh::validate_ssh_token(
        &catalog::required_text(args, "remoteHost", "runtimeEnvironments.portForwardsUpdate")?,
        "remoteHost",
    )?;
    let remote_port = super::ssh::validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("remotePort is required")?,
        "remotePort",
    )?;
    let label = catalog::trimmed_text(args, "label");

    let user_data = storage::user_data_dir(ctx.app)?;
    let mut list = read_env_port_forwards(&user_data);
    let mut updated = None;
    for row in &mut list {
        if row.get("id").and_then(Value::as_str) == Some(id.as_str()) {
            let mut next = json!({
                "id": id,
                "connectionId": env_id,
                "localPort": local_port,
                "remoteHost": remote_host,
                "remotePort": remote_port,
            });
            if let (Some(lbl), Some(m)) = (label.as_ref(), next.as_object_mut()) {
                m.insert("label".to_string(), Value::String(lbl.clone()));
            }
            *row = next.clone();
            updated = Some(next);
            break;
        }
    }
    let Some(entry) = updated else {
        return Err(format!("Port forward not found: {id}"));
    };
    write_env_port_forwards(ctx, &user_data, &list, &env_id)?;
    Ok(entry)
}

fn port_forwards_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.portForwardsRemove")?;
    let id = catalog::required_text(args, "id", "runtimeEnvironments.portForwardsRemove")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let mut list = read_env_port_forwards(&user_data);
    let Some(pos) = list
        .iter()
        .position(|f| f.get("id").and_then(Value::as_str) == Some(id.as_str()))
    else {
        return Ok(Value::Bool(false));
    };
    let removed = list.remove(pos);
    let env_id = removed
        .get("connectionId")
        .and_then(Value::as_str)
        .unwrap_or("");
    write_env_port_forwards(ctx, &user_data, &list, env_id)?;
    Ok(Value::Bool(true))
}

fn port_forwards_ensure(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtimeEnvironments.portForwardsEnsure")?;
    let env_id = catalog::required_text(args, "environmentId", "runtimeEnvironments.portForwardsEnsure")?;
    let remote_port = super::ssh::validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("remotePort is required")?,
        "remotePort",
    )?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let list = read_env_port_forwards(&user_data);
    if let Some(existing) = list.into_iter().find(|f| {
        f.get("connectionId").and_then(Value::as_str) == Some(env_id.as_str())
            && f.get("remotePort").and_then(Value::as_u64) == Some(u64::from(remote_port))
    }) {
        return Ok(json!({ "entry": existing, "created": false }));
    }
    let mut add_args = json!({
        "environmentId": env_id,
        "localPort": remote_port,
        "remoteHost": "127.0.0.1",
        "remotePort": remote_port,
    });
    if let (Some(lbl), Some(m)) = (catalog::trimmed_text(args, "label"), add_args.as_object_mut()) {
        m.insert("label".to_string(), Value::String(lbl));
    }
    let entry = port_forwards_add(ctx, Some(add_args))?;
    Ok(json!({ "entry": entry, "created": true }))
}

fn port_forwards_take_restored_moves(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut guard = state().lock().map_err(|_| "env state lock poisoned")?;
    let moves = std::mem::take(&mut guard.restored_moves);
    Ok(Value::Array(moves))
}

// --- WslHosts sub-API ---

fn wsl_hosts_get_capability(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        Ok(json!({ "serverFiles": false, "acceptsNewWork": false }))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(json!({ "serverFiles": false, "acceptsNewWork": false }))
    }
}

fn wsl_hosts_list_distros(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let Ok(output) = std::process::Command::new("wsl.exe")
            .args(["--list", "--quiet"])
            .output()
        else {
            return Ok(json!([]));
        };
        if !output.status.success() {
            return Ok(json!([]));
        }
        let rows: Vec<Value> = super::wsl::parse_wsl_distro_list(&output.stdout)
            .into_iter()
            .map(|name| {
                json!({
                    "name": name,
                    "state": "unverifiable",
                    "version": Value::Null,
                    "environmentId": Value::Null,
                })
            })
            .collect();
        Ok(Value::Array(rows))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(json!([]))
    }
}

fn wsl_hosts_add(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "kind": "disabled",
        "message": "WSL hosts require Windows with packaged orcad server files.",
    }))
}

fn wsl_hosts_remove(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "stopped": false,
        "reason": "WSL host management is unavailable on this platform.",
        "verdict": "unverifiable",
    }))
}

fn wsl_hosts_noop_void(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn wsl_hosts_get_statuses(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

pub const ROUTES: Routes = &[
    ("runtimeEnvironments.desktopCreatedChatIds", env_desktop_created_chat_ids),
    ("runtimeEnvironments.getStatusSnapshots", env_get_status_snapshots),
    ("runtimeEnvironments.list", env_list),
    ("runtimeEnvironments.addFromPairingCode", env_add_from_pairing_code),
    (
        "runtimeEnvironments.verifyAndAddFromPairingCode",
        env_verify_and_add_from_pairing_code,
    ),
    ("runtimeEnvironments.repairFromPairingCode", env_repair_from_pairing_code),
    ("runtimeEnvironments.resolve", env_resolve),
    ("runtimeEnvironments.remove", env_remove),
    ("runtimeEnvironments.disconnect", env_disconnect),
    ("runtimeEnvironments.connect", env_connect),
    ("runtimeEnvironments.getStatus", env_get_status),
    (
        "runtimeEnvironments.prepareBrowserClientHostPlacement",
        env_prepare_browser_placement,
    ),
    ("runtimeEnvironments.retryConnectionsNow", env_retry_connections_now),
    ("runtimeEnvironments.call", env_call),
    ("runtimeEnvironments.subscribeCrewAttempt", env_subscribe_crew_attempt),
    ("runtimeEnvironments.cancelSubscription", env_cancel_subscription),
    ("runtimeEnvironments.subscribe", env_subscribe),
    ("runtimeEnvironments.managedOrcadDeploy", managed_orcad_deploy),
    ("runtimeEnvironments.managedOrcadGetStatus", managed_orcad_get_status),
    ("runtimeEnvironments.managedOrcadUpdate", managed_orcad_update),
    ("runtimeEnvironments.managedOrcadRollback", managed_orcad_rollback),
    ("runtimeEnvironments.managedOrcadRecover", managed_orcad_recover),
    ("runtimeEnvironments.managedOrcadRestart", managed_orcad_restart),
    (
        "runtimeEnvironments.managedOrcadReclaimStaleLock",
        managed_orcad_reclaim_stale_lock,
    ),
    ("runtimeEnvironments.managedOrcadStop", managed_orcad_stop),
    ("runtimeEnvironments.managedOrcadCancelStop", managed_orcad_cancel_stop),
    ("runtimeEnvironments.managedOrcadForget", managed_orcad_forget),
    (
        "runtimeEnvironments.managedOrcadLinkSshAccess",
        managed_orcad_link_ssh_access,
    ),
    (
        "runtimeEnvironments.managedOrcadUnlinkSshAccess",
        managed_orcad_unlink_ssh_access,
    ),
    (
        "runtimeEnvironments.managedOrcadConvertSshHost",
        managed_orcad_convert_ssh_host,
    ),
    (
        "runtimeEnvironments.managedOrcadListPendingMigrations",
        managed_orcad_list_pending_migrations,
    ),
    (
        "runtimeEnvironments.managedOrcadPreviewDeltaMove",
        managed_orcad_preview_delta_move,
    ),
    ("runtimeEnvironments.managedOrcadMoveDelta", managed_orcad_move_delta),
    (
        "runtimeEnvironments.managedOrcadKeepServerVersion",
        managed_orcad_keep_server_version,
    ),
    (
        "runtimeEnvironments.managedOrcadAllowMoveLeavingBehind",
        managed_orcad_allow_move_leaving_behind,
    ),
    ("runtimeEnvironments.portForwardsList", port_forwards_list),
    ("runtimeEnvironments.portForwardsAdd", port_forwards_add),
    ("runtimeEnvironments.portForwardsUpdate", port_forwards_update),
    ("runtimeEnvironments.portForwardsRemove", port_forwards_remove),
    ("runtimeEnvironments.portForwardsEnsure", port_forwards_ensure),
    (
        "runtimeEnvironments.portForwardsTakeRestoredMoves",
        port_forwards_take_restored_moves,
    ),
    ("runtimeEnvironments.wslHostsGetCapability", wsl_hosts_get_capability),
    ("runtimeEnvironments.wslHostsListDistros", wsl_hosts_list_distros),
    ("runtimeEnvironments.wslHostsAdd", wsl_hosts_add),
    ("runtimeEnvironments.wslHostsRemove", wsl_hosts_remove),
    ("runtimeEnvironments.wslHostsConnect", wsl_hosts_noop_void),
    ("runtimeEnvironments.wslHostsGetStatuses", wsl_hosts_get_statuses),
    ("runtimeEnvironments.wslHostsSetVisibleWork", wsl_hosts_noop_void),
    ("runtimeEnvironments.wslHostsFocusHost", wsl_hosts_noop_void),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn b64url_encode(bytes: &[u8]) -> String {
        os_dialogs::encode_base64(bytes)
            .replace('+', "-")
            .replace('/', "_")
            .trim_end_matches('=')
            .to_string()
    }

    #[test]
    fn parses_pairing_codes_and_rejects_invalid_variants() {
        let valid_json = json!({
            "v": 2,
            "endpoint": "wss://remote.example:6768/ws",
            "deviceToken": "secret-tok",
            "publicKeyB64": os_dialogs::encode_base64(&[7u8; 32]),
            "scope": "runtime",
        });
        let code = b64url_encode(valid_json.to_string().as_bytes());
        let url = format!("orca://pair?code={code}");
        assert_eq!(
            parse_pairing_code_str(&url).unwrap().endpoint,
            "wss://remote.example:6768/ws"
        );
        assert_eq!(parse_pairing_code_str(&code).unwrap().v, 2);

        // Wrong host authority must be rejected.
        let bad_host = format!("orca://pairing?code={code}");
        assert!(parse_pairing_code_str(&bad_host).is_err());

        // Mobile scope must be refused.
        let mobile_code = b64url_encode(
            json!({
                "v": 2,
                "endpoint": "wss://remote.example/ws",
                "deviceToken": "tok",
                "publicKeyB64": "abc",
                "scope": "mobile",
            })
            .to_string()
            .as_bytes(),
        );
        assert!(parse_pairing_code_str(&mobile_code).is_err());
    }

    #[test]
    fn catalog_roundtrip_persists_splits_sidecar_and_redacts_secrets() {
        let dir = std::env::temp_dir().join(format!(
            "orca-env-test-{}-{}",
            std::process::id(),
            catalog::now_ms() as u64
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let offer = ParsedPairingOffer {
            v: 2,
            endpoint: "wss://box.local:6768/ws".to_string(),
            device_token: "super-secret-device-token".to_string(),
            public_key_b64: os_dialogs::encode_base64(&[9u8; 32]),
            paired_device_id: Some("dev-1".to_string()),
            scope: Some("runtime".to_string()),
        };
        let mut env = build_environment_from_offer("env-1", "Remote Box", &offer).unwrap();
        env.as_object_mut()
            .unwrap()
            .insert("orcadMigratedAt".to_string(), json!("2026-12-04T00:00:00Z"));

        save_catalog_in_dir(&dir, &[env], &Map::new()).unwrap();

        // Main file must not leak sidecar fields.
        let main_text = std::fs::read_to_string(environments_file_path(&dir)).unwrap();
        assert!(!main_text.contains("orcadMigratedAt"));

        let (loaded, _) = load_catalog_in_dir(&dir).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0]["orcadMigratedAt"], "2026-12-04T00:00:00Z");

        let (_, by_name) = resolve_env_in_list(&loaded, "remote box").unwrap();
        let redacted = redact_environment(by_name);
        let ep = &redacted["endpoints"][0];
        assert!(ep.get("deviceToken").is_none());
        assert!(ep.get("publicKeyB64").is_none());
        assert!(redacted["hostKeyFingerprint"].as_str().unwrap().len() == 64);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_host_and_port_from_ws_urls() {
        assert_eq!(
            extract_host_port("wss://dev.example.com/ws"),
            Some(("dev.example.com".to_string(), 443))
        );
        assert_eq!(
            extract_host_port("ws://10.0.0.2:6768/rpc"),
            Some(("10.0.0.2".to_string(), 6768))
        );
        assert_eq!(
            extract_host_port("wss://[::1]:8443/ws"),
            Some(("::1".to_string(), 8443))
        );
        assert_eq!(extract_host_port("ftp://bad/url"), None);
    }
}
