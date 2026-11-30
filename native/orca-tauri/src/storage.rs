use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileIndex {
    #[serde(default)]
    active_profile_id: Option<String>,
}

/// Electron resolved userData to <appData>/orca; the host must read the same files or the
/// migration silently loses existing stats, settings and session state.
pub fn user_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("ORCA_USER_DATA_PATH") {
        let trimmed = path.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("orca"));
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
    let profile_id = active_profile_id(user_data)?;
    Ok(user_data
        .join("profiles")
        .join(profile_id)
        .join("profile-state.db"))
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
            format!(
                "create keybindings directory {}: {error}",
                parent.display()
            )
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
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("open profile state db {}: {error}", db_path.display()))?;

    let mut stmt = conn
        .prepare("SELECT payload FROM profile_state_documents WHERE domain = ?1")
        .map_err(|error| format!("prepare domain query ({domain}): {error}"))?;

    let payload: String = stmt
        .query_row([domain], |row| row.get(0))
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

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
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
        let is_legacy = raw.get("flowVersion").and_then(Value::as_i64) != Some(ONBOARDING_FLOW_VERSION);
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
