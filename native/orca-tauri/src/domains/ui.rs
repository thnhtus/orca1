use super::api::{to_host_value, Ctx, Routes};
use tauri::Emitter;
use crate::storage;

fn ui_get(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    match storage::read_profile_state_domain(ctx.app, "ui") {
        Ok(stored) => Ok(stored),
        // A fresh profile has no ui row yet; the renderer merges defaults over the partial.
        Err(error) if error.starts_with("missing profile state domain") => Ok(serde_json::json!({})),
        Err(error) => Err(error),
    }
}

/// Electron keeps this in the same profile state file but as its own row; a profile written
/// before the field existed has no row at all, which the renderer reads as "nothing reported".
fn ui_get_feature_interaction_telemetry_buckets(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    match storage::read_profile_state_domain(ctx.app, "featureInteractionTelemetryBuckets") {
        Ok(stored) => Ok(stored),
        Err(error) if error.starts_with("missing profile state domain") => Ok(serde_json::json!({})),
        Err(error) => Err(error),
    }
}

/// One write for both rows: Electron saves them in the same `scheduleSave` batch, and a
/// half-applied batch would let the telemetry buckets claim a count the profile never took.
fn ui_set_document(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let params = params.ok_or_else(|| "ui.setDocument requires params".to_string())?;
    let document = params
        .get("ui")
        .ok_or_else(|| "ui.setDocument requires a ui document".to_string())?;
    if !document.is_object() {
        return Err("ui.setDocument requires a ui document object".to_string());
    }
    let buckets = params.get("featureInteractionTelemetryBuckets");
    if let Some(buckets) = buckets {
        if !buckets.is_object() {
            return Err(
                "ui.setDocument requires featureInteractionTelemetryBuckets to be an object"
                    .to_string(),
            );
        }
    }

    storage::write_profile_state_domain(ctx.app, "ui", document, None)?;
    if let Some(buckets) = buckets {
        storage::write_profile_state_domain(
            ctx.app,
            "featureInteractionTelemetryBuckets",
            buckets,
            None,
        )?;
    }

    let written = storage::read_profile_state_domain(ctx.app, "ui");
    let _ = ctx.window.emit("host:ui:stateChanged", &written);
    to_host_value(written)
}

pub const ROUTES: Routes = &[
    ("ui.get", ui_get),
    (
        "ui.getFeatureInteractionTelemetryBuckets",
        ui_get_feature_interaction_telemetry_buckets,
    ),
    ("ui.setDocument", ui_set_document),
];
