use super::api::{to_host_value, Ctx, Routes};
use crate::{os_clipboard, storage};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Emitter, Manager};

static ALLOW_WINDOW_CLOSE: AtomicBool = AtomicBool::new(false);

pub fn take_allow_window_close() -> bool {
    ALLOW_WINDOW_CLOSE.swap(false, Ordering::SeqCst)
}

pub fn zoom_level_to_factor(level: f64) -> Result<f64, String> {
    if !level.is_finite() {
        return Err("ui.setZoomLevel requires a finite number".to_string());
    }
    let clamped = level.clamp(-5.0, 5.0);
    Ok(1.2_f64.powf(clamped))
}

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

fn ui_request_close(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let _ = ctx.window.emit(
        "host:ui:windowCloseRequested",
        serde_json::json!({ "isQuitting": false }),
    );
    Ok(serde_json::Value::Null)
}

fn ui_confirm_window_close(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ALLOW_WINDOW_CLOSE.store(true, Ordering::SeqCst);
    ctx.window
        .close()
        .map_err(|error| format!("close window: {error}"))?;
    Ok(serde_json::Value::Null)
}

fn ui_cancel_window_close(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ALLOW_WINDOW_CLOSE.store(false, Ordering::SeqCst);
    Ok(serde_json::Value::Null)
}

fn ui_notify_window_revealed(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::Value::Null)
}

fn ui_set_zoom_level(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let level = params
        .as_ref()
        .and_then(|value| value.get("level"))
        .and_then(serde_json::Value::as_f64)
        .ok_or_else(|| "ui.setZoomLevel requires a finite number".to_string())?;
    let factor = zoom_level_to_factor(level)?;
    let webview = ctx
        .app
        .get_webview_window(ctx.window.label())
        .ok_or_else(|| "window webview not found".to_string())?;
    webview
        .set_zoom(factor)
        .map_err(|error| format!("set zoom level: {error}"))?;
    Ok(serde_json::Value::Null)
}

fn ui_write_secret_clipboard_text(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let text = params
        .as_ref()
        .and_then(|value| value.get("text"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "ui.writeSecretClipboardText requires a text string".to_string())?;
    os_clipboard::write_text(text)?;
    let secret = text.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(60));
        if os_clipboard::read_text().ok().as_deref() == Some(secret.as_str()) {
            let _ = os_clipboard::write_text("");
        }
    });
    Ok(serde_json::json!({ "clearsLater": true }))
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
    ("ui.requestClose", ui_request_close),
    ("ui.confirmWindowClose", ui_confirm_window_close),
    ("ui.cancelWindowClose", ui_cancel_window_close),
    ("ui.notifyWindowRevealed", ui_notify_window_revealed),
    ("ui.setZoomLevel", ui_set_zoom_level),
    (
        "ui.writeSecretClipboardText",
        ui_write_secret_clipboard_text,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_zoom_level_and_rejects_non_finite() {
        assert!((zoom_level_to_factor(0.0).unwrap() - 1.0).abs() < f64::EPSILON);
        assert!((zoom_level_to_factor(-10.0).unwrap() - 1.2_f64.powf(-5.0)).abs() < 1e-12);
        assert!((zoom_level_to_factor(10.0).unwrap() - 1.2_f64.powf(5.0)).abs() < 1e-12);
        assert!(zoom_level_to_factor(f64::NAN).is_err());
        assert!(zoom_level_to_factor(f64::INFINITY).is_err());
    }
}
