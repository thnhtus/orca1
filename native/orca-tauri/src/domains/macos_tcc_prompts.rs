use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::Emitter;

#[derive(Default)]
struct TccPromptState {
    pending: Option<(u64, u64)>,
}

static TCC_STATE: Mutex<TccPromptState> = Mutex::new(TccPromptState { pending: None });

fn macos_tcc_consume_pending(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = TCC_STATE
        .lock()
        .map_err(|_| "tcc state lock poisoned".to_string())?;
    Ok(match guard.pending {
        Some((claim_id, prompt_count)) => {
            json!({ "claimId": claim_id, "promptCount": prompt_count })
        }
        None => Value::Null,
    })
}

fn macos_tcc_acknowledge_pending(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let claim_id = params
        .as_ref()
        .and_then(|v| v.get("claimId"))
        .and_then(Value::as_u64);
    let mut guard = TCC_STATE
        .lock()
        .map_err(|_| "tcc state lock poisoned".to_string())?;
    if let (Some(req), Some((active, _))) = (claim_id, guard.pending) {
        if req == active {
            guard.pending = None;
        }
    }
    Ok(Value::Null)
}

fn macos_tcc_release_pending(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let claim_id = params
        .as_ref()
        .and_then(|v| v.get("claimId"))
        .and_then(Value::as_u64);
    let mut guard = TCC_STATE
        .lock()
        .map_err(|_| "tcc state lock poisoned".to_string())?;
    if let (Some(req), Some((active, _))) = (claim_id, guard.pending) {
        if req == active {
            guard.pending = None;
        }
    }
    Ok(Value::Null)
}

fn macos_tcc_dismiss(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if let Ok(mut guard) = TCC_STATE.lock() {
        guard.pending = None;
    }
    let mut ui =
        storage::read_optional_profile_state_domain(ctx.app, "ui")?.unwrap_or_else(|| json!({}));
    if let Some(obj) = ui.as_object_mut() {
        obj.insert("macosTccPromptDismissed".into(), Value::Bool(true));
        storage::write_profile_state_domain(ctx.app, "ui", &ui, None)?;
        let _ = ctx.window.emit("host:ui:stateChanged", &ui);
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("macosTccPrompts.consumePending", macos_tcc_consume_pending),
    (
        "macosTccPrompts.acknowledgePending",
        macos_tcc_acknowledge_pending,
    ),
    ("macosTccPrompts.releasePending", macos_tcc_release_pending),
    ("macosTccPrompts.dismiss", macos_tcc_dismiss),
];
