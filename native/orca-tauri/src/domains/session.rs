use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;

fn read_optional_domain(app: &tauri::AppHandle, domain: &str) -> Result<Option<Value>, String> {
    match storage::read_profile_state_domain(app, domain) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.starts_with("missing profile state domain") => Ok(None),
        Err(error) => Err(error),
    }
}

fn session_get(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host_id = params
        .as_ref()
        .and_then(|value| value.get("hostId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());

    if host_id.is_none() || host_id == Some("local") {
        return Ok(read_optional_domain(ctx.app, "workspaceSession")?.unwrap_or_else(|| {
            serde_json::json!({})
        }));
    }

    let target = host_id.unwrap_or("local");
    let partitions = read_optional_domain(ctx.app, "workspaceSessionsByHostId")?;
    let entry = partitions
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(target))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    Ok(entry)
}

fn session_list_host_ids(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut ids = vec!["local".to_string()];
    if let Some(Value::Object(map)) = read_optional_domain(ctx.app, "workspaceSessionsByHostId")? {
        for key in map.keys() {
            if key != "local" {
                ids.push(key.clone());
            }
        }
    }
    to_host_value(ids)
}

pub const ROUTES: Routes = &[
    ("session.get", session_get),
    ("session.listHostIds", session_list_host_ids),
];
