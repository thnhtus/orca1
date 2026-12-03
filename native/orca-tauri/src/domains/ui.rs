use super::api::{to_host_value, Ctx, Routes};
use crate::{os_clipboard, storage};
use tauri::Emitter;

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

    let written = storage::read_profile_state_domain(ctx.app, "ui")?;
    let _ = ctx.window.emit("host:ui:stateChanged", &written);
    Ok(written)
}

fn ui_minimize(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ctx.window
        .minimize()
        .map_err(|error| format!("minimize window: {error}"))?;
    Ok(serde_json::Value::Null)
}

fn ui_maximize(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let maximized = ctx
        .window
        .is_maximized()
        .map_err(|error| format!("read window maximize state: {error}"))?;
    if maximized {
        ctx.window
            .unmaximize()
            .map_err(|error| format!("unmaximize window: {error}"))?;
    } else {
        ctx.window
            .maximize()
            .map_err(|error| format!("maximize window: {error}"))?;
    }
    Ok(serde_json::Value::Null)
}

fn ui_is_maximized(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let maximized = ctx
        .window
        .is_maximized()
        .map_err(|error| format!("read window maximize state: {error}"))?;
    to_host_value(maximized)
}

fn ui_is_window_active(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let active = ctx
        .window
        .is_focused()
        .map_err(|error| format!("read window focus state: {error}"))?;
    to_host_value(active)
}

fn ui_read_clipboard_text(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    to_host_value(os_clipboard::read_text()?)
}

fn ui_write_clipboard_text(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let text = params
        .as_ref()
        .and_then(|value| value.get("text"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "ui.writeClipboardText requires a text string".to_string())?;
    os_clipboard::write_text(text)?;
    Ok(serde_json::Value::Null)
}

pub const ROUTES: Routes = &[
    ("ui.get", ui_get),
    (
        "ui.getFeatureInteractionTelemetryBuckets",
        ui_get_feature_interaction_telemetry_buckets,
    ),
    ("ui.setDocument", ui_set_document),
    ("ui.minimize", ui_minimize),
    ("ui.maximize", ui_maximize),
    ("ui.isMaximized", ui_is_maximized),
    ("ui.isWindowActive", ui_is_window_active),
    ("ui.readClipboardText", ui_read_clipboard_text),
    ("ui.writeClipboardText", ui_write_clipboard_text),
];
