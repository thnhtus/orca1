//! Per-request cancellation. The renderer sends an optional `requestId` with `host_call`; a long
//! handler polls its token and a cancelled subprocess is killed instead of running to completion.

use std::collections::{HashMap, VecDeque};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long an id is remembered after `host_cancel` so a cancel that arrives just before the
/// worker registers still takes effect.
const RECENT_CANCEL_LIMIT: usize = 256;
const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Default)]
struct CancelState {
    live: HashMap<String, Arc<AtomicBool>>,
    recently_cancelled: VecDeque<String>,
}

fn state() -> &'static Mutex<CancelState> {
    static STATE: std::sync::OnceLock<Mutex<CancelState>> = std::sync::OnceLock::new();
    STATE.get_or_init(|| Mutex::new(CancelState::default()))
}

/// Handle held by one `host_call`; dropping it retires the id so the map cannot grow.
#[derive(Clone, Default)]
pub struct CancelToken(Option<(String, Arc<AtomicBool>)>);

impl CancelToken {
    pub fn none() -> Self {
        CancelToken(None)
    }

    pub fn is_cancelled(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|(_, flag)| flag.load(Ordering::Relaxed))
    }

    /// False for the inert token, so callers keep the cheap `Command::output()` fast path when the
    /// renderer did not pass a requestId (most calls).
    pub fn is_tracked(&self) -> bool {
        self.0.is_some()
    }

    /// Error text a handler returns; `host_error::classify` maps it to the `cancelled` code.
    pub fn cancelled_error(&self, operation: &str) -> String {
        format!("{operation} cancelled")
    }

    pub fn check(&self, operation: &str) -> Result<(), String> {
        if self.is_cancelled() {
            return Err(self.cancelled_error(operation));
        }
        Ok(())
    }
}

impl Drop for CancelToken {
    fn drop(&mut self) {
        if let Some((id, _)) = &self.0 {
            if let Ok(mut guard) = state().lock() {
                guard.live.remove(id);
            }
        }
    }
}

pub fn register(request_id: Option<&str>) -> CancelToken {
    let Some(id) = request_id.map(str::trim).filter(|id| !id.is_empty()) else {
        return CancelToken::none();
    };
    let flag = Arc::new(AtomicBool::new(false));
    let Ok(mut guard) = state().lock() else {
        return CancelToken::none();
    };
    if guard.recently_cancelled.iter().any(|seen| seen == id) {
        flag.store(true, Ordering::Relaxed);
    }
    guard.live.insert(id.to_string(), Arc::clone(&flag));
    CancelToken(Some((id.to_string(), flag)))
}

/// Returns false when no request is registered under `request_id`; the id is still remembered so a
/// cancel racing the worker's registration is not lost.
pub fn cancel(request_id: &str) -> bool {
    let id = request_id.trim();
    if id.is_empty() {
        return false;
    }
    let Ok(mut guard) = state().lock() else {
        return false;
    };
    let mut hit = false;
    if let Some(flag) = guard.live.get(id) {
        flag.store(true, Ordering::Relaxed);
        hit = true;
    }
    if !guard.recently_cancelled.iter().any(|seen| seen == id) {
        if guard.recently_cancelled.len() >= RECENT_CANCEL_LIMIT {
            guard.recently_cancelled.pop_front();
        }
        guard.recently_cancelled.push_back(id.to_string());
    }
    hit
}

/// Runs a command while polling for cancellation, draining both pipes so a chatty child cannot
/// deadlock on a full pipe buffer. A cancelled child is killed before it can finish its work.
pub fn run_command(
    command: &mut Command,
    token: &CancelToken,
    operation: &str,
) -> Result<std::process::Output, String> {
    if !token.is_tracked() {
        return command
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("{operation} failed to spawn: {error}"));
    }
    let mut child: Child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{operation} failed to spawn: {error}"))?;

    let stdout = child
        .stdout
        .take()
        .map(|pipe| std::thread::spawn(move || drain(pipe)));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| std::thread::spawn(move || drain(pipe)));

    let mut cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if token.is_cancelled() {
                    let _ = child.kill();
                    cancelled = true;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(error) => {
                let _ = child.kill();
                return Err(format!("{operation} failed to wait: {error}"));
            }
        }
    };

    let stdout = stdout
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let stderr = stderr
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if cancelled {
        return Err(token.cancelled_error(operation));
    }
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn drain<R: std::io::Read>(mut pipe: R) -> Vec<u8> {
    let mut buffer = Vec::new();
    let _ = std::io::copy(&mut pipe, &mut buffer);
    buffer
}

thread_local! {
    // Handlers run on a blocking worker, so one thread owns exactly one in-flight request. This lets
    // every subprocess helper observe cancellation without threading a token through hundreds of
    // call sites like `git.rs`.
    static CURRENT: std::cell::RefCell<CancelToken> = std::cell::RefCell::new(CancelToken::none());
}

/// Binds `token` to the current thread for the duration of `f`.
pub fn with_token<T>(token: CancelToken, f: impl FnOnce() -> T) -> T {
    let previous = CURRENT.with(|slot| slot.replace(token));
    let result = f();
    CURRENT.with(|slot| {
        slot.replace(previous);
    });
    result
}

/// The token bound to the current thread, or an inert one outside a request.
pub fn current_token() -> CancelToken {
    CURRENT.with(|slot| slot.borrow().clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_reaches_registered_and_early_cancelled_requests() {
        let early = register(Some("r-early"));
        assert!(cancel("r-early"));
        assert!(early.is_cancelled());
        // A worker that registers after the cancel still sees it.
        let late = register(Some("r-early"));
        assert!(late.is_cancelled());
        assert!(late.check("fs.search").is_err());

        let live = register(Some("r-live"));
        assert!(!live.is_cancelled());
        assert!(cancel("r-live"));
        assert!(live.is_cancelled());

        let untracked = register(None);
        assert!(!untracked.is_cancelled());
        assert!(untracked.check("git.status").is_ok());
    }

    #[test]
    fn finished_requests_leave_the_live_map() {
        {
            let _token = register(Some("r-done"));
            assert!(cancel("r-done"));
        }
        let guard = state().lock().unwrap();
        assert!(!guard.live.contains_key("r-done"));
        assert!(guard.recently_cancelled.iter().any(|id| id == "r-done"));
    }

    #[test]
    fn cancelled_child_is_killed_and_drained_output_is_returned_on_success() {
        let token = CancelToken::none();
        let mut ok = Command::new("/bin/sh");
        ok.args(["-c", "printf hello"]);
        let output = run_command(&mut ok, &token, "sh").unwrap();
        assert_eq!(output.stdout, b"hello");

        let cancelled = register(Some("r-kill"));
        assert!(cancel("r-kill"));
        let mut slow = Command::new("/bin/sh");
        slow.args(["-c", "sleep 30; echo never"]);
        let err = run_command(&mut slow, &cancelled, "sh").unwrap_err();
        assert_eq!(err, "sh cancelled");
    }

    #[test]
    fn token_binding_is_scoped_to_the_thread() {
        let token = register(Some("r-scope"));
        assert!(!current_token().is_cancelled());
        with_token(token.clone(), || {
            assert!(cancel("r-scope"));
            assert!(current_token().is_cancelled());
        });
        assert!(!current_token().is_cancelled());
    }
}
