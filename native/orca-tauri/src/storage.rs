use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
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
