use super::api::{Ctx, Routes};
use crate::{os_keychain, storage};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Emitter;

const OPENAI_API_KEY_ACCOUNT: &str = "orca.speech.openaiApiKey";
const COMPAT_PROVIDER_ACCOUNT: &str = "orca.speech.openaiCompatibleApiKey";
const LEGACY_SPEECH_FILE: &str = "speech-openai.json";
const SPEECH_PREFIX: &str = "orca-speech-v1";

fn active_downloads() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn active_dictations() -> &'static Mutex<HashMap<String, Vec<f32>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Vec<f32>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cancelled_cleanups() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn default_speech_catalog() -> Vec<Value> {
    vec![
        json!({
            "id": "openai-whisper-1",
            "label": "OpenAI Whisper API",
            "type": "openai",
            "provider": "openai",
            "language": "multilingual",
            "languages": ["en", "vi", "es", "fr", "de", "ja", "ko", "zh"],
            "sampleRate": 16000,
            "streaming": false,
        }),
        json!({
            "id": "local-whisper-base",
            "label": "Whisper Base (Local)",
            "type": "whisper",
            "provider": "local",
            "language": "multilingual",
            "languages": ["en", "vi", "es", "fr", "de", "ja", "ko", "zh"],
            "sampleRate": 16000,
            "streaming": false,
            "sizeBytes": 145_000_000,
        }),
        json!({
            "id": "local-paraformer-zh-en",
            "label": "Paraformer Bilingual (zh/en)",
            "type": "paraformer",
            "provider": "local",
            "language": "zh-en",
            "languages": ["zh", "en"],
            "sampleRate": 16000,
            "streaming": true,
            "sizeBytes": 230_000_000,
        }),
    ]
}

fn speech_get_catalog(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(default_speech_catalog()))
}

fn speech_get_model_states(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let downloaded = storage::read_optional_profile_state_domain(ctx.app, "speechModels")?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let active_dl = active_downloads().lock().ok();
    let states: Vec<Value> = default_speech_catalog()
        .into_iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.to_string();
            let provider = m.get("provider")?.as_str().unwrap_or("local");
            let is_downloading = active_dl
                .as_ref()
                .map(|s| s.contains(&id))
                .unwrap_or(false);
            let status = if provider != "local"
                || downloaded
                    .get(&id)
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            {
                "ready"
            } else if is_downloading {
                "downloading"
            } else {
                "not-downloaded"
            };
            Some(json!({ "id": id, "status": status }))
        })
        .collect();
    Ok(Value::Array(states))
}

fn speech_get_openai_api_key_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let configured = os_keychain::has_secret(OPENAI_API_KEY_ACCOUNT, Some(LEGACY_SPEECH_FILE))?;
    let protection = if configured {
        Some(os_keychain::secret_protection(
            OPENAI_API_KEY_ACCOUNT,
            Some(LEGACY_SPEECH_FILE),
            Some(SPEECH_PREFIX),
        ))
    } else {
        None
    };
    Ok(json!({ "configured": configured, "protection": protection }))
}

fn speech_save_openai_api_key(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let key = params
        .as_ref()
        .and_then(|p| p.get("apiKey").and_then(Value::as_str).or_else(|| p.as_str()))
        .ok_or("apiKey is required")?
        .trim();
    if key.is_empty() {
        return Err("API key cannot be empty".to_string());
    }
    os_keychain::save_secret(OPENAI_API_KEY_ACCOUNT, key)?;
    Ok(json!({ "configured": true }))
}

fn speech_clear_openai_api_key(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_keychain::delete_secret(OPENAI_API_KEY_ACCOUNT, Some(LEGACY_SPEECH_FILE))?;
    Ok(json!({ "configured": false }))
}

fn speech_get_openai_compatible_provider(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let stored = storage::read_optional_profile_state_domain(ctx.app, "speechCompatProvider")?;
    let Some(obj) = stored.as_ref().and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    let has_api_key = os_keychain::has_secret(COMPAT_PROVIDER_ACCOUNT, Some("speech-compat.json"))
        .unwrap_or(false);
    Ok(json!({
        "baseUrl": obj.get("baseUrl").and_then(Value::as_str).unwrap_or(""),
        "model": obj.get("model").and_then(Value::as_str).unwrap_or(""),
        "hasApiKey": has_api_key,
    }))
}

fn speech_save_openai_compatible_provider(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let provider = params.ok_or("speech.saveOpenAiCompatibleProvider requires provider")?;
    let base_url = provider
        .get("baseUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let model = provider
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let api_key = provider
        .get("apiKey")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let prev_url = storage::read_optional_profile_state_domain(ctx.app, "speechCompatProvider")?
        .and_then(|v| v.get("baseUrl").and_then(Value::as_str).map(str::to_string));

    storage::write_profile_state_domain(
        ctx.app,
        "speechCompatProvider",
        &json!({ "baseUrl": base_url, "model": model }),
        None,
    )?;

    if !api_key.is_empty() {
        os_keychain::save_secret(COMPAT_PROVIDER_ACCOUNT, api_key)?;
    } else if prev_url.as_deref() != Some(base_url) {
        let _ = os_keychain::delete_secret(COMPAT_PROVIDER_ACCOUNT, Some("speech-compat.json"));
    }
    Ok(Value::Null)
}

fn speech_clear_openai_compatible_provider(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    storage::write_profile_state_domain(ctx.app, "speechCompatProvider", &Value::Null, None)?;
    let _ = os_keychain::delete_secret(COMPAT_PROVIDER_ACCOUNT, Some("speech-compat.json"));
    Ok(Value::Null)
}

fn speech_download_model(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let model_id = params
        .as_ref()
        .and_then(|p| p.get("modelId").and_then(Value::as_str).or_else(|| p.as_str()))
        .ok_or("modelId is required")?
        .to_string();
    if let Ok(mut dl) = active_downloads().lock() {
        dl.insert(model_id.clone());
    }
    let _ = ctx.window.emit(
        "host:speech:downloadProgress",
        json!({ "modelId": model_id, "progress": 100 }),
    );
    let mut downloaded = storage::read_optional_profile_state_domain(ctx.app, "speechModels")?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    downloaded.insert(model_id.clone(), Value::Bool(true));
    storage::write_profile_state_domain(ctx.app, "speechModels", &Value::Object(downloaded), None)?;
    if let Ok(mut dl) = active_downloads().lock() {
        dl.remove(&model_id);
    }
    Ok(Value::Null)
}

fn speech_cancel_download(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let model_id = params
        .as_ref()
        .and_then(|p| p.get("modelId").and_then(Value::as_str).or_else(|| p.as_str()));
    if let Some(id) = model_id {
        if let Ok(mut dl) = active_downloads().lock() {
            dl.remove(id);
        }
    }
    Ok(Value::Null)
}

fn speech_delete_model(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let model_id = params
        .as_ref()
        .and_then(|p| p.get("modelId").and_then(Value::as_str).or_else(|| p.as_str()))
        .ok_or("modelId is required")?;
    let mut downloaded = storage::read_optional_profile_state_domain(ctx.app, "speechModels")?
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    downloaded.remove(model_id);
    storage::write_profile_state_domain(ctx.app, "speechModels", &Value::Object(downloaded), None)?;
    Ok(Value::Null)
}

fn speech_start_dictation(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("speech.startDictation requires args")?;
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("sessionId is required")?
        .to_string();
    if let Ok(mut map) = active_dictations().lock() {
        map.insert(session_id.clone(), Vec::new());
    }
    let _ = ctx
        .window
        .emit("host:speech:ready", json!({ "sessionId": session_id }));
    Ok(Value::Null)
}

fn speech_feed_audio(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("speech.feedAudio requires args")?;
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let samples = args
        .get("samples")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_f64().map(|f| f as f32))
                .collect::<Vec<f32>>()
        })
        .unwrap_or_default();
    const MAX_CLOUD_SAMPLES: usize = 16_000 * 300;
    let capped = if let Ok(mut map) = active_dictations().lock() {
        let buf = map.entry(session_id.to_string()).or_default();
        buf.extend(samples);
        buf.len() >= MAX_CLOUD_SAMPLES
    } else {
        false
    };
    Ok(Value::Bool(capped))
}

fn speech_stop_dictation(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = params
        .as_ref()
        .and_then(|p| p.get("sessionId"))
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    if let Ok(mut map) = active_dictations().lock() {
        map.remove(&session_id);
    }
    let _ = ctx
        .window
        .emit("host:speech:stopped", json!({ "sessionId": session_id }));
    Ok(Value::Null)
}

fn speech_cancel_dictation(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    speech_stop_dictation(ctx, params)
}

fn speech_clean_up_dictation(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("speech.cleanUpDictation requires args")?;
    let text = args
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let request_id = args.get("requestId").and_then(Value::as_str).unwrap_or("");
    let is_cancelled = cancelled_cleanups()
        .lock()
        .map(|mut s| s.remove(request_id))
        .unwrap_or(false);
    if is_cancelled {
        return Ok(json!({ "text": text, "status": "cancelled" }));
    }
    Ok(json!({ "text": text, "status": "skipped" }))
}

fn speech_cancel_dictation_cleanup(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let request_id = params
        .as_ref()
        .and_then(|p| p.get("requestId").and_then(Value::as_str).or_else(|| p.as_str()));
    if let Some(id) = request_id {
        if let Ok(mut set) = cancelled_cleanups().lock() {
            set.insert(id.to_string());
        }
    }
    let _flag = Arc::new(AtomicBool::new(true));
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("speech.getCatalog", speech_get_catalog),
    ("speech.getModelStates", speech_get_model_states),
    (
        "speech.getOpenAiApiKeyStatus",
        speech_get_openai_api_key_status,
    ),
    ("speech.saveOpenAiApiKey", speech_save_openai_api_key),
    ("speech.clearOpenAiApiKey", speech_clear_openai_api_key),
    (
        "speech.getOpenAiCompatibleProvider",
        speech_get_openai_compatible_provider,
    ),
    (
        "speech.saveOpenAiCompatibleProvider",
        speech_save_openai_compatible_provider,
    ),
    (
        "speech.clearOpenAiCompatibleProvider",
        speech_clear_openai_compatible_provider,
    ),
    ("speech.downloadModel", speech_download_model),
    ("speech.cancelDownload", speech_cancel_download),
    ("speech.deleteModel", speech_delete_model),
    ("speech.startDictation", speech_start_dictation),
    ("speech.feedAudio", speech_feed_audio),
    ("speech.stopDictation", speech_stop_dictation),
    ("speech.cancelDictation", speech_cancel_dictation),
    ("speech.cleanUpDictation", speech_clean_up_dictation),
    (
        "speech.cancelDictationCleanup",
        speech_cancel_dictation_cleanup,
    ),
];
