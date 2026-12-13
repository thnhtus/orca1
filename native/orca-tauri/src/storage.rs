use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::Manager;

static RUNTIME_ALLOWED_FS_ROOTS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();

pub fn authorize_runtime_fs_root(path: PathBuf) {
    if !path.is_absolute() {
        return;
    }
    let lock = RUNTIME_ALLOWED_FS_ROOTS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = lock.lock() {
        if !guard.contains(&path) {
            guard.push(path);
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileIndex {
    #[serde(default)]
    active_profile_id: Option<String>,
}

/// Resolves the canonical Electron userData directory without requiring an AppHandle (used by
/// the panic hook before Tauri finishes setup).
pub fn fallback_logs_dir() -> Option<PathBuf> {
    canonical_user_data_dir().map(|dir| dir.join("logs"))
}

fn canonical_user_data_dir() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ORCA_USER_DATA_PATH") {
        let trimmed = path.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("orca"),
        );
    }
    #[cfg(target_os = "windows")]
    if let Some(app_data) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(app_data).join("orca"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            let trimmed = xdg.to_string_lossy().trim().to_string();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed).join("orca"));
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Some(PathBuf::from(home).join(".config").join("orca"));
        }
    }
    None
}

/// Electron resolved userData to <appData>/orca; the host must read the same files or the
/// migration silently loses existing stats, settings and session state.
pub fn user_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(dir) = canonical_user_data_dir() {
        return Ok(dir);
    }
    app.path()
        .app_data_dir()
        .map_err(|error| format!("resolve app data directory: {error}"))
}

fn active_profile_id(user_data: &Path) -> Result<String, String> {
    let index_path = user_data.join("orca-profile-index.json");
    let contents = std::fs::read_to_string(&index_path)
        .map_err(|error| format!("read profile index {}: {error}", index_path.display()))?;
    let index: ProfileIndex = serde_json::from_str(&contents)
        .map_err(|error| format!("parse profile index {}: {error}", index_path.display()))?;
    index
        .active_profile_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("missing activeProfileId in {}", index_path.display()))
}

fn profile_state_db_path(user_data: &Path) -> Result<PathBuf, String> {
    Ok(profile_storage_dir_for(user_data)?.join("profile-state.db"))
}

/// Serializes all profile-state writers within this process. SQLite WAL already allows one
/// writer, but concurrent `BEGIN IMMEDIATE` from many `spawn_blocking` threads surfaces as
/// `SQLITE_BUSY`; a process-local mutex orders writers before they reach the database. Keyed by
/// db path so profile switches do not share a lock. Connections are short-lived per transaction.
static PROFILE_WRITER_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

fn profile_writer_lock(db_path: &Path) -> Arc<Mutex<()>> {
    let map = PROFILE_WRITER_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().expect("profile writer lock map poisoned");
    guard
        .entry(db_path.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Drops all cached writer locks. Connections themselves are short-lived and already closed at
/// the end of each transaction; this clears the per-path lock map on profile switch/shutdown so a
/// later profile does not accumulate stale entries. Callers must ensure no writer guard is held
/// (profile switch relaunches the app; shutdown happens after host connections stop).
pub fn clear_profile_writer_locks() {
    if let Some(map) = PROFILE_WRITER_LOCKS.get() {
        if let Ok(mut guard) = map.lock() {
            guard.clear();
        }
    }
}

/// How a profile-state connection will be used. Read-only connections never set WAL.
#[derive(Clone, Copy)]
enum ProfileDbMode {
    ReadOnly,
    ReadWrite,
}

/// Opens a profile-state SQLite connection with the shared busy-timeout and (for writers) WAL
/// pragmas. Centralizes the open/configure sequence so every call site behaves identically.
fn open_profile_connection(db_path: &Path, mode: ProfileDbMode) -> Result<Connection, String> {
    let conn = match mode {
        ProfileDbMode::ReadOnly => {
            Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        }
        ProfileDbMode::ReadWrite => Connection::open(db_path),
    }
    .map_err(|error| format!("open profile state db {}: {error}", db_path.display()))?;
    conn.busy_timeout(std::time::Duration::from_millis(5_000))
        .map_err(|error| format!("configure profile state db {}: {error}", db_path.display()))?;
    if matches!(mode, ProfileDbMode::ReadWrite) {
        let _ = conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;");
    }
    Ok(conn)
}

fn profile_storage_dir_for(user_data: &Path) -> Result<PathBuf, String> {
    let profile_id = active_profile_id(user_data)?;
    Ok(user_data.join("profiles").join(profile_id))
}

/// Sidecar files (workspace-space analysis snapshot, session blobs) live beside `profile-state.db`,
/// matching Electron's `dirname(dataFile)` profile directory.
pub fn profile_storage_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    profile_storage_dir_for(&user_data_dir(app)?)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeybindingsRead {
    pub path: String,
    pub exists: bool,
    pub document: Option<Value>,
    pub error: Option<String>,
}

pub fn keybindings_path() -> PathBuf {
    // Why: an override lets tests exercise the write path without touching the user's real config.
    if let Some(path) = std::env::var_os("ORCA_KEYBINDINGS_PATH") {
        let trimmed = path.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".orca").join("keybindings.json")
}

// Mirrors createEmptyDocument() in src/shared/keybindings/keybinding-document.ts.
fn empty_keybindings_document() -> Value {
    serde_json::json!({
        "version": 1,
        "keybindings": {},
        "platforms": { "darwin": {}, "linux": {}, "win32": {} }
    })
}

pub fn read_keybindings() -> KeybindingsRead {
    let path = keybindings_path();
    let display = path.display().to_string();
    if !path.exists() {
        // The Electron host parses a missing file as an empty document, not a read failure.
        return KeybindingsRead {
            path: display,
            exists: false,
            document: Some(empty_keybindings_document()),
            error: None,
        };
    }
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) => {
            return KeybindingsRead {
                path: display,
                exists: true,
                document: None,
                error: Some(format!("read keybindings {}: {error}", path.display())),
            }
        }
    };
    match serde_json::from_str::<Value>(&contents) {
        Ok(document) if document.is_object() => KeybindingsRead {
            path: display,
            exists: true,
            document: Some(document),
            error: None,
        },
        // The main process treats a non-object file as unreadable and never overwrites it.
        Ok(_) => KeybindingsRead {
            path: display,
            exists: true,
            document: None,
            error: Some("Keybindings file must contain a JSON object.".to_string()),
        },
        Err(error) => KeybindingsRead {
            path: display,
            exists: true,
            document: None,
            error: Some(error.to_string()),
        },
    }
}

/// Atomic replace: a partially written keybindings file would drop every user shortcut.
pub fn write_keybindings(document: &Value) -> Result<(), String> {
    let path = keybindings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            format!("create keybindings directory {}: {error}", parent.display())
        })?;
    }
    let serialized = serde_json::to_string_pretty(document)
        .map_err(|error| format!("serialize keybindings {}: {error}", path.display()))?;
    let temp_path = path.with_extension("json.tmp");
    std::fs::write(&temp_path, format!("{serialized}\n"))
        .map_err(|error| format!("write keybindings {}: {error}", temp_path.display()))?;
    std::fs::rename(&temp_path, &path)
        .map_err(|error| format!("replace keybindings {}: {error}", path.display()))
}

/// Reads one profile-state domain payload as raw JSON. The DB is authoritative; missing domains
/// must fail loudly so the bridge never invents settings or UI state.
pub fn read_profile_state_domain(app: &tauri::AppHandle, domain: &str) -> Result<Value, String> {
    let user_data = user_data_dir(app)?;
    let db_path = profile_state_db_path(&user_data)?;
    let conn = open_profile_connection(&db_path, ProfileDbMode::ReadOnly)?;

    let mut stmt = conn
        .prepare("SELECT payload FROM profile_state_documents WHERE domain = ?1")
        .map_err(|error| format!("prepare domain query ({domain}): {error}"))?;

    let payload: String =
        stmt.query_row([domain], |row| row.get(0))
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => {
                    format!(
                        "missing profile state domain '{domain}' in {}",
                        db_path.display()
                    )
                }
                other => format!("query profile state domain '{domain}': {other}"),
            })?;

    serde_json::from_str(&payload)
        .map_err(|error| format!("parse profile state domain '{domain}': {error}"))
}

/// Reads an optional profile-state domain, returning `Ok(None)` when the row does not exist yet.
pub fn read_optional_profile_state_domain(
    app: &tauri::AppHandle,
    domain: &str,
) -> Result<Option<Value>, String> {
    match read_profile_state_domain(app, domain) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.starts_with("missing profile state domain") => Ok(None),
        Err(error) => Err(error),
    }
}

/// Collects local filesystem roots authorized by the active profile (`settings.workspaceDir`,
/// local `repos`, `projectGroups`, `folderWorkspaces`, plus optional `ORCA_TAURI_EXTRA_FS_ROOTS`).
pub fn allowed_local_fs_roots(app: &tauri::AppHandle) -> Result<Vec<PathBuf>, String> {
    let mut roots = Vec::new();
    let push_if_abs = |roots: &mut Vec<PathBuf>, raw: Option<&str>| {
        if let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) {
            let path = PathBuf::from(text);
            if path.is_absolute() {
                roots.push(path);
            }
        }
    };

    if let Some(settings) = read_optional_profile_state_domain(app, "settings")? {
        push_if_abs(
            &mut roots,
            settings.get("workspaceDir").and_then(Value::as_str),
        );
    }

    if let Some(Value::Array(repos)) = read_optional_profile_state_domain(app, "repos")? {
        for repo in repos {
            let is_remote = repo
                .get("connectionId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            if !is_remote {
                push_if_abs(&mut roots, repo.get("path").and_then(Value::as_str));
            }
        }
    }

    if let Some(Value::Array(groups)) = read_optional_profile_state_domain(app, "projectGroups")? {
        for group in groups {
            let is_remote = group
                .get("connectionId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            if !is_remote {
                push_if_abs(&mut roots, group.get("parentPath").and_then(Value::as_str));
            }
        }
    }

    if let Some(Value::Array(folders)) =
        read_optional_profile_state_domain(app, "folderWorkspaces")?
    {
        for folder in folders {
            let is_remote = folder
                .get("connectionId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            if !is_remote {
                push_if_abs(&mut roots, folder.get("folderPath").and_then(Value::as_str));
            }
        }
    }

    if let Ok(extra) = std::env::var("ORCA_TAURI_EXTRA_FS_ROOTS") {
        for entry in std::env::split_paths(&extra) {
            if entry.is_absolute() {
                roots.push(entry);
            }
        }
    }

    if let Ok(user_data) = user_data_dir(app) {
        for subdir in ["floating-markdown", "pastes"] {
            let dir = user_data.join(subdir);
            if dir.is_absolute() {
                roots.push(dir);
            }
        }
    }

    if let Some(lock) = RUNTIME_ALLOWED_FS_ROOTS.get() {
        if let Ok(guard) = lock.lock() {
            for entry in guard.iter() {
                if entry.is_absolute() && !roots.contains(entry) {
                    roots.push(entry.clone());
                }
            }
        }
    }

    Ok(roots)
}

/// Mirrors Electron's revision fence: rows must never lead `profile_state_meta.revision`.
fn read_profile_state_revision(conn: &Connection) -> Result<u64, String> {
    let mut stmt = conn
        .prepare("SELECT value FROM profile_state_meta WHERE key = 'revision'")
        .map_err(|error| format!("prepare profile revision query: {error}"))?;
    let value: Option<String> =
        stmt.query_row([], |row| row.get(0))
            .map(Some)
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(format!("query profile revision: {other}")),
            })?;
    let Some(value) = value else {
        return Ok(0);
    };
    value
        .parse::<u64>()
        .map_err(|_| "profile state revision is invalid".to_string())
}

/// Electron hashes the exact payload text it writes, so the host must too (sha256 hex).
fn profile_state_payload_hash(payload: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(payload.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Writes one whole profile-state domain. `BEGIN IMMEDIATE` + the revision compare-and-swap keep a
/// stale host from clobbering a newer row, which is how Electron fences concurrent writers.
/// The fence is read inside the transaction, so an unfenced write is still serialized, just last.
pub fn write_profile_state_domain(
    app: &tauri::AppHandle,
    domain: &str,
    value: &Value,
    expected_revision: Option<u64>,
) -> Result<u64, String> {
    let user_data = user_data_dir(app)?;
    let db_path = profile_state_db_path(&user_data)?;
    let payload = serde_json::to_string(value)
        .map_err(|error| format!("serialize profile state domain '{domain}': {error}"))?;
    let content_hash = profile_state_payload_hash(&payload);
    let writer_lock = profile_writer_lock(&db_path);
    let writer_guard = writer_lock
        .lock()
        .map_err(|_| "profile writer lock poisoned".to_string())?;
    let result = {
        let conn = open_profile_connection(&db_path, ProfileDbMode::ReadWrite)?;
        conn.execute_batch("BEGIN IMMEDIATE")
            .map_err(|error| format!("begin profile state write: {error}"))?;
        let written = write_profile_state_domain_in_transaction(
            &conn,
            domain,
            &payload,
            &content_hash,
            expected_revision,
        );
        match written {
            Ok(revision) => {
                conn.execute_batch("COMMIT")
                    .map_err(|error| format!("commit profile state write: {error}"))?;
                Ok(revision)
            }
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    };
    drop(writer_guard);
    result
}

/// Writes several domains inside one transaction. A catalog delete spans `projectGroups`,
/// `repos` and `folderWorkspaces`, so a partial commit would leave the sidebar inconsistent.
pub fn write_profile_state_domains(
    app: &tauri::AppHandle,
    documents: &[(&str, &Value)],
) -> Result<u64, String> {
    let user_data = user_data_dir(app)?;
    let db_path = profile_state_db_path(&user_data)?;
    let mut encoded: Vec<(&str, String, String)> = Vec::with_capacity(documents.len());
    for (domain, value) in documents {
        let payload = serde_json::to_string(value)
            .map_err(|error| format!("serialize profile state domain '{domain}': {error}"))?;
        let content_hash = profile_state_payload_hash(&payload);
        encoded.push((domain, payload, content_hash));
    }
    let writer_lock = profile_writer_lock(&db_path);
    let writer_guard = writer_lock
        .lock()
        .map_err(|_| "profile writer lock poisoned".to_string())?;
    let result = {
        let conn = open_profile_connection(&db_path, ProfileDbMode::ReadWrite)?;
        conn.execute_batch("BEGIN IMMEDIATE")
            .map_err(|error| format!("begin profile state write: {error}"))?;
        let mut revision = 0;
        let mut failed: Option<String> = None;
        for (domain, payload, content_hash) in &encoded {
            match write_profile_state_domain_in_transaction(
                &conn,
                domain,
                payload,
                content_hash,
                None,
            ) {
                Ok(written) => revision = written,
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    failed = Some(error);
                    break;
                }
            }
        }
        match failed {
            Some(error) => Err(error),
            None => {
                conn.execute_batch("COMMIT")
                    .map_err(|error| format!("commit profile state write: {error}"))?;
                Ok(revision)
            }
        }
    };
    drop(writer_guard);
    result
}

fn write_profile_state_domain_in_transaction(
    conn: &Connection,
    domain: &str,
    payload: &str,
    content_hash: &str,
    expected_revision: Option<u64>,
) -> Result<u64, String> {
    let actual_revision = read_profile_state_revision(conn)?;
    if let Some(expected) = expected_revision {
        if expected != actual_revision {
            return Err(format!(
                "profile state revision conflict: expected {expected}, found {actual_revision}"
            ));
        }
    }
    let existing_revision: Option<i64> = conn
        .prepare("SELECT revision FROM profile_state_documents WHERE domain = ?1")
        .map_err(|error| format!("prepare domain revision query ({domain}): {error}"))?
        .query_row([domain], |row| row.get(0))
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(format!("query domain revision '{domain}': {other}")),
        })?;
    // A row from the future means the DB is already inconsistent; refuse instead of "fixing" it.
    if existing_revision.is_some_and(|revision| revision > 0 && revision as u64 > actual_revision) {
        return Err(format!(
            "profile state document revision exceeds profile revision: {domain}"
        ));
    }
    let next_revision = actual_revision + 1;
    conn.execute(
        "INSERT INTO profile_state_documents
         (domain, payload, domain_version, revision, updated_at, content_hash)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(domain) DO UPDATE SET
           payload = excluded.payload,
           domain_version = excluded.domain_version,
           revision = excluded.revision,
           updated_at = excluded.updated_at,
           content_hash = excluded.content_hash",
        rusqlite::params![
            domain,
            payload,
            PROFILE_STATE_DOCUMENT_VERSION,
            next_revision,
            now_millis(),
            content_hash
        ],
    )
    .map_err(|error| format!("write profile state domain '{domain}': {error}"))?;
    conn.execute(
        "INSERT INTO profile_state_meta (key, value) VALUES ('revision', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [next_revision.to_string()],
    )
    .map_err(|error| format!("write profile revision: {error}"))?;
    Ok(next_revision)
}

const PROFILE_STATE_DOCUMENT_VERSION: i64 = 1;

const ONBOARDING_FINAL_STEP: i64 = 5;
const ONBOARDING_FLOW_VERSION: i64 = 4;

/// Mirrors `normalizeLoadedOnboardingState` in
/// `src/main/persistence/applying-settings/onboarding-normalization.ts`: a stored payload is
/// clamped and merged over defaults, and a missing payload marks onboarding completed because it
/// belongs to an upgrade user who must not see the wizard again.
pub fn read_onboarding_state(app: &tauri::AppHandle) -> Result<Value, String> {
    let defaults = default_onboarding_state();
    match read_profile_state_domain(app, "onboarding") {
        Ok(stored) => Ok(normalize_onboarding_state(stored, defaults)),
        Err(error) if error.starts_with("missing profile state domain 'onboarding'") => {
            let mut upgraded = defaults;
            upgraded["closedAt"] = Value::from(now_millis());
            upgraded["outcome"] = Value::from("completed");
            upgraded["lastCompletedStep"] = Value::from(ONBOARDING_FINAL_STEP);
            Ok(upgraded)
        }
        Err(error) => Err(error),
    }
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Hyphenated lowercase v4 UUID, matching `createNonSecureContextUuid()`/`randomUUID()`.
pub fn random_uuid_v4() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| format!("generate uuid: {error}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn default_onboarding_state() -> Value {
    let mut checklist = serde_json::Map::new();
    for key in [
        "addedRepo",
        "choseAgent",
        "ranFirstAgent",
        "ranSecondAgentOnSameTask",
        "triedCmdJ",
        "shapedSidebar",
        "reviewedDiff",
        "openedPr",
        "addedFolder",
        "openedFile",
        "ranAgentOnFile",
        "dismissed",
    ] {
        checklist.insert(key.to_string(), Value::Bool(false));
    }
    serde_json::json!({
        "flowVersion": ONBOARDING_FLOW_VERSION,
        "closedAt": Value::Null,
        "outcome": Value::Null,
        "lastCompletedStep": -1,
        "checklist": Value::Object(checklist),
    })
}

fn normalize_onboarding_state(stored: Value, mut merged: Value) -> Value {
    let Some(raw) = stored.as_object() else {
        return merged;
    };

    if let Some(closed_at) = raw.get("closedAt") {
        match closed_at {
            Value::Null => merged["closedAt"] = Value::Null,
            // Nonfinite timestamps serialize to null and would reopen the wizard.
            Value::Number(number) if number.as_f64().is_some_and(|value| value >= 0.0) => {
                merged["closedAt"] = closed_at.clone();
            }
            _ => {}
        }
    }

    match raw.get("outcome") {
        Some(Value::String(outcome)) if outcome == "completed" || outcome == "dismissed" => {
            merged["outcome"] = Value::String(outcome.clone());
        }
        Some(Value::Null) => merged["outcome"] = Value::Null,
        _ => {}
    }

    if let Some(flow_version) = raw
        .get("flowVersion")
        .and_then(Value::as_i64)
        .filter(|version| (1..=ONBOARDING_FLOW_VERSION).contains(version))
    {
        merged["flowVersion"] = Value::from(flow_version);
    }

    if let Some(step) = raw.get("lastCompletedStep").and_then(Value::as_i64) {
        let is_legacy =
            raw.get("flowVersion").and_then(Value::as_i64) != Some(ONBOARDING_FLOW_VERSION);
        let normalized = if is_legacy && step >= 0 {
            remap_legacy_onboarding_step(step, raw)
        } else {
            step
        };
        if step >= -1 && normalized <= ONBOARDING_FINAL_STEP {
            merged["lastCompletedStep"] = Value::from(normalized);
        }
    }

    if let (Some(Value::Object(checklist)), Some(Value::Object(target))) =
        (raw.get("checklist"), merged.get_mut("checklist"))
    {
        // Partial updates must not reset omitted items; only keys present in defaults count.
        for (key, value) in checklist {
            if let Value::Bool(flag) = value {
                if target.contains_key(key) {
                    target.insert(key.clone(), Value::Bool(*flag));
                }
            }
        }
    }

    merged["flowVersion"] = Value::from(ONBOARDING_FLOW_VERSION);

    // Recover closure from the outcome so a corrupt timestamp cannot reopen onboarding.
    if !merged["closedAt"].is_number() && !merged["outcome"].is_null() {
        merged["closedAt"] = Value::from(now_millis());
    }

    merged
}

fn remap_legacy_onboarding_step(step: i64, raw: &serde_json::Map<String, Value>) -> i64 {
    let outcome_completed = raw.get("outcome").and_then(Value::as_str) == Some("completed");
    if outcome_completed && step >= 4 {
        return ONBOARDING_FINAL_STEP;
    }
    match raw.get("flowVersion").and_then(Value::as_i64) {
        // v3 step 4 meant notifications, before the Windows terminal step was inserted.
        Some(3) => step.min(4),
        // v2 step 4 was agent setup, before integrations replaced it.
        Some(2) => match step {
            3 => 2,
            _ if step >= 4 => 3,
            other => other,
        },
        _ => match step {
            3 | 4 => 2,
            _ if step >= 5 => 3,
            other => other,
        },
    }
}

const DEFAULT_LOCAL_PROFILE_ID: &str = "local-default";
const DEFAULT_LOCAL_PROFILE_NAME: &str = "Personal";
const PRODUCTION_API_BASE_URL: &str = "https://login.onorca.dev";
const PRODUCTION_CLIENT_ID: &str = "orca-desktop";

/// Mirrors getOrcaProfileListState() in src/main/orca-profiles/profile-index-store.ts.
pub fn read_orca_profiles(app: &tauri::AppHandle) -> Result<Value, String> {
    let user_data = user_data_dir(app)?;
    let index = load_or_create_profile_index(&user_data)?;
    let multi_profile_ui = std::env::var("ORCA_MULTI_PROFILE_UI").is_ok_and(|value| value == "1");
    Ok(serde_json::json!({
        "activeProfileId": index.active_profile_id,
        "profiles": index.profiles,
        "multiProfileUi": multi_profile_ui,
    }))
}

fn write_profile_index_atomic(user_data: &Path, index: &LoadedProfileIndex) -> Result<(), String> {
    std::fs::create_dir_all(user_data)
        .map_err(|error| format!("create user data dir {}: {error}", user_data.display()))?;
    let index_path = user_data.join("orca-profile-index.json");
    let backup_path = index_path.with_extension("json.bak");
    if index_path.exists() {
        let _ = std::fs::copy(&index_path, &backup_path);
    }
    let payload = serde_json::json!({
        "schemaVersion": 1,
        "activeProfileId": index.active_profile_id,
        "profiles": index.profiles,
    });
    let serialized = serde_json::to_string_pretty(&payload)
        .map_err(|error| format!("serialize profile index: {error}"))?;
    let tmp_path = index_path.with_extension("json.tmp");
    std::fs::write(&tmp_path, format!("{serialized}\n"))
        .map_err(|error| format!("write profile index {}: {error}", tmp_path.display()))?;
    std::fs::rename(&tmp_path, &index_path)
        .map_err(|error| format!("replace profile index {}: {error}", index_path.display()))
}

fn profile_initials(name: &str) -> String {
    let mut chars = name
        .split_whitespace()
        .filter_map(|part| part.chars().next())
        .map(|ch| ch.to_ascii_uppercase())
        .take(2)
        .collect::<String>();
    if chars.is_empty() {
        chars.push('P');
    }
    chars
}

fn random_profile_id() -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|error| format!("generate profile id: {error}"))?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("local-{hex}"))
}

pub fn create_local_orca_profile(
    app: &tauri::AppHandle,
    requested_name: Option<&str>,
) -> Result<Value, String> {
    let user_data = user_data_dir(app)?;
    let mut index = load_or_create_profile_index(&user_data)?;
    let name = requested_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Profile {}", index.profiles.len() + 1));
    let id = random_profile_id()?;
    let now = now_millis();
    let profile = serde_json::json!({
        "id": id,
        "name": name,
        "avatar": { "kind": "initials", "initials": profile_initials(&name), "color": "neutral" },
        "kind": "local",
        "createdAt": now,
        "updatedAt": now,
        "lastOpenedAt": now,
    });
    let profile_dir = user_data.join("profiles").join(&id);
    std::fs::create_dir_all(&profile_dir)
        .map_err(|error| format!("create profile dir {}: {error}", profile_dir.display()))?;
    index.profiles.push(profile.clone());
    write_profile_index_atomic(&user_data, &index)?;
    Ok(serde_json::json!({
        "profile": profile,
        "activeProfileId": index.active_profile_id,
        "profiles": index.profiles,
    }))
}

pub fn switch_active_orca_profile(
    app: &tauri::AppHandle,
    profile_id: &str,
) -> Result<Value, String> {
    let trimmed = profile_id.trim();
    if !is_safe_profile_id(trimmed) {
        return Err("invalid_orca_profile_id".to_string());
    }
    let user_data = user_data_dir(app)?;
    let mut index = load_or_create_profile_index(&user_data)?;
    if index.active_profile_id == trimmed {
        return Ok(serde_json::json!({ "status": "already-active" }));
    }
    let now = now_millis();
    let Some(target) = index
        .profiles
        .iter_mut()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(trimmed))
    else {
        return Err(format!("profile '{trimmed}' not found"));
    };
    target["lastOpenedAt"] = Value::from(now);
    target["updatedAt"] = Value::from(now);
    index.active_profile_id = trimmed.to_string();
    write_profile_index_atomic(&user_data, &index)?;
    clear_profile_writer_locks();
    Ok(serde_json::json!({ "status": "relaunching" }))
}

fn trim_non_empty(raw: Option<&str>) -> String {
    raw.map(str::trim).unwrap_or_default().to_string()
}

fn normalize_repo_comparison_path(raw: &str) -> String {
    let trimmed = raw.trim().replace('\\', "/");
    let stripped = trimmed.trim_end_matches('/');
    let out = if stripped.is_empty() && trimmed.starts_with('/') {
        "/"
    } else {
        stripped
    };
    if cfg!(windows) {
        out.to_ascii_lowercase()
    } else {
        out.to_string()
    }
}

fn repo_execution_host_id(repo: &Value) -> String {
    let conn = trim_non_empty(repo.get("connectionId").and_then(Value::as_str));
    if !conn.is_empty() {
        return format!("ssh:{conn}");
    }
    let explicit = trim_non_empty(repo.get("executionHostId").and_then(Value::as_str));
    if !explicit.is_empty() {
        explicit
    } else {
        "local".to_string()
    }
}

fn repo_physical_key(repo: &Value) -> String {
    let host_id = repo_execution_host_id(repo);
    let conn = trim_non_empty(repo.get("connectionId").and_then(Value::as_str));
    let path = repo.get("path").and_then(Value::as_str).unwrap_or("");
    format!(
        "{host_id}\0{conn}\0{}",
        normalize_repo_comparison_path(path)
    )
}

fn read_repos_for_profile_dir(profile_dir: &Path) -> Result<Vec<Value>, String> {
    let db_path = profile_dir.join("profile-state.db");
    if db_path.exists() {
        let conn = open_profile_connection(&db_path, ProfileDbMode::ReadOnly)?;
        if let Ok(mut stmt) =
            conn.prepare("SELECT payload FROM profile_state_documents WHERE domain = 'repos'")
        {
            if let Ok(payload) = stmt.query_row([], |row| row.get::<_, String>(0)) {
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&payload) {
                    return Ok(items);
                }
            }
        }
        return Ok(Vec::new());
    }
    let json_path = profile_dir.join("orca-state.json");
    if json_path.exists() {
        let raw = std::fs::read_to_string(&json_path)
            .map_err(|error| format!("read {}: {error}", json_path.display()))?;
        if let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&raw) {
            if let Some(Value::Array(items)) = root.get("repos") {
                return Ok(items.clone());
            }
        }
    }
    Ok(Vec::new())
}

pub(crate) fn find_orca_profile_projects_in_dir(
    user_data: &Path,
    path: &str,
    connection_id: Option<&str>,
    execution_host_id: Option<&str>,
    exclude_profile_id: Option<&str>,
) -> Result<Value, String> {
    let trimmed_path = path.trim();
    if trimmed_path.is_empty() {
        return Err("invalid_orca_profile_project_path".to_string());
    }
    let exclude = exclude_profile_id.map(str::trim).filter(|s| !s.is_empty());
    let candidate = serde_json::json!({
        "path": trimmed_path,
        "connectionId": connection_id.map(str::trim).filter(|s| !s.is_empty()),
        "executionHostId": execution_host_id.map(str::trim).filter(|s| !s.is_empty()),
    });
    let candidate_key = repo_physical_key(&candidate);
    let index = load_or_create_profile_index(user_data)?;
    let mut projects = Vec::new();
    for profile in index.profiles {
        let Some(profile_id) = profile.get("id").and_then(Value::as_str) else {
            continue;
        };
        if exclude == Some(profile_id) {
            continue;
        }
        let profile_name = profile
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Personal");
        let profile_kind = profile
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("local");
        let profile_dir = user_data.join("profiles").join(profile_id);
        let repos = read_repos_for_profile_dir(&profile_dir)?;
        for repo in repos {
            if repo_physical_key(&repo) != candidate_key {
                continue;
            }
            let Some(repo_id) = repo.get("id").and_then(Value::as_str) else {
                continue;
            };
            let repo_path = repo.get("path").and_then(Value::as_str).unwrap_or("");
            let repo_name = repo
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(repo_path);
            projects.push(serde_json::json!({
                "profileId": profile_id,
                "profileName": profile_name,
                "profileKind": profile_kind,
                "repoId": repo_id,
                "repoName": repo_name,
            }));
        }
    }
    Ok(serde_json::json!({ "projects": projects }))
}

pub fn find_orca_profile_projects_by_path(
    app: &tauri::AppHandle,
    path: &str,
    connection_id: Option<&str>,
    execution_host_id: Option<&str>,
    exclude_profile_id: Option<&str>,
) -> Result<Value, String> {
    let user_data = user_data_dir(app)?;
    find_orca_profile_projects_in_dir(
        &user_data,
        path,
        connection_id,
        execution_host_id,
        exclude_profile_id,
    )
}

/// Mirrors getOrcaProfileAuthStatusFromProfile() in
/// src/main/orca-profiles/cloud-auth/profile-cloud-auth-status.ts. Every branch that Electron
/// reports must be reported here too, including the ones that mean "sign in again".
pub fn read_orca_profile_auth_status(app: &tauri::AppHandle) -> Result<Value, String> {
    let user_data = user_data_dir(app)?;
    let index = load_or_create_profile_index(&user_data)?;
    let profile = index
        .profiles
        .iter()
        .find(|profile| profile["id"] == index.active_profile_id.clone())
        .ok_or_else(|| {
            format!(
                "active profile {} is missing from the index",
                index.active_profile_id
            )
        })?;
    let active_profile_id = index.active_profile_id.clone();
    let (configured, setup_message) = cloud_auth_config();
    let Some(cloud) = profile.get("cloud").filter(|cloud| !cloud.is_null()) else {
        return Ok(serde_json::json!({
            "activeProfileId": active_profile_id,
            "configured": configured,
            "state": if configured { "local" } else { "unconfigured" },
            "persistence": "none",
            "setupMessage": setup_message,
        }));
    };
    // Why: `setupMessage` is omitted rather than null so the renderer sees the same optional field.
    let mut base = serde_json::Map::new();
    base.insert(
        "activeProfileId".into(),
        Value::from(active_profile_id.clone()),
    );
    base.insert("configured".into(), Value::Bool(configured));
    base.insert("cloud".into(), cloud.clone());

    let session = read_cloud_session(&active_profile_id, &user_data);
    if !configured {
        base.insert("state".into(), Value::from("unconfigured"));
        base.insert("persistence".into(), Value::from(session.persistence));
        if let Some(error) = session.error {
            base.insert("credentialError".into(), Value::from(error));
        }
        base.insert(
            "setupMessage".into(),
            Value::from(setup_message.unwrap_or_default()),
        );
        return Ok(Value::Object(base));
    }
    if session.status == SessionStatus::Found {
        // Electron compares the saved identity with the profile; a mismatch forces a re-sign-in.
        let cloud_user = cloud.get("userId").and_then(Value::as_str);
        let session_user = session.identity_user_id.as_deref();
        let belongs = cloud_user.is_none() || session_user.is_none() || cloud_user == session_user;
        if !belongs {
            base.insert("state".into(), Value::from("reconnect-required"));
            base.insert("persistence".into(), Value::from("none"));
            base.insert(
                "credentialError".into(),
                Value::from(
                    "The saved sign-in belongs to a different Orca account. Sign in again.",
                ),
            );
            return Ok(Value::Object(base));
        }
        base.insert("state".into(), Value::from("connected"));
        base.insert("persistence".into(), Value::from(session.persistence));
        if let Some(organizations) = session.organizations {
            base.insert("organizations".into(), organizations);
        }
        if let Some(capabilities) = session.capabilities {
            base.insert("capabilities".into(), capabilities);
        }
        return Ok(Value::Object(base));
    }
    base.insert("state".into(), Value::from("reconnect-required"));
    base.insert("persistence".into(), Value::from("none"));
    if let Some(error) = session.error {
        base.insert("credentialError".into(), Value::from(error));
    }
    Ok(Value::Object(base))
}

struct LoadedProfileIndex {
    active_profile_id: String,
    profiles: Vec<Value>,
}

/// Mirrors normalizeProfileIndex/createInitialProfileIndex. A profile id becomes a path segment,
/// so an id that would escape the profiles directory must be rejected, not sanitized.
fn is_safe_profile_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn normalized_profile(value: &Value) -> Option<Value> {
    let object = value.as_object()?;
    let id = object.get("id")?.as_str()?;
    if !is_safe_profile_id(id) {
        return None;
    }
    let name = object.get("name")?.as_str()?;
    if name.is_empty() {
        return None;
    }
    let avatar = object.get("avatar")?.as_object()?;
    if avatar.get("kind")?.as_str()? != "initials" || avatar.get("color")?.as_str()? != "neutral" {
        return None;
    }
    avatar.get("initials")?.as_str()?;
    let kind = object.get("kind")?.as_str()?;
    if kind != "local" && kind != "cloud-linked" {
        return None;
    }
    for key in ["createdAt", "updatedAt", "lastOpenedAt"] {
        object.get(key)?.as_f64()?;
    }
    match object.get("cloud") {
        None | Some(Value::Null) => {}
        Some(cloud) if cloud.is_object() => {}
        Some(_) => return None,
    }
    Some(value.clone())
}

fn normalize_profile_index(raw: &Value) -> Option<LoadedProfileIndex> {
    let object = raw.as_object()?;
    let files = object.get("profiles")?.as_array()?;
    // Drops every profile; a single bad entry must not discard the whole index.
    let profiles: Vec<Value> = files.iter().filter_map(normalized_profile).collect();
    let requested = object.get("activeProfileId").and_then(Value::as_str);
    let active_profile_id = requested
        .filter(|id| profiles.iter().any(|profile| profile["id"] == *id))
        .map(str::to_string)
        .or_else(|| {
            profiles
                .first()
                .and_then(|profile| profile["id"].as_str())
                .map(str::to_string)
        })?;
    Some(LoadedProfileIndex {
        active_profile_id,
        profiles,
    })
}

fn read_profile_index_file(path: &Path) -> Option<LoadedProfileIndex> {
    let contents = std::fs::read_to_string(path).ok()?;
    let raw: Value = serde_json::from_str(&contents).ok()?;
    normalize_profile_index(&raw)
}

fn load_or_create_profile_index(user_data: &Path) -> Result<LoadedProfileIndex, String> {
    let index_path = user_data.join("orca-profile-index.json");
    // Recover from the backup rather than orphaning other profiles by resetting a corrupt index.
    if let Some(index) = read_profile_index_file(&index_path)
        .or_else(|| read_profile_index_file(&index_path.with_extension("json.bak")))
    {
        return Ok(index);
    }
    if index_path.exists() || index_path.with_extension("json.bak").exists() {
        return Err(format!(
            "Could not read active profile index {}",
            index_path.display()
        ));
    }
    Ok(LoadedProfileIndex {
        active_profile_id: DEFAULT_LOCAL_PROFILE_ID.to_string(),
        profiles: vec![default_local_profile(now_millis())],
    })
}

/// Mirrors createDefaultLocalOrcaProfile() in src/shared/orca-profiles/orca-profiles.ts.
fn default_local_profile(now: u64) -> Value {
    serde_json::json!({
        "id": DEFAULT_LOCAL_PROFILE_ID,
        "name": DEFAULT_LOCAL_PROFILE_NAME,
        "avatar": { "kind": "initials", "initials": "P", "color": "neutral" },
        "kind": "local",
        "createdAt": now,
        "updatedAt": now,
        "lastOpenedAt": now,
    })
}

/// Mirrors getOrcaCloudAuthConfig()/isOrcaCloudDevAuthEnabled(). The packaged host has the
/// production endpoints baked in, exactly like a packaged Electron build.
fn cloud_auth_config() -> (bool, Option<String>) {
    let packaged = !cfg!(debug_assertions);
    let api_base_url = std::env::var("ORCA_CLOUD_API_URL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| packaged.then(|| PRODUCTION_API_BASE_URL.to_string()));
    let client_id = std::env::var("ORCA_CLOUD_CLIENT_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| packaged.then(|| PRODUCTION_CLIENT_ID.to_string()));
    let dev_auth = !packaged
        && std::env::var("ORCA_CLOUD_DEV_AUTH").is_ok_and(|value| value == "1")
        && std::env::var("NODE_ENV").map_or(true, |value| value != "production");
    let configured = (api_base_url.is_some() && client_id.is_some()) || dev_auth;
    let setup_message =
        (!configured).then(|| "Orca Cloud sign-in is not configured for this build.".to_string());
    (configured, setup_message)
}

#[derive(Clone, Copy, PartialEq)]
enum SessionStatus {
    Missing,
    Found,
    Unreadable,
}

struct CloudSessionRead {
    status: SessionStatus,
    persistence: &'static str,
    identity_user_id: Option<String>,
    organizations: Option<Value>,
    capabilities: Option<Value>,
    error: Option<String>,
}

/// Mirrors decodeStoredOrcaCloudSession(). An OS-keychain sealed session cannot be opened by the
/// Rust host yet, and reporting it as unreadable is the only honest answer until D3 lands.
fn read_cloud_session(profile_id: &str, user_data: &Path) -> CloudSessionRead {
    let missing = CloudSessionRead {
        status: SessionStatus::Missing,
        persistence: "none",
        identity_user_id: None,
        organizations: None,
        capabilities: None,
        error: None,
    };
    let path = user_data
        .join("profiles")
        .join(profile_id)
        .join("account-session.json.enc");
    let Ok(contents) = std::fs::read_to_string(&path) else {
        return missing;
    };
    // A sealed session is present but undecryptable here — Electron's `decrypt-failed`, which the
    // status logic maps to reconnect-required. Reporting it as found would fake a live sign-in.
    let sealed = |error: &str| CloudSessionRead {
        status: SessionStatus::Unreadable,
        persistence: "none",
        identity_user_id: None,
        organizations: None,
        capabilities: None,
        error: Some(error.to_string()),
    };
    let Ok(document) = serde_json::from_str::<Value>(&contents) else {
        return CloudSessionRead {
            status: SessionStatus::Unreadable,
            persistence: "none",
            identity_user_id: None,
            organizations: None,
            capabilities: None,
            error: Some("Cannot read the saved Orca account session: the read failed.".into()),
        };
    };
    let format = document
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match format {
        "electron-safe-storage-v1" => sealed(
            "The saved Orca account session is sealed by the Electron build. Sign in again on this host.",
        ),
        "orcad-host-key-v1" => sealed(
            "This Orca account sign-in was saved by Orca's headless server. Sign in again here.",
        ),
        "dev-plaintext-v1" => {
            let session = document.get("session").cloned().unwrap_or(Value::Null);
            if !session.is_object() {
                return sealed("Invalid saved session.");
            }
            CloudSessionRead {
                status: SessionStatus::Found,
                persistence: "dev-plaintext",
                identity_user_id: session
                    .pointer("/identity/userId")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                organizations: session.get("organizations").cloned(),
                capabilities: session.get("capabilities").cloned(),
                error: None,
            }
        }
        _ => CloudSessionRead {
            status: SessionStatus::Unreadable,
            persistence: "none",
            identity_user_id: None,
            organizations: None,
            capabilities: None,
            error: Some("Unsupported session format.".into()),
        },
    }
}

#[cfg(test)]
mod profile_connection_tests {
    use super::*;

    fn temp_db() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orca-storage-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("profile-state.db")
    }

    #[test]
    fn read_only_open_missing_db_fails() {
        let path = temp_db().join("does-not-exist.db");
        let result = open_profile_connection(&path, ProfileDbMode::ReadOnly);
        assert!(result.is_err());
    }

    #[test]
    fn read_write_round_trip_and_wal() {
        let path = temp_db();
        let _ = std::fs::remove_file(&path);
        let conn = open_profile_connection(&path, ProfileDbMode::ReadWrite).unwrap();
        conn.execute_batch(
            "CREATE TABLE profile_state_documents (domain TEXT PRIMARY KEY, payload TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 0);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO profile_state_documents (domain, payload, revision) VALUES (?1, ?2, 1)",
            rusqlite::params!["test", "\"ok\""],
        )
        .unwrap();
        drop(conn);

        let reader = open_profile_connection(&path, ProfileDbMode::ReadOnly).unwrap();
        let payload: String = reader
            .query_row(
                "SELECT payload FROM profile_state_documents WHERE domain = 'test'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(payload, "\"ok\"");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }
}

#[cfg(test)]
mod writer_serialization_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn writer_db() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orca-writer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile-state.db");
        let _ = std::fs::remove_file(&path);
        {
            let conn = open_profile_connection(&path, ProfileDbMode::ReadWrite).unwrap();
            conn.execute_batch(
                "CREATE TABLE profile_state_documents (domain TEXT PRIMARY KEY, payload TEXT NOT NULL, content_hash TEXT NOT NULL DEFAULT '', revision INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE profile_state_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
            )
            .unwrap();
        }
        path
    }

    #[test]
    fn concurrent_writers_serialize_without_busy() {
        let path = writer_db();
        let next_revision = Arc::new(AtomicU64::new(1));
        let mut handles = Vec::new();
        for i in 0..12 {
            let path = path.clone();
            let rev = Arc::clone(&next_revision);
            handles.push(std::thread::spawn(move || {
                let lock = profile_writer_lock(&path);
                let _guard = lock.lock().unwrap();
                let conn = open_profile_connection(&path, ProfileDbMode::ReadWrite).unwrap();
                conn.execute_batch("BEGIN IMMEDIATE").unwrap();
                let revision = rev.fetch_add(1, Ordering::SeqCst) + 1;
                conn.execute(
                    "INSERT INTO profile_state_documents (domain, payload, content_hash, revision)
                     VALUES (?1, ?2, 'h', ?3)
                     ON CONFLICT(domain) DO UPDATE SET payload=excluded.payload, revision=excluded.revision",
                    rusqlite::params![format!("d{i}"), format!("\"v{i}\""), revision as i64],
                )
                .unwrap();
                conn.execute_batch("COMMIT").unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let conn = open_profile_connection(&path, ProfileDbMode::ReadOnly).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM profile_state_documents", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 12);
        let _ = std::fs::remove_file(&path);
    }
}
