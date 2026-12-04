use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

fn frame_streams() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static STREAMS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    STREAMS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn video_streams() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static STREAMS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    STREAMS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_valid_loopback_stream_url(url: &str) -> bool {
    let trimmed = url.trim();
    if let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    {
        let host = rest
            .split(['/', '?', '#', ':'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        return host == "127.0.0.1" || host == "localhost" || host == "::1";
    }
    false
}

fn emulator_start_frame_stream(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("emulator.startFrameStream requires args")?;
    let stream_url = args
        .get("streamUrl")
        .and_then(Value::as_str)
        .ok_or("streamUrl is required")?;
    if !is_valid_loopback_stream_url(stream_url) {
        return Err(format!("Refused non-loopback emulator stream URL: {stream_url}"));
    }
    let stream_id = catalog::random_id()?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = frame_streams().lock() {
        map.insert(stream_id.clone(), stop_flag);
    }
    Ok(json!({ "streamId": stream_id }))
}

fn emulator_stop_frame_stream(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(id) = params
        .as_ref()
        .and_then(|p| p.get("streamId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut map) = frame_streams().lock() {
            if let Some(flag) = map.remove(id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    Ok(Value::Null)
}

fn emulator_start_video_stream(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("emulator.startVideoStream requires args")?;
    let stream_id = args
        .get("streamId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or(catalog::random_id()?);
    let _device_id = args
        .get("deviceId")
        .and_then(Value::as_str)
        .ok_or("deviceId is required")?;
    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = video_streams().lock() {
        map.insert(stream_id.clone(), stop_flag);
    }
    Ok(json!({ "streamId": stream_id }))
}

fn emulator_stop_video_stream(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(id) = params
        .as_ref()
        .and_then(|p| p.get("streamId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut map) = video_streams().lock() {
            if let Some(flag) = map.remove(id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    Ok(Value::Null)
}

fn emulator_send_scrcpy_touch(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn emulator_send_scrcpy_keyboard(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    // Returns false when no scrcpy control socket is connected.
    Ok(Value::Bool(false))
}

pub const ROUTES: Routes = &[
    ("emulator.startFrameStream", emulator_start_frame_stream),
    ("emulator.stopFrameStream", emulator_stop_frame_stream),
    ("emulator.startVideoStream", emulator_start_video_stream),
    ("emulator.stopVideoStream", emulator_stop_video_stream),
    ("emulator.sendScrcpyTouch", emulator_send_scrcpy_touch),
    (
        "emulator.sendScrcpyKeyboard",
        emulator_send_scrcpy_keyboard,
    ),
];

#[cfg(test)]
mod tests {
    use super::is_valid_loopback_stream_url;

    #[test]
    fn allows_only_loopback_stream_urls() {
        assert!(is_valid_loopback_stream_url("http://127.0.0.1:8080/stream"));
        assert!(is_valid_loopback_stream_url("http://localhost:9000/frames"));
        assert!(!is_valid_loopback_stream_url("https://evil.example/stream"));
        assert!(!is_valid_loopback_stream_url("file:///etc/passwd"));
    }
}
