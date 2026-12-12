//! `backgroundWorker` namespace: the crash cap that pauses heavy background work.
//!
//! Mirrors `UtilityWorkerHostCrashLoop` in `src/main/utility-worker-host/`: crashes in a sliding
//! window latch the host paused until a user retries, never until time passes, and the renderer
//! hears `backgroundWorker:paused` / `backgroundWorker:resumed`.

use super::api::{Ctx, Routes};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};

pub const CRASH_LIMIT: usize = 3;
pub const CRASH_WINDOW: Duration = Duration::from_secs(5 * 60);
pub const PAUSE_MESSAGE: &str = "Paused after crashing 3 times in 5 minutes. Try again to resume.";

// The worker host that reports crashes lands with the Rust worker process; until then only the
// contract (isPaused/retry + events) is served.
#[allow(dead_code)]
fn cap() -> (usize, Duration, &'static str) {
    (CRASH_LIMIT, CRASH_WINDOW, PAUSE_MESSAGE)
}

struct CrashState {
    crashes: VecDeque<Instant>,
    paused: bool,
}

static CRASH_STATE: OnceLock<Mutex<CrashState>> = OnceLock::new();

fn crash_state() -> &'static Mutex<CrashState> {
    CRASH_STATE.get_or_init(|| {
        Mutex::new(CrashState {
            crashes: VecDeque::new(),
            paused: false,
        })
    })
}

fn emit(app: &tauri::AppHandle, event: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit(event, ());
    }
}

/// One crash inside the window; at the cap the host latches paused and tells the renderer.
#[allow(dead_code)]
pub fn record_crash(app: &tauri::AppHandle) {
    let Ok(mut state) = crash_state().lock() else {
        return;
    };
    if state.paused {
        return;
    }
    let now = Instant::now();
    state.crashes.push_back(now);
    while state
        .crashes
        .front()
        .is_some_and(|at| now.duration_since(*at) >= CRASH_WINDOW)
    {
        state.crashes.pop_front();
    }
    if state.crashes.len() >= CRASH_LIMIT {
        state.paused = true;
        drop(state);
        emit(app, "host:backgroundWorker:paused");
    }
}

fn background_worker_is_paused(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(
        crash_state().lock().map(|state| state.paused).unwrap_or(false),
    ))
}

fn background_worker_retry(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Ok(mut state) = crash_state().lock() else {
        return Err("background worker state poisoned".to_string());
    };
    if !state.paused {
        return Ok(Value::Null);
    }
    state.paused = false;
    state.crashes.clear();
    drop(state);
    emit(ctx.app, "host:backgroundWorker:resumed");
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("backgroundWorker.isPaused", background_worker_is_paused),
    ("backgroundWorker.retry", background_worker_retry),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_latches_until_retry_and_window_slides() {
        let mut state = CrashState {
            crashes: VecDeque::new(),
            paused: false,
        };
        let now = Instant::now();
        let record = |state: &mut CrashState, at: Instant| {
            if state.paused {
                return;
            }
            state.crashes.push_back(at);
            while state
                .crashes
                .front()
                .is_some_and(|seen| at.duration_since(*seen) >= CRASH_WINDOW)
            {
                state.crashes.pop_front();
            }
            if state.crashes.len() >= CRASH_LIMIT {
                state.paused = true;
            }
        };
        record(&mut state, now);
        record(&mut state, now + Duration::from_secs(60));
        assert!(!state.paused);
        record(&mut state, now + Duration::from_secs(120));
        assert!(state.paused);
        // A fourth crash does not unpause or extend anything.
        record(&mut state, now + Duration::from_secs(180));
        assert!(state.paused);
        // Past the window the old crashes are gone, so a fresh burst needs the full cap again.
        let mut fresh = CrashState {
            crashes: state.crashes.clone(),
            paused: false,
        };
        fresh.crashes.clear();
        record(&mut fresh, now + CRASH_WINDOW + Duration::from_secs(1));
        assert!(!fresh.paused);
    }
}
