//! Trusted floating-workspace directories. Only a host directory picker may grant one, so the
//! renderer can never widen the filesystem roots the floating terminal starts in.

use crate::storage;
use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

const SETTINGS_DOMAIN: &str = "settings";
const TRUSTED_KEY: &str = "floatingTerminalTrustedCwds";

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `~` and `~/x` expand against home; anything else is resolved as given (relative paths join home,
/// matching Electron's `resolveFloatingWorkspacePath`).
fn resolve_input(raw: &str, home: &Path) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home.to_path_buf();
    }
    let relative = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"));
    let base = match relative {
        Some(rest) => home.join(rest),
        None => PathBuf::from(trimmed),
    };
    normalize_lexically(&base, home)
}

/// Lexical normalization keeps the entry's spelling stable without touching the disk; links are
/// deliberately not resolved here so a trusted folder swapped for a link cannot re-point its trust.
fn normalize_lexically(path: &Path, home: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.is_absolute() {
        out
    } else {
        home.join(out)
    }
}

/// The on-disk spelling of an accessible directory, used for new grants only.
fn canonical_accessible_dir(path: &Path) -> Option<PathBuf> {
    let canonical = std::fs::canonicalize(path).ok()?;
    std::fs::metadata(&canonical)
        .ok()?
        .is_dir()
        .then_some(canonical)
}

fn trusted_entries(settings: Option<&Value>, home: &Path) -> Vec<String> {
    let Some(items) = settings
        .and_then(|doc| doc.get(TRUSTED_KEY))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut seen = Vec::new();
    for entry in items {
        let Some(text) = entry.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let normalized = resolve_input(text, home).to_string_lossy().to_string();
        if !seen.contains(&normalized) {
            seen.push(normalized);
        }
    }
    seen
}

fn is_trusted(dir: &Path, trusted: &[String]) -> bool {
    trusted
        .iter()
        .any(|entry| Path::new(entry).as_os_str() == dir.as_os_str())
}

fn read_settings(app: &tauri::AppHandle) -> Result<Option<Value>, String> {
    storage::read_optional_profile_state_domain(app, SETTINGS_DOMAIN)
}

/// Adds `dir` to the trusted list and persists it. Returns the canonical directory that was granted,
/// or `None` when the directory is not accessible.
pub fn trust_directory(app: &tauri::AppHandle, dir: &str) -> Result<Option<String>, String> {
    let home = home_dir();
    if dir.trim().is_empty() {
        return Ok(None);
    }
    let Some(canonical) = canonical_accessible_dir(&resolve_input(dir, &home)) else {
        return Ok(None);
    };
    let canonical_text = canonical.to_string_lossy().to_string();
    let existing = read_settings(app)?;
    let mut trusted = trusted_entries(existing.as_ref(), &home);
    if trusted.contains(&canonical_text) {
        return Ok(Some(canonical_text));
    }
    trusted.push(canonical_text.clone());

    let mut document = match existing {
        Some(Value::Object(map)) => Value::Object(map),
        _ => Value::Object(Map::new()),
    };
    if let Some(map) = document.as_object_mut() {
        map.insert(
            TRUSTED_KEY.to_string(),
            Value::Array(trusted.into_iter().map(Value::String).collect()),
        );
    }
    storage::write_profile_state_domain(app, SETTINGS_DOMAIN, &document, None)?;
    Ok(Some(canonical_text))
}

/// A configured floating cwd is kept only when it is a trusted directory (or the `~` shorthand).
/// Anything else clears to the app-owned default, like Electron's settings sanitizer.
pub fn sanitize_configured_cwd(app: &tauri::AppHandle, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "~" {
        return Ok(trimmed.to_string());
    }
    let home = home_dir();
    let trusted = trusted_entries(read_settings(app)?.as_ref(), &home);
    let Some(canonical) = canonical_accessible_dir(&resolve_input(trimmed, &home)) else {
        return Ok(String::new());
    };
    Ok(if is_trusted(&canonical, &trusted) {
        canonical.to_string_lossy().to_string()
    } else {
        String::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home_and_keeps_spelling_without_following_links() {
        let home = PathBuf::from("/home/tester");
        assert_eq!(resolve_input("~", &home), home);
        assert_eq!(
            resolve_input("~/work/../notes", &home),
            PathBuf::from("/home/tester/notes")
        );
        assert_eq!(resolve_input("/abs/dir", &home), PathBuf::from("/abs/dir"));
        assert_eq!(
            resolve_input("relative", &home),
            PathBuf::from("/home/tester/relative")
        );
    }

    #[test]
    fn trusted_entries_drop_blanks_and_duplicates() {
        let home = PathBuf::from("/home/tester");
        let settings = serde_json::json!({
            "floatingTerminalTrustedCwds": ["~/a", "  ", "/home/tester/a", "/b", 7]
        });
        let entries = trusted_entries(Some(&settings), &home);
        assert_eq!(entries, vec!["/home/tester/a", "/b"]);
    }

    #[test]
    fn trust_grant_appends_canonical_dir_once() {
        let root = std::env::temp_dir().join(format!(
            "orca_floating_trust_{}",
            storage::random_uuid_v4().unwrap()
        ));
        let dir = root.join("workspace");
        std::fs::create_dir_all(&dir).unwrap();
        let canonical = std::fs::canonicalize(&dir).unwrap();
        let trusted = trusted_entries(None, &home_dir());
        assert!(!is_trusted(&canonical, &trusted));
        let mut granted = trusted.clone();
        granted.push(canonical.to_string_lossy().to_string());
        assert!(is_trusted(&canonical, &granted));
        assert!(canonical_accessible_dir(&root.join("missing")).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
