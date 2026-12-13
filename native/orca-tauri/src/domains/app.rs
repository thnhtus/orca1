use super::api::{to_host_value, Ctx, Routes};
use crate::{daemon_client, floating_workspace, os_dialogs, storage};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tauri::Manager;

static PROFILE_STATE_SAVE_DELAYED: AtomicBool = AtomicBool::new(false);
static WINDOW_MATERIAL_SUPPRESSED: AtomicBool = AtomicBool::new(false);
static TERMINAL_STARTUP_PREPARED: AtomicBool = AtomicBool::new(false);
static BEFORE_UNLOAD_LOCK: Mutex<()> = Mutex::new(());
static LAST_BEFORE_UNLOAD_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static GIT_ENV_BARRIER_WARMED: OnceLock<bool> = OnceLock::new();

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppIdentity {
    name: String,
    #[serde(rename = "isDev")]
    is_dev: bool,
    #[serde(rename = "devLabel")]
    dev_label: Option<String>,
    #[serde(rename = "devBranch")]
    dev_branch: Option<String>,
    #[serde(rename = "devWorktreeName")]
    dev_worktree_name: Option<String>,
    #[serde(rename = "devRepoRoot")]
    dev_repo_root: Option<String>,
    #[serde(rename = "dockBadgeLabel")]
    dock_badge_label: Option<String>,
}

const MAX_LABEL_LENGTH: usize = 80;

fn clean_env_value(value: Option<String>) -> Option<String> {
    let trimmed = value?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > MAX_LABEL_LENGTH {
        let mut out = trimmed
            .chars()
            .take(MAX_LABEL_LENGTH - 3)
            .collect::<String>();
        out.push_str("...");
        return Some(out);
    }
    Some(trimmed)
}

fn last_path_segment(value: &str) -> String {
    let normalized = value.replace('\\', "/");
    normalized
        .split('/')
        .rfind(|s| !s.is_empty())
        .unwrap_or(value)
        .to_string()
}

fn format_label(branch: Option<&str>, worktree_name: Option<&str>) -> Option<String> {
    match (branch, worktree_name) {
        (Some(b), Some(w)) => {
            if b == w || last_path_segment(b) == w {
                Some(w.to_string())
            } else {
                Some(format!("{w} @ {b}"))
            }
        }
        (Some(b), None) => Some(b.to_string()),
        (None, Some(w)) => Some(w.to_string()),
        (None, None) => None,
    }
}

fn resolve_identity() -> AppIdentity {
    // Mirrors Electron getDevInstanceIdentity(!app.isPackaged).
    // Tauri debug build maps to dev; release maps to packaged.
    let is_dev = cfg!(debug_assertions);

    if !is_dev {
        return AppIdentity {
            name: "Orca".to_string(),
            is_dev: false,
            dev_label: None,
            dev_branch: None,
            dev_worktree_name: None,
            dev_repo_root: None,
            dock_badge_label: None,
        };
    }

    let repo_root = clean_env_value(std::env::var("ORCA_DEV_REPO_ROOT").ok());
    let branch = clean_env_value(std::env::var("ORCA_DEV_BRANCH").ok());
    let cwd_basename = std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    let worktree_name = clean_env_value(std::env::var("ORCA_DEV_WORKTREE_NAME").ok())
        .or_else(|| clean_env_value(repo_root.as_ref().map(|r| last_path_segment(r))))
        .or_else(|| clean_env_value(cwd_basename));
    let dev_label = clean_env_value(std::env::var("ORCA_DEV_INSTANCE_LABEL").ok())
        .or_else(|| format_label(branch.as_deref(), worktree_name.as_deref()));
    let dock_title = clean_env_value(std::env::var("ORCA_DEV_DOCK_TITLE").ok()).or_else(|| {
        Some(format!(
            "Orca: {}",
            branch.as_deref().or(dev_label.as_deref()).unwrap_or("dev")
        ))
    });

    AppIdentity {
        name: dock_title.unwrap_or_else(|| "Orca".to_string()),
        is_dev: true,
        dev_label,
        dev_branch: branch,
        dev_worktree_name: worktree_name,
        dev_repo_root: repo_root,
        dock_badge_label: None,
    }
}

fn app_get_identity(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    to_host_value(resolve_identity())
}

fn is_ventura_requirement(minimum_macos_version: &serde_json::Value) -> bool {
    minimum_macos_version
        .as_str()
        .map(|s| s.split('.').next() == Some("13"))
        .unwrap_or(false)
}

fn get_intel_ventura_support(model_identifier: &str) -> &'static str {
    const VENTURA_INTEL_MODELS: &[(&str, i32, i32)] = &[
        ("MacBookAir", 8, 9),
        ("MacBookPro", 14, 16),
        ("MacBook", 10, 10),
        ("Macmini", 8, 8),
        ("iMacPro", 1, 1),
        ("iMac", 18, 20),
        ("MacPro", 7, 7),
    ];

    for (name, min_major, max_major) in VENTURA_INTEL_MODELS {
        if !model_identifier.starts_with(name) {
            continue;
        }
        let rest = &model_identifier[name.len()..];
        let mut parts = rest.split(',');
        let major_str = parts.next().unwrap_or("");
        let minor_str = parts.next().unwrap_or("");
        if parts.next().is_some() {
            return "unknown";
        }
        let Ok(major) = major_str.parse::<i32>() else {
            return "unknown";
        };
        let Ok(minor) = minor_str.parse::<i32>() else {
            return "unknown";
        };
        if major < 1 || minor < 1 {
            return "unknown";
        }
        if major < *min_major {
            return "unsupported";
        }
        return if major <= *max_major {
            "supported"
        } else {
            "unknown"
        };
    }
    "unknown"
}

fn read_intel_ventura_support() -> &'static str {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.model"])
        .output();
    let Ok(output) = output else {
        return "unknown";
    };
    if !output.status.success() {
        return "unknown";
    }
    let model = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if model.is_empty() {
        return "unknown";
    }
    get_intel_ventura_support(&model)
}

fn runs_under_rosetta() -> bool {
    Command::new("/usr/sbin/sysctl")
        .args(["-n", "sysctl.proc_translated"])
        .output()
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "1"
        })
        .unwrap_or(false)
}

fn app_get_macos_upgrade_support(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let minimum_macos_version = params.unwrap_or(serde_json::Value::Null);

    if std::env::consts::OS != "macos" {
        return to_host_value("unknown");
    }

    // Every Apple Silicon Mac supports macOS 13 through 26.
    if std::env::consts::ARCH == "aarch64" || runs_under_rosetta() {
        return to_host_value("supported");
    }

    if !is_ventura_requirement(&minimum_macos_version) {
        return to_host_value("unknown");
    }

    to_host_value(read_intel_ventura_support())
}

fn app_quit(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ctx.app.exit(0);
    Ok(serde_json::Value::Null)
}

fn app_restart(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ctx.app.restart();
}

fn app_reload(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let webview = ctx
        .app
        .get_webview_window(ctx.window.label())
        .ok_or_else(|| format!("window '{}' not found", ctx.window.label()))?;
    webview
        .eval("window.location.reload()")
        .map_err(|error| format!("reload window: {error}"))?;
    Ok(serde_json::Value::Null)
}

fn push_env_locales(locales: &mut Vec<String>) {
    if let Ok(language_list) = std::env::var("LANGUAGE") {
        for part in language_list.split(':') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !locales.iter().any(|existing| existing == trimmed) {
                locales.push(trimmed.to_string());
            }
        }
    }
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            let trimmed = value.trim();
            if !trimmed.is_empty() && !locales.iter().any(|existing| existing == trimmed) {
                locales.push(trimmed.to_string());
            }
        }
    }
}

fn read_os_locales() -> Vec<String> {
    let mut locales = Vec::new();

    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        let plist = PathBuf::from(home)
            .join("Library")
            .join("Preferences")
            .join(".GlobalPreferences.plist");
        if let Ok(output) = Command::new("/usr/bin/plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(&plist)
            .output()
        {
            if output.status.success() {
                if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&output.stdout) {
                    if let Some(Value::Array(langs)) = map.get("AppleLanguages") {
                        for lang in langs.iter().filter_map(Value::as_str) {
                            let trimmed = lang.trim();
                            if !trimmed.is_empty() {
                                locales.push(trimmed.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    if let Ok(output) = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-WinUserLanguageList).LanguageTag",
        ])
        .output()
    {
        if output.status.success() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    locales.push(trimmed.to_string());
                }
            }
        }
    }

    push_env_locales(&mut locales);
    locales
}

fn app_get_system_locales(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(read_os_locales())
}

fn app_is_profile_state_save_delayed(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Bool(
        PROFILE_STATE_SAVE_DELAYED.load(Ordering::SeqCst),
    ))
}

fn app_get_windows_administrator_status(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let elevated = Command::new("net")
            .arg("session")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        return Ok(Value::Bool(elevated));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(Value::Null)
    }
}

fn app_restart_as_administrator(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe()
            .map_err(|error| format!("resolve current executable: {error}"))?;
        let escaped = exe.to_string_lossy().replace('\'', "''");
        let cmd = format!("Start-Process -FilePath '{escaped}' -Verb RunAs");
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .status()
            .map_err(|error| format!("launch elevated restart: {error}"))?;
        if !status.success() {
            return Err("administrator restart was cancelled or failed".to_string());
        }
        ctx.app.exit(0);
        return Ok(Value::Null);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = ctx;
        Err("restartAsAdministrator is only supported on Windows".to_string())
    }
}

fn resolve_dev_feature_wall_asset_dir() -> Option<PathBuf> {
    let rel = Path::new("resources")
        .join("onboarding")
        .join("feature-wall");
    let cwd = std::env::current_dir().ok()?;
    let candidates = [
        cwd.join(&rel),
        cwd.join("..").join(&rel),
        cwd.join("..").join("..").join(&rel),
    ];
    candidates.into_iter().find(|path| path.is_dir())
}

fn path_to_file_url_dir(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let prefix = if normalized.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    let trailing = if normalized.ends_with('/') { "" } else { "/" };
    format!("{prefix}{normalized}{trailing}")
}

fn app_get_feature_wall_asset_base_url(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if let Ok(explicit) = std::env::var("ORCA_FEATURE_WALL_ASSET_BASE_URL") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return Ok(Value::String(trimmed.to_string()));
        }
    }

    if cfg!(debug_assertions) {
        if let Some(asset_dir) = resolve_dev_feature_wall_asset_dir() {
            let abs = std::fs::canonicalize(&asset_dir).unwrap_or(asset_dir);
            let vite_path = abs.to_string_lossy().replace('\\', "/");
            let slash_path = if vite_path.starts_with('/') {
                vite_path
            } else {
                format!("/{vite_path}")
            };
            if let Some(dev_url) = &ctx.app.config().build.dev_url {
                let base = dev_url.as_str().trim_end_matches('/');
                return Ok(Value::String(format!("{base}/@fs{slash_path}/")));
            }
            return Ok(Value::String(path_to_file_url_dir(&abs)));
        }
    }

    let resource_dir = ctx
        .app
        .path()
        .resource_dir()
        .map_err(|error| format!("resolve resource directory: {error}"))?;
    let asset_dir = resource_dir.join("onboarding").join("feature-wall");
    Ok(Value::String(path_to_file_url_dir(&asset_dir)))
}

fn app_set_window_material_suppressed(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let suppressed = params
        .as_ref()
        .and_then(|value| {
            value
                .as_bool()
                .or_else(|| value.get("suppressed").and_then(Value::as_bool))
        })
        .ok_or_else(|| "app.setWindowMaterialSuppressed requires a boolean".to_string())?;
    WINDOW_MATERIAL_SUPPRESSED.store(suppressed, Ordering::SeqCst);
    // macOS blur material is an NSVisualEffectView under the window. Electron toggles vibrancy to
    // null while an opaque theme image covers it and restores `under-window` afterwards. The
    // renderer drives the initial state on theme load, so this also creates the effect on first
    // unsuppressed call. Other platforms keep their own acrylic/transparent handling.
    #[cfg(target_os = "macos")]
    if let Some(window) = ctx.app.get_webview_window("main") {
        if suppressed {
            let _ = window.set_effects(None);
        } else {
            let config = tauri::utils::config::WindowEffectsConfig {
                effects: vec![tauri::utils::WindowEffect::UnderWindowBackground],
                state: Some(tauri::utils::WindowEffectState::Active),
                ..Default::default()
            };
            let _ = window.set_effects(config);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (ctx, suppressed);
    Ok(Value::Null)
}

fn set_last_before_unload_error(error: Option<String>) {
    let lock = LAST_BEFORE_UNLOAD_ERROR.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = error;
    }
}

fn write_partition_state(
    app: &tauri::AppHandle,
    host_id: &str,
    next_state: &Value,
) -> Result<(), String> {
    if host_id == "local" {
        storage::write_profile_state_domain(app, "workspaceSession", next_state, None)?;
        return Ok(());
    }
    let mut map =
        match storage::read_optional_profile_state_domain(app, "workspaceSessionsByHostId")? {
            Some(Value::Object(existing)) => existing,
            _ => Map::new(),
        };
    map.insert(host_id.to_string(), next_state.clone());
    storage::write_profile_state_domain(
        app,
        "workspaceSessionsByHostId",
        &Value::Object(map),
        None,
    )?;
    Ok(())
}

fn flush_before_unload_sync(app: &tauri::AppHandle, params: &Value) -> Result<(), String> {
    if let Some(ui_patch) = params.get("ui").and_then(Value::as_object) {
        if !ui_patch.is_empty() {
            let mut merged = match storage::read_optional_profile_state_domain(app, "ui")? {
                Some(Value::Object(existing)) => existing,
                _ => Map::new(),
            };
            for (k, v) in ui_patch {
                merged.insert(k.clone(), v.clone());
            }
            storage::write_profile_state_domain(app, "ui", &Value::Object(merged), None)?;
        }
    }

    if let Some(sessions) = params.get("sessions").and_then(Value::as_array) {
        for entry in sessions {
            let Some(state) = entry.get("state") else {
                continue;
            };
            if !state.is_object() {
                continue;
            }
            let host_id = entry
                .get("hostId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("local");
            write_partition_state(app, host_id, state)?;
        }
    }

    if let Some(hosts) = params.get("desktopRelays").and_then(Value::as_array) {
        for entry in hosts {
            let Some(raw_host_id) = entry.get("hostId").and_then(Value::as_str) else {
                continue;
            };
            let host_id = raw_host_id.trim();
            if host_id.is_empty() {
                continue;
            }
            let Some(relays) = entry.get("relayIdsByTabId").and_then(Value::as_object) else {
                continue;
            };
            let current = if host_id == "local" {
                storage::read_optional_profile_state_domain(app, "workspaceSession")?
            } else {
                storage::read_optional_profile_state_domain(app, "workspaceSessionsByHostId")?
                    .and_then(|value| value.get(host_id).cloned())
            };
            let mut merged = match current {
                Some(Value::Object(map)) => map,
                _ => Map::new(),
            };
            let mut remote_ids = merged
                .get("remoteSessionIdsByTabId")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut changed = false;
            if let Some(removed) = entry.get("removedTabIds").and_then(Value::as_array) {
                for tab_id in removed.iter().filter_map(Value::as_str) {
                    if remote_ids.remove(tab_id).is_some() {
                        changed = true;
                    }
                }
            }
            for (tab_id, relay_id) in relays {
                if remote_ids.get(tab_id) != Some(relay_id) {
                    remote_ids.insert(tab_id.clone(), relay_id.clone());
                    changed = true;
                }
            }
            if changed {
                merged.insert(
                    "remoteSessionIdsByTabId".to_string(),
                    Value::Object(remote_ids),
                );
                write_partition_state(app, host_id, &Value::Object(merged))?;
            }
        }
    }

    Ok(())
}

fn app_stage_before_unload_sync(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    let _guard = BEFORE_UNLOAD_LOCK
        .lock()
        .map_err(|_| "before-unload lock poisoned".to_string())?;
    let result = flush_before_unload_sync(ctx.app, &params);
    match result {
        Ok(()) => {
            set_last_before_unload_error(None);
            Ok(Value::Null)
        }
        Err(error) => {
            set_last_before_unload_error(Some(error.clone()));
            Err(error)
        }
    }
}

fn app_await_before_unload_checkpoint(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let _guard = BEFORE_UNLOAD_LOCK
        .lock()
        .map_err(|_| "before-unload lock poisoned".to_string())?;
    if let Some(lock) = LAST_BEFORE_UNLOAD_ERROR.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(error) = guard.as_ref() {
                return Err(error.clone());
            }
        }
    }
    Ok(Value::Null)
}

fn app_await_first_window_startup_services(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    // Non-destructive fail-open probe of daemon endpoint availability.
    if let Ok(user_data) = storage::user_data_dir(ctx.app) {
        let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
        let socket =
            daemon_client::daemon_socket_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
        let _ = daemon_client::probe_unix_endpoint(&socket);
    }
    Ok(Value::Null)
}

fn app_await_git_environment_startup_barrier(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let _ = GIT_ENV_BARRIER_WARMED.get_or_init(|| {
        Command::new("git")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    });
    Ok(Value::Null)
}

/// A persisted structured agent-session store needs its journal loaded before the daemon's
/// inventory is reconciled, like `prepareStructuredAgentSessionStartupRestorationOnce`.
fn profile_has_persisted_agent_sessions(profile_dir: &Path) -> bool {
    let current = profile_dir.join("agent-session-domain.db");
    let legacy = profile_dir.join("agent-session-journal.db");
    let database = if current.exists() { current } else { legacy };
    if !database.exists() {
        return false;
    }
    let Ok(conn) = rusqlite::Connection::open_with_flags(
        &database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ) else {
        // A database that cannot be read cannot say it is empty.
        return true;
    };
    let _ = conn.busy_timeout(std::time::Duration::from_millis(2_000));
    // A file that is not a database opens lazily; only a real schema read proves otherwise.
    if conn.prepare("SELECT name FROM sqlite_master LIMIT 1").is_err() {
        // A database that cannot be read cannot say it is empty.
        return true;
    }
    for table in ["agent_session_records", "agent_session_tabs"] {
        if let Ok(mut stmt) = conn.prepare(&format!("SELECT 1 FROM {table} LIMIT 1")) {
            if stmt.exists([]).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

fn app_prepare_terminal_startup_restoration(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    TERMINAL_STARTUP_PREPARED.store(true, Ordering::SeqCst);
    // The profile's journal is on disk before the app starts; the renderer's chat restore
    // reads it after this returns.
    let profile_dir = storage::profile_storage_dir(ctx.app)?;
    let structured = profile_has_persisted_agent_sessions(&profile_dir);
    Ok(json!({ "structuredAgentSessionsPersisted": structured }))
}

fn value_has_entries(value: &Value) -> bool {
    match value {
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => false,
    }
}

fn app_holds_structured_agent_sessions(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    for domain in ["nativeChatSessions", "agentSessions"] {
        if let Some(value) = storage::read_optional_profile_state_domain(ctx.app, domain)? {
            if value_has_entries(&value) {
                return Ok(Value::Bool(true));
            }
        }
    }
    Ok(Value::Bool(false))
}

fn app_recover_legacy_worker_terminals(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    // Tauri has no legacy Electron node-pty worker pool; daemon sessions reattach via `pty`.
    Ok(Value::Null)
}

fn is_startup_diagnostics_enabled() -> bool {
    std::env::var("ORCA_STARTUP_DIAGNOSTICS")
        .ok()
        .is_some_and(|raw| {
            let trimmed = raw.trim();
            !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
        })
}

fn app_startup_diagnostic(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if !is_startup_diagnostics_enabled() {
        return Ok(Value::Null);
    }
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    let event = params
        .get("event")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "app.startupDiagnostic requires an event name".to_string())?;
    let details = params.get("details").cloned().unwrap_or(Value::Null);

    let logs_dir = storage::user_data_dir(ctx.app)?.join("logs");
    std::fs::create_dir_all(&logs_dir)
        .map_err(|error| format!("create logs directory {}: {error}", logs_dir.display()))?;
    let log_path = logs_dir.join("startup-diagnostics.log");
    let line = json!({
        "ts": storage::now_millis(),
        "event": event,
        "details": details,
    });
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|error| format!("open startup diagnostics log: {error}"))?;
    writeln!(file, "{line}").map_err(|error| format!("write startup diagnostics log: {error}"))?;
    Ok(Value::Null)
}

fn parse_hitoolbox_input_source_id(plist_json: &Value) -> Option<String> {
    let selected = plist_json
        .get("AppleSelectedInputSources")
        .and_then(Value::as_array)?;
    for entry in selected {
        for key in ["Input Mode", "KeyboardLayout Name", "Bundle ID"] {
            if let Some(id) = entry
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(id.to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn read_plist_as_json(path: &Path) -> Option<Value> {
    if !path.is_file() {
        return None;
    }
    let output = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice::<Value>(&output.stdout).ok()
}

fn read_macos_input_source_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        let plist = PathBuf::from(home)
            .join("Library")
            .join("Preferences")
            .join("com.apple.HIToolbox.plist");
        let parsed = read_plist_as_json(&plist)?;
        parse_hitoolbox_input_source_id(&parsed)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

fn app_get_keyboard_input_source_id(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    match read_macos_input_source_id() {
        Some(id) => Ok(Value::String(id)),
        None => Ok(Value::Null),
    }
}

fn app_get_mac_symbolic_hotkeys_json(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let plist = PathBuf::from(home)
                .join("Library")
                .join("Preferences")
                .join("com.apple.symbolichotkeys.plist");
            if let Some(parsed) = read_plist_as_json(&plist) {
                return Ok(parsed);
            }
        }
    }
    Ok(Value::Null)
}

fn app_get_keyboard_layout_snapshot(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let Some(input_source_id) = read_macos_input_source_id() else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "inputSourceId": input_source_id,
        "layoutSourceId": input_source_id,
        "keyCharacters": {},
    }))
}

fn home_or_cwd_fallback() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn is_path_within_roots(candidate: &Path, roots: &[PathBuf]) -> bool {
    let Ok(canon_candidate) = std::fs::canonicalize(candidate) else {
        return false;
    };
    roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|canon_root| canon_candidate.starts_with(&canon_root))
            .unwrap_or(false)
    })
}

fn resolve_floating_cwd(
    candidate: Option<&str>,
    trusted_roots: Option<&[PathBuf]>,
    fallback: PathBuf,
) -> String {
    if let Some(raw) = candidate.map(str::trim).filter(|s| !s.is_empty()) {
        let path = PathBuf::from(raw);
        let dir = if path.is_dir() {
            Some(path)
        } else if path.is_file() {
            path.parent().map(Path::to_path_buf)
        } else {
            None
        };
        if let Some(resolved_dir) = dir {
            let allowed = trusted_roots
                .map(|roots| is_path_within_roots(&resolved_dir, roots))
                .unwrap_or(true);
            if allowed {
                return resolved_dir.to_string_lossy().to_string();
            }
        }
    }
    fallback.to_string_lossy().to_string()
}

fn app_get_floating_terminal_cwd(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let candidate = params
        .as_ref()
        .and_then(|v| v.get("path"))
        .and_then(Value::as_str);
    let require_trusted = params
        .as_ref()
        .and_then(|v| v.get("requireTrusted"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let trusted_roots = if require_trusted {
        Some(storage::allowed_local_fs_roots(ctx.app)?)
    } else {
        None
    };
    let resolved =
        resolve_floating_cwd(candidate, trusted_roots.as_deref(), home_or_cwd_fallback());
    Ok(Value::String(resolved))
}

fn floating_markdown_dir_for(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = storage::user_data_dir(app)?.join("floating-markdown");
    std::fs::create_dir_all(&dir).map_err(|error| {
        format!(
            "create floating markdown directory {}: {error}",
            dir.display()
        )
    })?;
    storage::authorize_runtime_fs_root(dir.clone());
    Ok(dir)
}

fn app_get_floating_markdown_directory(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let dir = floating_markdown_dir_for(ctx.app)?;
    Ok(Value::String(dir.to_string_lossy().to_string()))
}

fn build_markdown_document(path: &Path, base_dir: Option<&Path>) -> Value {
    let basename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| basename.clone());
    let relative_path = base_dir
        .and_then(|base| path.strip_prefix(base).ok())
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
        .filter(|rel| !rel.is_empty())
        .unwrap_or_else(|| basename.clone());
    json!({
        "filePath": path.to_string_lossy().to_string(),
        "relativePath": relative_path,
        "basename": basename,
        "name": name,
    })
}

fn app_pick_floating_markdown_document(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let default_dir = floating_markdown_dir_for(ctx.app)?;
    let default_dir_str = default_dir.to_string_lossy().to_string();
    let picked = os_dialogs::pick_files(
        "Open Markdown Document",
        &["md", "markdown", "mdx", "txt"],
        false,
        Some(&default_dir_str),
    )?;
    let Some(first) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let path = PathBuf::from(&first);
    if let Some(parent) = path.parent() {
        storage::authorize_runtime_fs_root(parent.to_path_buf());
    }
    Ok(build_markdown_document(&path, Some(&default_dir)))
}

fn app_pick_floating_workspace_directory(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let picked = os_dialogs::pick_directories("Select Floating Workspace Directory", false, None)?;
    let Some(first) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let path = PathBuf::from(&first);
    storage::authorize_runtime_fs_root(path.clone());
    floating_workspace::trust_directory(ctx.app, &first)?;
    Ok(Value::String(first))
}

fn is_valid_capture_id(capture_id: &str) -> bool {
    !capture_id.is_empty()
        && capture_id.len() <= 120
        && capture_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn write_desync_evidence_in_dir(
    base_dir: &Path,
    capture_id: &str,
    phase: &str,
    png_data_url: &str,
    metadata: Option<&Value>,
) -> Result<Value, String> {
    if !is_valid_capture_id(capture_id) {
        return Err("invalid captureId for terminal render desync evidence".to_string());
    }
    if phase != "corrupt" && phase != "healed" {
        return Err(format!("invalid evidence phase '{phase}'"));
    }
    let b64 = png_data_url
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(|| "pngDataUrl must be a base64 PNG data URL".to_string())?;
    let png_bytes = os_dialogs::decode_base64(b64)?;

    let capture_dir = base_dir.join(capture_id);
    std::fs::create_dir_all(&capture_dir).map_err(|error| {
        format!(
            "create evidence directory {}: {error}",
            capture_dir.display()
        )
    })?;

    let png_path = capture_dir.join(format!("{phase}.png"));
    std::fs::write(&png_path, &png_bytes)
        .map_err(|error| format!("write evidence PNG {}: {error}", png_path.display()))?;

    let metadata_path = match metadata {
        Some(meta) if !meta.is_null() => {
            let meta_path = capture_dir.join(format!("{phase}.json"));
            let json_bytes = serde_json::to_vec_pretty(meta)
                .map_err(|error| format!("serialize evidence metadata: {error}"))?;
            std::fs::write(&meta_path, &json_bytes).map_err(|error| {
                format!("write evidence metadata {}: {error}", meta_path.display())
            })?;
            Some(meta_path.to_string_lossy().to_string())
        }
        _ => None,
    };

    Ok(json!({
        "directory": capture_dir.to_string_lossy().to_string(),
        "pngPath": png_path.to_string_lossy().to_string(),
        "metadataPath": metadata_path,
    }))
}

fn app_write_terminal_render_desync_evidence(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params = params
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| "app.writeTerminalRenderDesyncEvidence requires args".to_string())?;
    let capture_id = params
        .get("captureId")
        .and_then(Value::as_str)
        .ok_or_else(|| "app.writeTerminalRenderDesyncEvidence requires captureId".to_string())?;
    let phase = params
        .get("phase")
        .and_then(Value::as_str)
        .ok_or_else(|| "app.writeTerminalRenderDesyncEvidence requires phase".to_string())?;
    let png_data_url = params
        .get("pngDataUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| "app.writeTerminalRenderDesyncEvidence requires pngDataUrl".to_string())?;
    let metadata = params.get("metadata");

    let base_dir = storage::user_data_dir(ctx.app)?
        .join("diagnostics")
        .join("terminal-render-desync");
    write_desync_evidence_in_dir(&base_dir, capture_id, phase, png_data_url, metadata)
}

pub const ROUTES: Routes = &[
    ("app.getIdentity", app_get_identity),
    ("app.getMacosUpgradeSupport", app_get_macos_upgrade_support),
    ("app.quit", app_quit),
    ("app.relaunch", app_restart),
    ("app.restart", app_restart),
    ("app.reload", app_reload),
    ("app.getSystemLocales", app_get_system_locales),
    (
        "app.isProfileStateSaveDelayed",
        app_is_profile_state_save_delayed,
    ),
    (
        "app.getWindowsAdministratorStatus",
        app_get_windows_administrator_status,
    ),
    ("app.restartAsAdministrator", app_restart_as_administrator),
    (
        "app.getFeatureWallAssetBaseUrl",
        app_get_feature_wall_asset_base_url,
    ),
    (
        "app.setWindowMaterialSuppressed",
        app_set_window_material_suppressed,
    ),
    ("app.stageBeforeUnloadSync", app_stage_before_unload_sync),
    (
        "app.awaitBeforeUnloadCheckpoint",
        app_await_before_unload_checkpoint,
    ),
    (
        "app.awaitFirstWindowStartupServices",
        app_await_first_window_startup_services,
    ),
    (
        "app.awaitGitEnvironmentStartupBarrier",
        app_await_git_environment_startup_barrier,
    ),
    (
        "app.prepareTerminalStartupRestoration",
        app_prepare_terminal_startup_restoration,
    ),
    (
        "app.holdsStructuredAgentSessions",
        app_holds_structured_agent_sessions,
    ),
    (
        "app.recoverLegacyWorkerTerminalsForRendererStartup",
        app_recover_legacy_worker_terminals,
    ),
    ("app.startupDiagnostic", app_startup_diagnostic),
    (
        "app.getKeyboardInputSourceId",
        app_get_keyboard_input_source_id,
    ),
    (
        "app.getMacSymbolicHotkeysJson",
        app_get_mac_symbolic_hotkeys_json,
    ),
    (
        "app.getKeyboardLayoutSnapshot",
        app_get_keyboard_layout_snapshot,
    ),
    ("app.getFloatingTerminalCwd", app_get_floating_terminal_cwd),
    (
        "app.getFloatingMarkdownDirectory",
        app_get_floating_markdown_directory,
    ),
    (
        "app.pickFloatingMarkdownDocument",
        app_pick_floating_markdown_document,
    ),
    (
        "app.pickFloatingWorkspaceDirectory",
        app_pick_floating_workspace_directory,
    ),
    (
        "app.writeTerminalRenderDesyncEvidence",
        app_write_terminal_render_desync_evidence,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desync_evidence_validates_capture_id_and_writes_files() {
        let base = std::env::temp_dir().join(format!(
            "orca_app_desync_{}",
            storage::random_uuid_v4().unwrap()
        ));
        let _ = std::fs::create_dir_all(&base);
        let valid_png_b64 = os_dialogs::encode_base64(b"\x89PNG\r\n\x1a\ntest");
        let valid_data_url = format!("data:image/png;base64,{valid_png_b64}");

        assert!(
            write_desync_evidence_in_dir(&base, "../bad", "corrupt", &valid_data_url, None)
                .is_err()
        );
        assert!(write_desync_evidence_in_dir(&base, "", "corrupt", &valid_data_url, None).is_err());
        let too_long = "a".repeat(121);
        assert!(
            write_desync_evidence_in_dir(&base, &too_long, "corrupt", &valid_data_url, None)
                .is_err()
        );
        assert!(
            write_desync_evidence_in_dir(&base, "cap-1", "unknown", &valid_data_url, None).is_err()
        );
        assert!(
            write_desync_evidence_in_dir(&base, "cap-1", "corrupt", "not-a-png", None).is_err()
        );

        let meta = json!({ "cols": 120, "rows": 40 });
        let out = write_desync_evidence_in_dir(
            &base,
            "cap_01-valid",
            "corrupt",
            &valid_data_url,
            Some(&meta),
        )
        .unwrap();
        let png_path = out["pngPath"].as_str().unwrap();
        let meta_path = out["metadataPath"].as_str().unwrap();
        assert_eq!(std::fs::read(png_path).unwrap(), b"\x89PNG\r\n\x1a\ntest");
        let parsed_meta: Value =
            serde_json::from_slice(&std::fs::read(meta_path).unwrap()).unwrap();
        assert_eq!(parsed_meta["cols"], 120);

        let healed =
            write_desync_evidence_in_dir(&base, "cap_01-valid", "healed", &valid_data_url, None)
                .unwrap();
        assert!(healed["metadataPath"].is_null());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_macos_hitoolbox_input_source_id() {
        let ime = json!({
            "AppleSelectedInputSources": [
                { "Input Mode": "com.apple.inputmethod.TCIM.Cangjie", "InputSourceKind": "Input Mode" }
            ]
        });
        assert_eq!(
            parse_hitoolbox_input_source_id(&ime).as_deref(),
            Some("com.apple.inputmethod.TCIM.Cangjie")
        );

        let layout = json!({
            "AppleSelectedInputSources": [
                { "KeyboardLayout Name": "U.S.", "InputSourceKind": "Keyboard Layout" }
            ]
        });
        assert_eq!(
            parse_hitoolbox_input_source_id(&layout).as_deref(),
            Some("U.S.")
        );

        let empty = json!({ "AppleSelectedInputSources": [] });
        assert_eq!(parse_hitoolbox_input_source_id(&empty), None);
    }

    #[test]
    fn resolves_floating_cwd_and_markdown_document() {
        let root = std::env::temp_dir().join(format!(
            "orca_app_cwd_{}",
            storage::random_uuid_v4().unwrap()
        ));
        let trusted = root.join("trusted");
        let untrusted = root.join("untrusted");
        let fallback = root.join("fallback");
        std::fs::create_dir_all(&trusted).unwrap();
        std::fs::create_dir_all(&untrusted).unwrap();
        std::fs::create_dir_all(&fallback).unwrap();
        let md_file = trusted.join("notes").join("hello.md");
        std::fs::create_dir_all(md_file.parent().unwrap()).unwrap();
        std::fs::write(&md_file, "# hello").unwrap();

        let resolved_from_file = resolve_floating_cwd(
            Some(md_file.to_str().unwrap()),
            Some(std::slice::from_ref(&trusted)),
            fallback.clone(),
        );
        assert_eq!(
            std::fs::canonicalize(&resolved_from_file).unwrap(),
            std::fs::canonicalize(md_file.parent().unwrap()).unwrap()
        );

        let rejected = resolve_floating_cwd(
            Some(untrusted.to_str().unwrap()),
            Some(std::slice::from_ref(&trusted)),
            fallback.clone(),
        );
        assert_eq!(PathBuf::from(rejected), fallback);

        let doc = build_markdown_document(&md_file, Some(&trusted));
        assert_eq!(doc["relativePath"], "notes/hello.md");
        assert_eq!(doc["basename"], "hello.md");
        assert_eq!(doc["name"], "hello");

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod terminal_startup_restoration_tests {
    use super::*;

    fn scratch_profile() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "orca-startup-restore-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn no_journal_means_nothing_to_restore() {
        let dir = scratch_profile();
        assert!(!profile_has_persisted_agent_sessions(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn journal_with_agent_rows_needs_restoration_but_an_empty_one_does_not() {
        let dir = scratch_profile();
        let db = dir.join("agent-session-journal.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE agent_session_records (id TEXT PRIMARY KEY);
             CREATE TABLE agent_session_tabs (id TEXT PRIMARY KEY);",
        )
        .unwrap();
        assert!(!profile_has_persisted_agent_sessions(&dir));
        conn.execute("INSERT INTO agent_session_records (id) VALUES ('s1')", [])
            .unwrap();
        drop(conn);
        assert!(profile_has_persisted_agent_sessions(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unreadable_journal_counts_as_persisted() {
        let dir = scratch_profile();
        std::fs::write(dir.join("agent-session-journal.db"), b"not a database").unwrap();
        assert!(profile_has_persisted_agent_sessions(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }
}
