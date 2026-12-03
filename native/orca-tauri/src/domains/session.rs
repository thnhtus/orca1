use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::sync::Mutex;

static SESSION_WRITE_LOCK: Mutex<()> = Mutex::new(());

fn normalize_host_id(raw: Option<&str>) -> &str {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("local")
}

fn session_get(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host_id = normalize_host_id(
        params
            .as_ref()
            .and_then(|value| value.get("hostId"))
            .and_then(Value::as_str),
    );

    if host_id == "local" {
        return Ok(
            storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
                .unwrap_or_else(|| serde_json::json!({})),
        );
    }

    let partitions =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?;
    let entry = partitions
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(host_id))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    Ok(entry)
}

fn session_list_host_ids(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut ids = vec!["local".to_string()];
    if let Some(Value::Object(map)) =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
    {
        for key in map.keys() {
            if key != "local" {
                ids.push(key.clone());
            }
        }
    }
    to_host_value(ids)
}

fn write_partition(
    app: &tauri::AppHandle,
    host_id: &str,
    next_state: &Value,
) -> Result<(), String> {
    if host_id == "local" {
        storage::write_profile_state_domain(app, "workspaceSession", next_state, None)?;
        return Ok(());
    }
    let mut map = match storage::read_optional_profile_state_domain(app, "workspaceSessionsByHostId")?
    {
        Some(Value::Object(existing)) => existing,
        _ => serde_json::Map::new(),
    };
    map.insert(host_id.to_string(), next_state.clone());
    storage::write_profile_state_domain(app, "workspaceSessionsByHostId", &Value::Object(map), None)?;
    Ok(())
}

fn session_set(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.set requires params".to_string())?;
    let state = params
        .get("state")
        .ok_or_else(|| "session.set requires state".to_string())?;
    if !state.is_object() {
        return Err("session.set requires a state object".to_string());
    }
    let host_id = normalize_host_id(params.get("hostId").and_then(Value::as_str));
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;
    write_partition(ctx.app, host_id, state)?;
    Ok(serde_json::json!({ "status": "applied" }))
}

fn session_patch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.patch requires params".to_string())?;
    let Some(patch) = params.get("patch").and_then(Value::as_object) else {
        return Err("session.patch requires a patch object".to_string());
    };
    let host_id = normalize_host_id(params.get("hostId").and_then(Value::as_str));
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;

    let current = if host_id == "local" {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
    } else {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
            .and_then(|value| value.get(host_id).cloned())
    };
    let mut merged = match current {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    for (key, value) in patch {
        merged.insert(key.clone(), value.clone());
    }
    write_partition(ctx.app, host_id, &Value::Object(merged))?;
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("session.get", session_get),
    ("session.listHostIds", session_list_host_ids),
    ("session.set", session_set),
    ("session.patch", session_patch),
];
