use super::api::{to_host_value, Ctx, Routes};
use crate::{os_clipboard, os_dialogs, storage};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::{Emitter, Manager};

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 18 * 1024 * 1024;
const MAX_CLIPBOARD_TEXT_BYTES: usize = 16 * 1024 * 1024;
const MAX_STORED_REPLIES: usize = 256;

static ALLOW_WINDOW_CLOSE: AtomicBool = AtomicBool::new(false);
static BROWSER_TAB_REQUESTS_READY: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct UiFocusState {
    markdown_editor_focused: bool,
    terminal_input_focused: bool,
    floating_panel_focused: bool,
    floating_terminal_focused: bool,
    shortcut_recorder_focused: bool,
    rich_markdown_target: Option<Value>,
    plain_text_target_marked: bool,
    traffic_light_zoom_factor: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShareKind {
    Skill,
}

#[derive(Default)]
struct PendingUiQueue {
    open_settings: bool,
    quit_and_stop_all_sessions: bool,
    skill_share: Option<String>,
    // Same 3s repeat window / burst cap as `PendingDeepLinkState` in the Electron main process.
    recent_shares: Vec<(ShareKind, String, std::time::Instant)>,
    bot_link: Option<Value>,
    plugin_install_link: Option<String>,
    markdown_file_opens: Vec<String>,
}

#[derive(Default)]
struct ReplyStore {
    order: VecDeque<String>,
    entries: HashMap<String, Value>,
}

static FOCUS_STATE: OnceLock<Mutex<UiFocusState>> = OnceLock::new();
static PENDING_QUEUE: OnceLock<Mutex<PendingUiQueue>> = OnceLock::new();
static REPLY_STORE: OnceLock<Mutex<ReplyStore>> = OnceLock::new();

fn focus_state() -> &'static Mutex<UiFocusState> {
    FOCUS_STATE.get_or_init(|| Mutex::new(UiFocusState::default()))
}

fn pending_queue() -> &'static Mutex<PendingUiQueue> {
    PENDING_QUEUE.get_or_init(|| Mutex::new(PendingUiQueue::default()))
}

fn reply_store() -> &'static Mutex<ReplyStore> {
    REPLY_STORE.get_or_init(|| Mutex::new(ReplyStore::default()))
}

pub fn enqueue_pending_open_settings() {
    if let Ok(mut queue) = pending_queue().lock() {
        queue.open_settings = true;
    }
}

pub fn enqueue_recent_share(
    kind: ShareKind,
    share_id: String,
    repeat_window: std::time::Duration,
    burst_limit: usize,
) {
    let Ok(mut queue) = pending_queue().lock() else {
        return;
    };
    let now = std::time::Instant::now();
    queue
        .recent_shares
        .retain(|(_, _, at)| now.duration_since(*at) < repeat_window);
    if queue
        .recent_shares
        .iter()
        .any(|(seen_kind, seen_id, _)| *seen_kind == kind && *seen_id == share_id)
        || queue.recent_shares.len() >= burst_limit
    {
        return;
    }
    queue.recent_shares.push((kind, share_id.clone(), now));
    if kind == ShareKind::Skill {
        queue.skill_share = Some(share_id);
    }
}

#[cfg(test)]
pub fn take_pending_skill_share() -> Option<String> {
    pending_queue().lock().ok()?.skill_share.take()
}

pub fn enqueue_markdown_file_opens(paths: Vec<String>) {
    let Ok(mut queue) = pending_queue().lock() else {
        return;
    };
    for path in paths {
        if queue.markdown_file_opens.len() >= 32 {
            break;
        }
        if !queue.markdown_file_opens.contains(&path) {
            queue.markdown_file_opens.push(path);
        }
    }
}

pub fn take_markdown_file_opens() -> Vec<String> {
    pending_queue()
        .lock()
        .map(|mut queue| std::mem::take(&mut queue.markdown_file_opens))
        .unwrap_or_default()
}

/// Puts an undelivered batch back at the front, newest pull first, capped like Electron.
pub fn restore_markdown_file_opens(paths: Vec<String>) {
    let Ok(mut queue) = pending_queue().lock() else {
        return;
    };
    let mut merged = paths;
    merged.append(&mut queue.markdown_file_opens);
    merged.truncate(32);
    queue.markdown_file_opens = merged;
}

pub fn enqueue_bot_link(link: Value) {
    if let Ok(mut queue) = pending_queue().lock() {
        queue.bot_link = Some(link);
    }
}

pub fn enqueue_plugin_install_link(link: String) {
    if let Ok(mut queue) = pending_queue().lock() {
        queue.plugin_install_link = Some(link);
    }
}

pub fn enqueue_pending_quit_and_stop_all_sessions() {
    if let Ok(mut queue) = pending_queue().lock() {
        queue.quit_and_stop_all_sessions = true;
    }
}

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
    // Popouts share the renderer zoom; keep them in sync so a dashboard/space window opened from
    // a zoomed main does not render at a different scale. Missing windows are simply not open.
    for label in [
        crate::popout_windows::DASHBOARD_LABEL,
        crate::popout_windows::SPACE_LABEL,
    ] {
        if let Some(popout) = ctx.app.get_webview_window(label) {
            let _ = popout.set_zoom(factor);
        }
    }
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

fn ui_read_clipboard_link_html(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(os_clipboard::read_link_html()?)
}

fn ui_read_selection_clipboard_text(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    to_host_value(os_clipboard::read_selection_text()?)
}

fn ui_write_selection_clipboard_text(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let text = params
        .as_ref()
        .and_then(|v| v.get("text").or(Some(v)))
        .and_then(Value::as_str)
        .ok_or_else(|| "ui.writeSelectionClipboardText requires a text string".to_string())?;
    os_clipboard::write_selection_text(text)?;
    Ok(Value::Null)
}

fn ui_clipboard_has_image(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(os_clipboard::has_image()?))
}

fn ui_read_clipboard_image_thumbnail(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let Some(bytes) = os_clipboard::read_image_png()? else {
        return Ok(Value::Null);
    };
    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err("Clipboard image is too large".to_string());
    }
    let Some((width, height)) = os_clipboard::parse_png_dimensions(&bytes) else {
        return Ok(Value::Null);
    };
    let data_url = format!("data:image/png;base64,{}", os_dialogs::encode_base64(&bytes));
    Ok(json!({
        "width": width,
        "height": height,
        "dataUrl": data_url,
    }))
}

fn ui_save_clipboard_image_as_temp_file(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(conn) = params
        .as_ref()
        .and_then(|v| v.get("connectionId"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return Err(format!(
            "remote clipboard image upload for '{conn}' is not migrated yet"
        ));
    }

    let event_b64 = params
        .as_ref()
        .and_then(|v| v.get("eventImageBase64"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let bytes = if let Some(b64) = event_b64 {
        os_dialogs::decode_base64(b64)?
    } else {
        match os_clipboard::read_image_png()? {
            Some(bytes) => bytes,
            None => return Ok(Value::Null),
        }
    };

    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err("Clipboard image is too large".to_string());
    }

    let dir = storage::user_data_dir(ctx.app)?
        .join("pastes")
        .join("images");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create clipboard image directory {}: {error}", dir.display()))?;
    let file_path = dir.join(format!("{}.png", storage::random_uuid_v4()?));
    std::fs::write(&file_path, &bytes)
        .map_err(|error| format!("write clipboard image {}: {error}", file_path.display()))?;
    Ok(Value::String(file_path.to_string_lossy().to_string()))
}

fn ui_save_pasted_text_as_file(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let text = params
        .as_ref()
        .and_then(|v| v.get("text"))
        .and_then(Value::as_str)
        .ok_or_else(|| "ui.savePastedTextAsFile requires text".to_string())?;
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err("Clipboard text is too large to copy safely.".to_string());
    }
    let dir = storage::user_data_dir(ctx.app)?
        .join("pastes")
        .join("text");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create pasted text directory {}: {error}", dir.display()))?;
    let file_path = dir.join(format!("{}.txt", storage::random_uuid_v4()?));
    std::fs::write(&file_path, text.as_bytes())
        .map_err(|error| format!("write pasted text {}: {error}", file_path.display()))?;
    Ok(Value::String(file_path.to_string_lossy().to_string()))
}

fn ui_read_clipboard_file_paths(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(os_clipboard::read_file_paths()?)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn resolve_for_containment(path: &Path) -> PathBuf {
    let normalized = normalize_lexical(path);
    if let Ok(canon) = std::fs::canonicalize(&normalized) {
        return canon;
    }
    let mut current = normalized.as_path();
    let mut suffix = Vec::new();
    while let Some(name) = current.file_name() {
        suffix.push(name.to_os_string());
        match current.parent() {
            Some(parent) => {
                if let Ok(canon_parent) = std::fs::canonicalize(parent) {
                    let mut resolved = canon_parent;
                    for part in suffix.into_iter().rev() {
                        resolved.push(part);
                    }
                    return resolved;
                }
                current = parent;
            }
            None => break,
        }
    }
    normalized
}

fn classify_native_chat_paste_paths(pastes_dir: &Path, paths: &[String]) -> Vec<Value> {
    let base = resolve_for_containment(pastes_dir);
    paths
        .iter()
        .map(|raw| {
            let candidate = Path::new(raw);
            let kept = if candidate.is_absolute() {
                let resolved = resolve_for_containment(candidate);
                resolved.starts_with(&base) && resolved != base
            } else {
                false
            };
            let exists = kept && candidate.is_file();
            json!({
                "path": raw,
                "kept": kept,
                "exists": exists,
            })
        })
        .collect()
}

fn ui_restore_native_chat_pastes(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let paths: Vec<String> = params
        .as_ref()
        .and_then(|v| v.as_array().or_else(|| v.get("paths").and_then(Value::as_array)))
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let pastes_dir = storage::user_data_dir(ctx.app)?.join("pastes");
    Ok(Value::Array(classify_native_chat_paste_paths(
        &pastes_dir,
        &paths,
    )))
}

fn ui_write_clipboard_image(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let data_url = params
        .as_ref()
        .and_then(|v| v.as_str().or_else(|| v.get("dataUrl").and_then(Value::as_str)))
        .ok_or_else(|| "ui.writeClipboardImage requires a dataUrl".to_string())?;
    let b64 = data_url
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(|| "ui.writeClipboardImage requires a PNG data URL".to_string())?;
    let bytes = os_dialogs::decode_base64(b64)?;
    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err("Clipboard image is too large".to_string());
    }
    os_clipboard::write_image_png(&bytes)?;
    Ok(Value::Null)
}

fn ui_write_clipboard_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let (file_path, connection_id) = match params.as_ref() {
        Some(Value::String(path)) => (path.as_str(), None),
        Some(Value::Object(map)) => (
            map.get("filePath")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            map.get("connectionId").and_then(Value::as_str),
        ),
        _ => ("", None),
    };
    if connection_id.is_some_and(|c| !c.trim().is_empty()) {
        return Ok(json!({ "ok": false, "reason": "remote_unsupported" }));
    }
    if file_path.trim().is_empty() {
        return Ok(json!({ "ok": false, "reason": "invalid_path" }));
    }
    let path = Path::new(file_path);
    if !path.is_file() {
        return Ok(json!({ "ok": false, "reason": "not_found" }));
    }
    match os_clipboard::write_file_path(path) {
        Ok(()) => Ok(json!({ "ok": true })),
        Err(reason) => Ok(json!({ "ok": false, "reason": reason })),
    }
}

fn ui_perform_native_paste(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Some(webview) = ctx.app.get_webview_window(ctx.window.label()) {
        let _ = webview.eval("document.execCommand('paste')");
    }
    Ok(Value::Null)
}

fn ui_perform_native_selection_action(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let action = params
        .as_ref()
        .and_then(|v| v.as_str().or_else(|| v.get("action").and_then(Value::as_str)));
    if let Some(webview) = ctx.app.get_webview_window(ctx.window.label()) {
        match action {
            Some("copy") => {
                let _ = webview.eval("document.execCommand('copy')");
            }
            Some("select-all") => {
                let _ = webview.eval("document.execCommand('selectAll')");
            }
            _ => {}
        }
    }
    Ok(Value::Null)
}

#[cfg(target_os = "macos")]
fn position_macos_traffic_lights(window: &tauri::Window, zoom: f64) {
    use objc2::msg_send;
    let Ok(ns_window) = window.ns_window() else {
        return;
    };
    // NSWindowButton constants: close=0, miniaturize=1, zoom=2.
    const BUTTONS: [u64; 3] = [0, 1, 2];
    const TRAFFIC_LIGHT_X: f64 = 16.0;
    const TITLEBAR_CSS_CENTER: f64 = 18.0;
    const TRAFFIC_LIGHT_RADIUS: f64 = 6.0;
    let y = (TITLEBAR_CSS_CENTER * zoom - TRAFFIC_LIGHT_RADIUS).round();
    let scale = window.scale_factor().unwrap_or(1.0);
    let x = TRAFFIC_LIGHT_X * scale;
    let y_px = y * scale;
    unsafe {
        use objc2_app_kit::{NSWindow, NSView};
        use objc2_foundation::{NSPoint, NSRect};
        let ns_window = ns_window as *mut NSWindow;
        let content_view: *mut NSView = msg_send![ns_window, contentView];
        if content_view.is_null() {
            return;
        }
        let bounds: NSRect = msg_send![content_view, bounds];
        let titlebar_height = bounds.size.height - y_px;
        for kind in BUTTONS {
            let button: *mut NSView = msg_send![ns_window, standardWindowButton: kind];
            if button.is_null() {
                continue;
            }
            let _: () = msg_send![button, setFrameOrigin: NSPoint::new(x, titlebar_height)];
        }
    }
}

fn ui_sync_traffic_lights(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let factor = params
        .as_ref()
        .and_then(|v| v.as_f64().or_else(|| v.get("zoomFactor").and_then(Value::as_f64)))
        .filter(|v| v.is_finite() && *v > 0.0);
    if let Some(factor) = factor {
        if let Ok(mut state) = focus_state().lock() {
            state.traffic_light_zoom_factor = factor;
        }
    }
    // macOS only: position the native close/minimize/zoom buttons to match the custom titlebar.
    // Tauri 2.12 only exposes traffic_light_position at window build time, not on the runtime
    // dispatcher, so set the NSWindowButton positions through AppKit. Mirrors TRAFFIC_LIGHT_X /
    // TITLEBAR_CSS_CENTER / TRAFFIC_LIGHT_RADIUS in main-window-visual-lifecycle.ts.
    #[cfg(target_os = "macos")]
    {
        position_macos_traffic_lights(ctx.window, factor.unwrap_or_else(|| {
            focus_state()
                .lock()
                .map(|state| state.traffic_light_zoom_factor)
                .unwrap_or(1.0)
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (ctx, factor);
    Ok(Value::Null)
}

fn ui_set_markdown_editor_focused(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let focused = params
        .as_ref()
        .and_then(|v| v.as_bool().or_else(|| v.get("focused").and_then(Value::as_bool)))
        .unwrap_or(false);
    if let Ok(mut state) = focus_state().lock() {
        state.markdown_editor_focused = focused;
    }
    Ok(Value::Null)
}

fn ui_set_rich_markdown_context_menu_target(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(mut state) = focus_state().lock() {
        state.rich_markdown_target = params.filter(|v| !v.is_null());
        state.plain_text_target_marked = false;
    }
    Ok(Value::Null)
}

fn ui_mark_plain_text_context_menu_target(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(mut state) = focus_state().lock() {
        state.plain_text_target_marked = true;
        state.rich_markdown_target = None;
    }
    Ok(Value::Null)
}

fn ui_set_terminal_input_focused(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let focused = params
        .as_ref()
        .and_then(|v| v.as_bool().or_else(|| v.get("focused").and_then(Value::as_bool)))
        .unwrap_or(false);
    if let Ok(mut state) = focus_state().lock() {
        state.terminal_input_focused = focused;
    }
    Ok(Value::Null)
}

fn ui_set_floating_focus(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(obj) = params.as_ref().and_then(Value::as_object) {
        if let Ok(mut state) = focus_state().lock() {
            state.floating_panel_focused = obj
                .get("panelFocused")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            state.floating_terminal_focused = obj
                .get("terminalFocused")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
    }
    Ok(Value::Null)
}

fn ui_set_shortcut_recorder_focused(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let focused = params
        .as_ref()
        .and_then(|v| v.as_bool().or_else(|| v.get("focused").and_then(Value::as_bool)))
        .unwrap_or(false);
    if let Ok(mut state) = focus_state().lock() {
        state.shortcut_recorder_focused = focused;
    }
    Ok(Value::Null)
}

fn ui_popup_menu(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let _ = ctx.window.emit("host:ui:popupMenu", Value::Null);
    Ok(Value::Null)
}

fn consume_open_settings_flag(queue: &mut PendingUiQueue) -> bool {
    std::mem::replace(&mut queue.open_settings, false)
}

fn consume_quit_all_flag(queue: &mut PendingUiQueue) -> bool {
    std::mem::replace(&mut queue.quit_and_stop_all_sessions, false)
}

fn ui_consume_pending_open_settings(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut queue = pending_queue()
        .lock()
        .map_err(|_| "pending queue lock poisoned".to_string())?;
    Ok(Value::Bool(consume_open_settings_flag(&mut queue)))
}

fn ui_consume_pending_quit_and_stop_all_sessions(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let mut queue = pending_queue()
        .lock()
        .map_err(|_| "pending queue lock poisoned".to_string())?;
    Ok(Value::Bool(consume_quit_all_flag(&mut queue)))
}

fn ui_quit_after_stopping_all_sessions(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    ctx.app.exit(0);
    Ok(Value::Bool(true))
}

fn ui_consume_pending_skill_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut queue = pending_queue()
        .lock()
        .map_err(|_| "pending queue lock poisoned".to_string())?;
    Ok(match queue.skill_share.take() {
        Some(share_id) => Value::String(share_id),
        None => Value::Null,
    })
}

fn ui_consume_pending_bot_link(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut queue = pending_queue()
        .lock()
        .map_err(|_| "pending queue lock poisoned".to_string())?;
    Ok(queue.bot_link.take().unwrap_or(Value::Null))
}

fn ui_consume_pending_plugin_install_link(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let mut queue = pending_queue()
        .lock()
        .map_err(|_| "pending queue lock poisoned".to_string())?;
    Ok(match queue.plugin_install_link.take() {
        Some(link) => Value::String(link),
        None => Value::Null,
    })
}

fn ui_consume_pending_markdown_file_opens(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    Ok(crate::deep_links::take_opened_documents(&user_data))
}

fn ui_browser_tab_requests_ready(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    BROWSER_TAB_REQUESTS_READY.store(true, Ordering::SeqCst);
    Ok(Value::Null)
}

fn record_reply(kind: &str, params: Option<Value>) {
    let Some(payload) = params else {
        return;
    };
    let req_id = payload
        .get("requestId")
        .or_else(|| payload.get("tabId"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    let key = format!("{kind}:{req_id}");
    if let Ok(mut store) = reply_store().lock() {
        if !store.entries.contains_key(&key) {
            if store.order.len() >= MAX_STORED_REPLIES {
                if let Some(evicted) = store.order.pop_front() {
                    store.entries.remove(&evicted);
                }
            }
            store.order.push_back(key.clone());
        }
        store.entries.insert(key, payload);
    }
}

fn ui_reply_tab_create(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("tabCreate", params);
    Ok(Value::Null)
}

fn ui_reply_remote_cli_browser_scope(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    record_reply("remoteCliBrowserScope", params);
    Ok(Value::Null)
}

fn ui_reply_tab_set_profile(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("tabSetProfile", params);
    Ok(Value::Null)
}

fn ui_reply_tab_close(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("tabClose", params);
    Ok(Value::Null)
}

fn ui_reply_terminal_create(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("terminalCreate", params);
    Ok(Value::Null)
}

fn ui_reply_agent_launch_tab_publish(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    record_reply("agentLaunchTabPublish", params);
    Ok(Value::Null)
}

fn ui_reply_terminal_pane_reveal(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("terminalPaneReveal", params);
    Ok(Value::Null)
}

fn ui_reply_agent_pane_activity(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("agentPaneActivity", params);
    Ok(Value::Null)
}

fn ui_respond_session_tab_close(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("sessionTabClose", params);
    Ok(Value::Null)
}

fn ui_reply_terminal_pane_move_to_new_tab(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    record_reply("terminalPaneMoveToNewTab", params);
    Ok(Value::Null)
}

fn ui_respond_terminal_tab_close(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("terminalTabClose", params);
    Ok(Value::Null)
}

fn ui_respond_project_move_pause(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("projectMovePause", params);
    Ok(Value::Null)
}

fn ui_reply_sleeping_agent_wake(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    record_reply("sleepingAgentWake", params);
    Ok(Value::Null)
}

fn ui_notify_sleeping_mail_availability(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    record_reply("sleepingMailAvailability", params);
    Ok(Value::Null)
}

fn ui_request_sleeping_mail_snapshot(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let _ = ctx
        .window
        .emit("host:ui:sleepingMailChanged", json!({ "worktreeIds": [] }));
    Ok(Value::Null)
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
    ("ui.readClipboardLinkHtml", ui_read_clipboard_link_html),
    (
        "ui.readSelectionClipboardText",
        ui_read_selection_clipboard_text,
    ),
    (
        "ui.writeSelectionClipboardText",
        ui_write_selection_clipboard_text,
    ),
    ("ui.clipboardHasImage", ui_clipboard_has_image),
    (
        "ui.readClipboardImageThumbnail",
        ui_read_clipboard_image_thumbnail,
    ),
    (
        "ui.saveClipboardImageAsTempFile",
        ui_save_clipboard_image_as_temp_file,
    ),
    ("ui.savePastedTextAsFile", ui_save_pasted_text_as_file),
    ("ui.readClipboardFilePaths", ui_read_clipboard_file_paths),
    ("ui.restoreNativeChatPastes", ui_restore_native_chat_pastes),
    ("ui.writeClipboardImage", ui_write_clipboard_image),
    ("ui.writeClipboardFile", ui_write_clipboard_file),
    ("ui.performNativePaste", ui_perform_native_paste),
    (
        "ui.performNativeSelectionAction",
        ui_perform_native_selection_action,
    ),
    ("ui.syncTrafficLights", ui_sync_traffic_lights),
    (
        "ui.setMarkdownEditorFocused",
        ui_set_markdown_editor_focused,
    ),
    (
        "ui.setRichMarkdownContextMenuTarget",
        ui_set_rich_markdown_context_menu_target,
    ),
    (
        "ui.markPlainTextContextMenuTarget",
        ui_mark_plain_text_context_menu_target,
    ),
    ("ui.setTerminalInputFocused", ui_set_terminal_input_focused),
    ("ui.setFloatingFocus", ui_set_floating_focus),
    (
        "ui.setShortcutRecorderFocused",
        ui_set_shortcut_recorder_focused,
    ),
    ("ui.popupMenu", ui_popup_menu),
    (
        "ui.consumePendingOpenSettings",
        ui_consume_pending_open_settings,
    ),
    (
        "ui.consumePendingQuitAndStopAllSessions",
        ui_consume_pending_quit_and_stop_all_sessions,
    ),
    (
        "ui.quitAfterStoppingAllSessions",
        ui_quit_after_stopping_all_sessions,
    ),
    ("ui.consumePendingSkillShare", ui_consume_pending_skill_share),
    ("ui.consumePendingBotLink", ui_consume_pending_bot_link),
    (
        "ui.consumePendingPluginInstallLink",
        ui_consume_pending_plugin_install_link,
    ),
    (
        "ui.consumePendingMarkdownFileOpens",
        ui_consume_pending_markdown_file_opens,
    ),
    ("ui.browserTabRequestsReady", ui_browser_tab_requests_ready),
    ("ui.replyTabCreate", ui_reply_tab_create),
    (
        "ui.replyRemoteCliBrowserScope",
        ui_reply_remote_cli_browser_scope,
    ),
    ("ui.replyTabSetProfile", ui_reply_tab_set_profile),
    ("ui.replyTabClose", ui_reply_tab_close),
    ("ui.replyTerminalCreate", ui_reply_terminal_create),
    (
        "ui.replyAgentLaunchTabPublish",
        ui_reply_agent_launch_tab_publish,
    ),
    ("ui.replyTerminalPaneReveal", ui_reply_terminal_pane_reveal),
    ("ui.replyAgentPaneActivity", ui_reply_agent_pane_activity),
    ("ui.respondSessionTabClose", ui_respond_session_tab_close),
    (
        "ui.replyTerminalPaneMoveToNewTab",
        ui_reply_terminal_pane_move_to_new_tab,
    ),
    ("ui.respondTerminalTabClose", ui_respond_terminal_tab_close),
    ("ui.respondProjectMovePause", ui_respond_project_move_pause),
    ("ui.replySleepingAgentWake", ui_reply_sleeping_agent_wake),
    (
        "ui.notifySleepingMailAvailability",
        ui_notify_sleeping_mail_availability,
    ),
    (
        "ui.requestSleepingMailSnapshot",
        ui_request_sleeping_mail_snapshot,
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

    #[test]
    fn restores_only_paste_paths_strictly_inside_pastes_dir() {
        let root = std::env::temp_dir().join(format!(
            "orca_ui_pastes_{}",
            storage::random_uuid_v4().unwrap()
        ));
        let pastes_dir = root.join("pastes");
        let images_dir = pastes_dir.join("images");
        std::fs::create_dir_all(&images_dir).unwrap();
        let valid_file = images_dir.join("shot.png");
        std::fs::write(&valid_file, b"png").unwrap();
        let outside_file = root.join("secret.txt");
        std::fs::write(&outside_file, b"secret").unwrap();
        let traversal = images_dir.join("..").join("..").join("secret.txt");

        let results = classify_native_chat_paste_paths(
            &pastes_dir,
            &[
                valid_file.to_string_lossy().to_string(),
                images_dir.join("missing.png").to_string_lossy().to_string(),
                outside_file.to_string_lossy().to_string(),
                traversal.to_string_lossy().to_string(),
                "relative.png".to_string(),
            ],
        );

        assert_eq!(results[0]["kept"], true);
        assert_eq!(results[0]["exists"], true);
        assert_eq!(results[1]["kept"], true);
        assert_eq!(results[1]["exists"], false);
        assert_eq!(results[2]["kept"], false);
        assert_eq!(results[2]["exists"], false);
        assert_eq!(results[3]["kept"], false);
        assert_eq!(results[3]["exists"], false);
        assert_eq!(results[4]["kept"], false);
        assert_eq!(results[4]["exists"], false);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_queues_consume_exactly_once() {
        let mut queue = PendingUiQueue {
            open_settings: true,
            quit_and_stop_all_sessions: true,
            ..Default::default()
        };
        assert!(consume_open_settings_flag(&mut queue));
        assert!(!consume_open_settings_flag(&mut queue));
        assert!(consume_quit_all_flag(&mut queue));
        assert!(!consume_quit_all_flag(&mut queue));
    }
}
