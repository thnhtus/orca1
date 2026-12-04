use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};

const VALID_STORE_IDS: &[&str] = &[
    "quick-open-history",
    "file-view-preferences",
    "notebook-environments",
];

fn wsl_drive_unc_convert(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "outcome": "refused",
        "blockers": [],
    }))
}

fn wsl_drive_unc_list_pending(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match storage::read_optional_profile_state_domain(ctx.app, "wslDriveUncPendingRewrites")? {
        Some(Value::Array(arr)) => Ok(Value::Array(arr)),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn wsl_drive_unc_record_rewritten(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(map) = params.as_ref().and_then(Value::as_object) else {
        return Ok(json!({ "recorded": false, "reason": "failed" }));
    };
    let migration_id = map
        .get("migrationId")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let store_id = map
        .get("storeId")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !VALID_STORE_IDS.contains(&store_id) {
        return Ok(json!({ "recorded": false, "reason": "unknown-store" }));
    }
    if migration_id.is_empty() {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    }

    let Some(Value::Array(mut rows)) =
        storage::read_optional_profile_state_domain(ctx.app, "wslDriveUncPendingRewrites")?
    else {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    };

    let mut matched = false;
    for row in &mut rows {
        if row.get("migrationId").and_then(Value::as_str) != Some(migration_id) {
            continue;
        }
        if let Some(arr) = row.get_mut("storeIds").and_then(Value::as_array_mut) {
            let before = arr.len();
            arr.retain(|entry| entry.as_str() != Some(store_id));
            if arr.len() != before {
                matched = true;
            }
        }
    }
    if !matched {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    }

    storage::write_profile_state_domain(
        ctx.app,
        "wslDriveUncPendingRewrites",
        &Value::Array(rows),
        None,
    )?;
    Ok(json!({ "recorded": true }))
}

pub const ROUTES: Routes = &[
    ("wslDriveUnc.convert", wsl_drive_unc_convert),
    (
        "wslDriveUnc.listPendingRendererRewrites",
        wsl_drive_unc_list_pending,
    ),
    ("wslDriveUnc.recordStoreRewritten", wsl_drive_unc_record_rewritten),
];
