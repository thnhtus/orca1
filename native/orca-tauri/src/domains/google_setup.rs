use super::api::{to_host_value, Ctx, Routes};
use crate::os_dialogs;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

const MAX_GOOGLE_FILE_BYTES: u64 = 1_000_000;
static WATCH_CANCELLED: AtomicBool = AtomicBool::new(false);

fn downloads_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    let downloads = home.join("Downloads");
    downloads.is_dir().then_some(downloads)
}

fn read_client_secret_text(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read file: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_GOOGLE_FILE_BYTES {
        return Err("Invalid Google OAuth key file".to_string());
    }
    std::fs::read_to_string(path).map_err(|e| format!("Could not read file: {e}"))
}

pub(crate) fn is_client_secret_json_name(name: &str) -> bool {
    name.starts_with("client_secret") && name.ends_with(".json")
}

fn google_setup_pick_client_file(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let default_dir = downloads_dir().map(|p| p.to_string_lossy().into_owned());
    let picked = os_dialogs::pick_files(
        "Choose Google OAuth client file",
        &["json"],
        false,
        default_dir.as_deref(),
    )?;
    let Some(first) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    match read_client_secret_text(Path::new(&first)) {
        Ok(text) => Ok(json!({ "ok": true, "text": text })),
        Err(message) => Ok(json!({ "ok": false, "message": message })),
    }
}

fn google_setup_save_app_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Bool(false));
    };
    let text = params.get("text").and_then(Value::as_str).unwrap_or("");
    let raw_name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("google-setup.json");
    let safe_name: String = raw_name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == ':' {
                '_'
            } else {
                c
            }
        })
        .collect();
    let default_dir = downloads_dir().map(|p| p.to_string_lossy().into_owned());
    let Some(dest) = os_dialogs::save_file(
        "Save Google setup file",
        default_dir.as_deref(),
        Some(&safe_name),
    )?
    else {
        return Ok(Value::Bool(false));
    };
    std::fs::write(&dest, text.as_bytes()).map_err(|e| format!("write {dest}: {e}"))?;
    Ok(Value::Bool(true))
}

fn newest_key_since(dir: &Path, since_ms: u64) -> Option<(String, String, u64)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(u64, String, String)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_client_secret_json_name(&name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_GOOGLE_FILE_BYTES {
            continue;
        }
        let mod_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if mod_ms < since_ms {
            continue;
        }
        if best.as_ref().is_none_or(|(best_ms, _, _)| mod_ms > *best_ms) {
            if let Ok(text) = std::fs::read_to_string(&path) {
                best = Some((mod_ms, name, text));
            }
        }
    }
    best.map(|(ms, name, text)| (name, text, ms))
}

fn google_setup_watch_downloads(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(dir) = downloads_dir() else {
        return Ok(json!({
            "ok": false,
            "message": "Downloads folder could not be found.",
            "unwatchable": true
        }));
    };
    WATCH_CANCELLED.store(false, Ordering::SeqCst);
    let started_ms = crate::storage::now_millis();
    for _ in 0..120 {
        if WATCH_CANCELLED.load(Ordering::SeqCst) {
            return Ok(json!({
                "ok": false,
                "message": "Cancelled watching Downloads."
            }));
        }
        if let Some((_, text, _)) = newest_key_since(&dir, started_ms) {
            return Ok(json!({ "ok": true, "text": text }));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Ok(json!({
        "ok": false,
        "message": "Timed out waiting for client_secret JSON in Downloads."
    }))
}

fn google_setup_stop_watching_downloads(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    WATCH_CANCELLED.store(true, Ordering::SeqCst);
    Ok(Value::Null)
}

fn google_setup_find_downloaded_key(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(dir) = downloads_dir() else {
        return Ok(Value::Null);
    };
    let since = params
        .as_ref()
        .and_then(|v| v.get("since"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let found = newest_key_since(&dir, since).map(|(name, text, modified_at)| {
        json!({
            "name": name,
            "text": text,
            "modifiedAt": modified_at,
        })
    });
    to_host_value(found)
}

pub const ROUTES: Routes = &[
    ("googleSetup.pickClientFile", google_setup_pick_client_file),
    ("googleSetup.saveAppFile", google_setup_save_app_file),
    ("googleSetup.watchDownloads", google_setup_watch_downloads),
    (
        "googleSetup.stopWatchingDownloads",
        google_setup_stop_watching_downloads,
    ),
    (
        "googleSetup.findDownloadedKey",
        google_setup_find_downloaded_key,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_google_client_secret_filenames() {
        assert!(is_client_secret_json_name("client_secret_12345.json"));
        assert!(!is_client_secret_json_name("credentials.json"));
        assert!(!is_client_secret_json_name("client_secret.txt"));
    }
}
