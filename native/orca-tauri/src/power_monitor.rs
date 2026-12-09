//! Electron `powerMonitor` resume parity. Tauri has no cross-platform wake event, so compare the
//! monotonic clock against wall-clock time: only a suspend/resume can make them drift apart.

use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter, Manager};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const SLEEP_DRIFT_THRESHOLD: Duration = Duration::from_secs(5);

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_monotonic = Instant::now();
        let mut last_wall = SystemTime::now();
        loop {
            std::thread::sleep(SAMPLE_INTERVAL);
            let monotonic = Instant::now();
            let wall = SystemTime::now();
            let monotonic_delta = monotonic.saturating_duration_since(last_monotonic);
            let wall_delta = wall.duration_since(last_wall).unwrap_or_default();
            if detect_resume(monotonic_delta, wall_delta) {
                for (_, window) in app.webview_windows() {
                    let _ = window.emit("host:ui:systemResumed", ());
                }
            }
            last_monotonic = monotonic;
            last_wall = wall;
        }
    });
}

fn detect_resume(monotonic_delta: Duration, wall_delta: Duration) -> bool {
    wall_delta.saturating_sub(monotonic_delta) > SLEEP_DRIFT_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::detect_resume;
    use std::time::Duration;

    #[test]
    fn resume_detected_only_when_wall_clock_outruns_monotonic_clock() {
        let sample = Duration::from_secs(2);
        assert!(!detect_resume(sample, sample));
        assert!(!detect_resume(sample, Duration::from_secs(4)));
        assert!(detect_resume(sample, Duration::from_secs(60)));
    }
}
