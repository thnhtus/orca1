use super::api::{Ctx, Routes};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

static PAUSED: AtomicBool = AtomicBool::new(false);

fn background_worker_is_paused(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(PAUSED.load(Ordering::Relaxed)))
}

fn background_worker_retry(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    PAUSED.store(false, Ordering::Relaxed);
    let _ = ctx.window.emit("host:backgroundWorker:resumed", ());
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("backgroundWorker.isPaused", background_worker_is_paused),
    ("backgroundWorker.retry", background_worker_retry),
];
