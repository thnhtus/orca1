use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const NOTICE_THRESHOLD: u32 = 1;
/// Bumped so users who trusted the former false-positive Full Disk Access badge get re-armed.
const NOTICE_VERSION: u32 = 2;
const TALLY_FILE: &str = "macos-tcc-prompt-tally.json";
const NOTICE_EVENT: &str = "host:macosTccPrompts:threshold";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TccTally {
    prompt_count: u32,
    notified: bool,
    dismissed: bool,
    acknowledged_after_close: bool,
}

/// Heal a persisted tally. An incomplete record proves a past prompt, not that access is still
/// missing, so it is discarded rather than re-notifying.
fn heal_tally(raw: Option<&Value>) -> TccTally {
    let Some(raw) = raw.filter(|value| value.is_object()) else {
        return TccTally::default();
    };
    let count = raw
        .get("promptCount")
        .and_then(Value::as_u64)
        .map(|value| value.min(u32::MAX as u64) as u32)
        .unwrap_or(0);
    if raw.get("dismissed").and_then(Value::as_bool) == Some(true) {
        return TccTally {
            prompt_count: count,
            notified: true,
            dismissed: true,
            acknowledged_after_close: true,
        };
    }
    if raw.get("noticeVersion").and_then(Value::as_u64) != Some(NOTICE_VERSION as u64) {
        return TccTally::default();
    }
    if raw
        .get("acknowledgedAfterClose")
        .and_then(Value::as_bool)
        .is_none()
    {
        return TccTally::default();
    }
    let acknowledged = raw
        .get("acknowledgedAfterClose")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    TccTally {
        prompt_count: count,
        notified: raw.get("notified").and_then(Value::as_bool) == Some(true) && acknowledged,
        dismissed: false,
        acknowledged_after_close: acknowledged,
    }
}

fn tally_to_json(tally: &TccTally) -> Value {
    json!({
        "noticeVersion": NOTICE_VERSION,
        "promptCount": tally.prompt_count,
        "notified": tally.notified,
        "dismissed": tally.dismissed,
        "acknowledgedAfterClose": tally.acknowledged_after_close,
    })
}

/// Counts one prompt and reports the payload to broadcast, mirroring Electron's gating.
fn record_prompt(tally: &mut TccTally) -> Option<u32> {
    if tally.dismissed || tally.notified || tally.prompt_count >= NOTICE_THRESHOLD {
        return None;
    }
    tally.prompt_count = tally.prompt_count.saturating_add(1);
    (tally.prompt_count >= NOTICE_THRESHOLD).then_some(tally.prompt_count)
}

fn apply_acknowledge(tally: &mut TccTally) {
    tally.notified = true;
    tally.acknowledged_after_close = true;
}

fn apply_dismiss(tally: &mut TccTally) {
    tally.dismissed = true;
    tally.notified = true;
    tally.acknowledged_after_close = true;
}

fn tally_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(storage::user_data_dir(app)?.join(TALLY_FILE))
}

fn read_tally(app: &tauri::AppHandle) -> TccTally {
    let Ok(path) = tally_path(app) else {
        return TccTally::default();
    };
    match std::fs::read_to_string(&path) {
        Ok(contents) => heal_tally(serde_json::from_str(&contents).ok().as_ref()),
        Err(_) => TccTally::default(),
    }
}

fn write_tally(app: &tauri::AppHandle, tally: &TccTally) -> Result<(), String> {
    let path = tally_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("create {parent:?}: {error}"))?;
    }
    let body = serde_json::to_string_pretty(&tally_to_json(tally))
        .map_err(|error| format!("serialize tally: {error}"))?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, format!("{body}\n"))
        .map_err(|error| format!("write {temp:?}: {error}"))?;
    std::fs::rename(&temp, &path).map_err(|error| format!("commit {path:?}: {error}"))
}

/// Serializes tally read-modify-write across the watch thread and IPC handlers.
fn tally_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn pending_claim() -> &'static Mutex<Option<(u64, u64)>> {
    static PENDING: OnceLock<Mutex<Option<(u64, u64)>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

fn next_claim_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

/// The single main window owns the claim; a replacement window bumps it.
fn owner_token() -> u64 {
    static OWNER: AtomicU64 = AtomicU64::new(1);
    OWNER.load(Ordering::Relaxed)
}

fn macos_tcc_consume_pending(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let _guard = tally_lock().lock().map_err(|_| "tally lock poisoned")?;
    let tally = read_tally(ctx.app);
    if tally.dismissed || tally.notified || tally.prompt_count < NOTICE_THRESHOLD {
        return Ok(Value::Null);
    }
    let mut pending = pending_claim().lock().map_err(|_| "claim lock poisoned")?;
    if pending.is_some() {
        return Ok(Value::Null);
    }
    let claim_id = next_claim_id();
    *pending = Some((claim_id, owner_token()));
    Ok(json!({ "claimId": claim_id, "promptCount": tally.prompt_count }))
}

fn read_claim_id(params: Option<Value>) -> u64 {
    params
        .as_ref()
        .and_then(|value| value.get("claimId"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
}

fn macos_tcc_acknowledge_pending(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let claim_id = read_claim_id(params);
    let _guard = tally_lock().lock().map_err(|_| "tally lock poisoned")?;
    let mut pending = pending_claim().lock().map_err(|_| "claim lock poisoned")?;
    let Some((active, owner)) = *pending else {
        return Ok(Value::Null);
    };
    if active != claim_id || owner != owner_token() {
        return Ok(Value::Null);
    }
    *pending = None;
    drop(pending);
    let mut tally = read_tally(ctx.app);
    if tally.dismissed || tally.notified {
        return Ok(Value::Null);
    }
    apply_acknowledge(&mut tally);
    write_tally(ctx.app, &tally)?;
    Ok(Value::Null)
}

fn macos_tcc_release_pending(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let claim_id = read_claim_id(params);
    let mut pending = pending_claim().lock().map_err(|_| "claim lock poisoned")?;
    if let Some((active, owner)) = *pending {
        // `claimId` omitted means "release whatever this window holds", like Electron.
        if owner == owner_token() && (claim_id == 0 || active == claim_id) {
            *pending = None;
        }
    }
    Ok(Value::Null)
}

fn macos_tcc_dismiss(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    stop_watch();
    if let Ok(mut pending) = pending_claim().lock() {
        *pending = None;
    }
    let _guard = tally_lock().lock().map_err(|_| "tally lock poisoned")?;
    let mut tally = read_tally(ctx.app);
    apply_dismiss(&mut tally);
    write_tally(ctx.app, &tally)?;
    drop(_guard);

    // Keep the persisted UI flag Electron wrote so older builds stay silent too.
    let mut ui =
        storage::read_optional_profile_state_domain(ctx.app, "ui")?.unwrap_or_else(|| json!({}));
    if let Some(obj) = ui.as_object_mut() {
        obj.insert("macosTccPromptDismissed".into(), Value::Bool(true));
        storage::write_profile_state_domain(ctx.app, "ui", &ui, None)?;
        let _ = ctx.window.emit("host:ui:stateChanged", &ui);
    }
    Ok(Value::Null)
}

// --- TCC prompt detection -------------------------------------------------
//
// Electron watched `log stream` for AUTHREQ_PROMPTING records attributed to Orca. The Tauri host
// runs the same query from a background thread so a prompt raised by a terminal child is noticed.

const ORCA_RESPONSIBLE_IDENTIFIERS: &[&str] = &[
    "com.stablyai.orca",
    "com.stablyai.orca.helper",
    "com.stablyai.orca.dev",
    "com.stablyai.orca.dev.helper",
    "com.stablyai.orca.local",
    "com.stablyai.orca.local.helper",
];

const WATCHED_SERVICES: &[&str] = &[
    "kTCCServiceSystemPolicyAppData",
    "kTCCServiceSystemPolicyAllFiles",
    "kTCCServiceSystemPolicyDocumentsFolder",
    "kTCCServiceSystemPolicyDesktopFolder",
    "kTCCServiceSystemPolicyDownloadsFolder",
];

const LOG_PREDICATE: &str =
    "subsystem == \"com.apple.TCC\" AND eventMessage CONTAINS \"AUTHREQ_PROMPTING\"";

/// `log stream` outlives its parent, so stdin EOF tells the wrapper to kill it.
const LOG_STREAM_WRAPPER_SCRIPT: &str = r#"set +eu
exec 4>&1 >/dev/null
log_pid=
term=
trap 'term=1; [ -n "$log_pid" ] && kill "$log_pid" 2>/dev/null' TERM INT HUP
/usr/bin/log stream --predicate "$1" --info --style compact </dev/null >&4 4>&- &
log_pid=$!
exec 4>&-
if [ -n "$term" ]; then
  kill "$log_pid" 2>/dev/null
else
  read -r _
  kill "$log_pid" 2>/dev/null
fi
sleep 0.2
kill "$log_pid" 2>/dev/null
wait "$log_pid"
exit "$?""#;

fn field_value<'a>(line: &'a str, prefix: &str, terminators: &[char]) -> Option<&'a str> {
    let start = line.find(prefix)? + prefix.len();
    let rest = &line[start..];
    let end = rest.find(terminators).unwrap_or(rest.len());
    let value = rest[..end].trim();
    (!value.is_empty()).then_some(value)
}

/// Extracts the fields of a TCC prompt record, or `None` when the line is not one.
fn parse_prompt_event(line: &str) -> Option<(String, String)> {
    if !line.contains("AUTHREQ_PROMPTING") {
        return None;
    }
    let service = field_value(line, "service=kTCCService", &[' ', ',', '}'])?;
    let responsible = field_value(line, "Resp:{TCCDProcess: identifier=", &[',', '}'])?;
    Some((format!("kTCCService{service}"), responsible.to_string()))
}

fn is_orca_attributed(service: &str, responsible: &str) -> bool {
    WATCHED_SERVICES.contains(&service) && ORCA_RESPONSIBLE_IDENTIFIERS.contains(&responsible)
}

static WATCH_RUNNING: AtomicBool = AtomicBool::new(false);
static WATCH_CHILD_STDIN: OnceLock<Mutex<Option<std::process::ChildStdin>>> = OnceLock::new();

fn watch_stdin() -> &'static Mutex<Option<std::process::ChildStdin>> {
    WATCH_CHILD_STDIN.get_or_init(|| Mutex::new(None))
}

fn stop_watch() {
    if let Ok(mut guard) = watch_stdin().lock() {
        // Closing stdin makes the wrapper terminate the log stream.
        drop(guard.take());
    }
}

fn spawn_log_stream() -> Option<Child> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(LOG_STREAM_WRAPPER_SCRIPT)
        .arg("sh")
        .arg(LOG_PREDICATE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Starts the prompt watcher once per process. No-op off macOS or once the notice is settled.
pub fn start_notice_watch(app: tauri::AppHandle) {
    if !cfg!(target_os = "macos") || WATCH_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let tally = read_tally(&app);
    if tally.dismissed || tally.notified {
        WATCH_RUNNING.store(false, Ordering::SeqCst);
        return;
    }
    if tally.prompt_count >= NOTICE_THRESHOLD {
        // A prompt seen in a previous run still needs its notice.
        let _ = app.emit(NOTICE_EVENT, json!({ "promptCount": tally.prompt_count }));
        WATCH_RUNNING.store(false, Ordering::SeqCst);
        return;
    }
    std::thread::spawn(move || {
        let Some(mut child) = spawn_log_stream() else {
            WATCH_RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        if let Some(stdin) = child.stdin.take() {
            if let Ok(mut guard) = watch_stdin().lock() {
                *guard = Some(stdin);
            }
        }
        let Some(stdout) = child.stdout.take() else {
            let _ = child.wait();
            WATCH_RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Some((service, responsible)) = parse_prompt_event(&line) else {
                continue;
            };
            if !is_orca_attributed(&service, &responsible) {
                continue;
            }
            let Some(payload) = count_prompt(&app) else {
                continue;
            };
            let _ = app.emit(NOTICE_EVENT, json!({ "promptCount": payload }));
            // The persisted tally carries the notice from here; stop watching.
            stop_watch();
            break;
        }
        let _ = child.wait();
        WATCH_RUNNING.store(false, Ordering::SeqCst);
    });
}

fn count_prompt(app: &tauri::AppHandle) -> Option<u32> {
    let _guard = tally_lock().lock().ok()?;
    let mut tally = read_tally(app);
    let payload = record_prompt(&mut tally)?;
    write_tally(app, &tally).ok()?;
    Some(payload)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heals_stale_and_incomplete_tallies_instead_of_renotifying() {
        assert_eq!(heal_tally(None), TccTally::default());
        let stale = json!({ "noticeVersion": 1, "promptCount": 3 });
        assert_eq!(heal_tally(Some(&stale)), TccTally::default());
        let incomplete = json!({ "noticeVersion": 2, "promptCount": 2 });
        assert_eq!(heal_tally(Some(&incomplete)), TccTally::default());
        let dismissed = json!({ "dismissed": true, "promptCount": 1 });
        let healed = heal_tally(Some(&dismissed));
        assert!(healed.dismissed && healed.notified);
    }

    #[test]
    fn records_one_prompt_then_settles() {
        let mut tally = TccTally::default();
        assert_eq!(record_prompt(&mut tally), Some(1));
        assert_eq!(record_prompt(&mut tally), None);

        let mut dismissed = TccTally::default();
        apply_dismiss(&mut dismissed);
        assert_eq!(record_prompt(&mut dismissed), None);

        let mut acknowledged = TccTally::default();
        apply_acknowledge(&mut acknowledged);
        assert!(acknowledged.notified);
        assert_eq!(record_prompt(&mut acknowledged), None);
    }

    #[test]
    fn only_orca_transient_services_count() {
        let line = concat!(
            "AUTHREQ_PROMPTING  service=kTCCServiceSystemPolicyDesktopFolder ",
            "Sub:{com.apple.Terminal} Resp:{TCCDProcess: identifier=com.stablyai.orca, ",
            "binary_path=/Applications/Orca.app}"
        );
        let (service, responsible) = parse_prompt_event(line).expect("parsed");
        assert_eq!(service, "kTCCServiceSystemPolicyDesktopFolder");
        assert!(is_orca_attributed(&service, &responsible));

        assert!(parse_prompt_event("nothing here").is_none());
        assert!(!is_orca_attributed(
            "kTCCServiceSystemPolicyDesktopFolder",
            "com.example.other"
        ));
        assert!(!is_orca_attributed(
            "kTCCServiceCamera",
            "com.stablyai.orca"
        ));
    }
}
