use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;
use tauri::Emitter;

// Why: the domain is one row holding every repo's presets, so read-modify-write must not interleave
// with another host_call on a different thread.
static PRESETS_WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SparsePreset {
    id: String,
    repo_id: String,
    name: String,
    directories: Vec<String>,
    created_at: f64,
    updated_at: f64,
}

fn failure(code: &str) -> Value {
    // Mirrors SPARSE_PRESET_FAILURE_COPY in src/shared/worktree/creation/sparse-preset-failure.ts.
    let message = match code {
        "name_required" => "Preset name is required.",
        "name_too_long" => "Preset name is too long.",
        "directories_required" => "Preset must have at least one directory.",
        _ => "Preset directories must be repo-relative paths.",
    };
    serde_json::json!({ "errorCode": code, "error": message })
}

fn required_str(params: &Value, key: &str, method: &str) -> Result<String, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{method} requires {key}"))
}

fn repo_exists(ctx: &Ctx<'_>, repo_id: &str) -> Result<bool, String> {
    let repos = storage::read_profile_state_domain(ctx.app, "repos")?;
    let Some(rows) = repos.as_array() else {
        return Ok(false);
    };
    Ok(rows
        .iter()
        .any(|row| row.get("id").and_then(Value::as_str) == Some(repo_id)))
}

fn read_presets_map(ctx: &Ctx<'_>) -> Result<serde_json::Map<String, Value>, String> {
    match storage::read_profile_state_domain(ctx.app, "sparsePresetsByRepo") {
        Ok(Value::Object(map)) => Ok(map),
        // A fresh profile has no row yet; Electron starts from an empty map too.
        Ok(_) => Ok(serde_json::Map::new()),
        Err(error) if error.starts_with("missing profile state domain 'sparsePresetsByRepo'") => {
            Ok(serde_json::Map::new())
        }
        Err(error) => Err(error),
    }
}

// Parsing failures must surface: dropping an unreadable preset would delete user data on next write.
fn read_repo_presets(
    map: &serde_json::Map<String, Value>,
    repo_id: &str,
) -> Result<Vec<SparsePreset>, String> {
    match map.get(repo_id) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("parse sparse presets for repo '{repo_id}': {error}")),
    }
}

fn write_repo_presets(
    ctx: &Ctx<'_>,
    map: &mut serde_json::Map<String, Value>,
    repo_id: &str,
    presets: &[SparsePreset],
) -> Result<(), String> {
    map.insert(
        repo_id.to_string(),
        serde_json::to_value(presets)
            .map_err(|error| format!("serialize sparse presets for repo '{repo_id}': {error}"))?,
    );
    storage::write_profile_state_domain(
        ctx.app,
        "sparsePresetsByRepo",
        &Value::Object(map.clone()),
        None,
    )?;
    let _ = ctx
        .window
        .emit("host:sparsePresets:changed", serde_json::json!({ "repoId": repo_id }));
    Ok(())
}

fn normalize_name(name: &str) -> Result<String, Value> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(failure("name_required"));
    }
    // JS String.length counts UTF-16 code units, so an emoji is two characters there too.
    if trimmed.encode_utf16().count() > 80 {
        return Err(failure("name_too_long"));
    }
    Ok(trimmed.to_string())
}

fn is_absolute_sparse_path(entry: &str) -> bool {
    if entry.starts_with('/') || entry.starts_with('\\') {
        return true;
    }
    let bytes = entry.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_directories(directories: &[Value]) -> Result<Vec<String>, Value> {
    // Mirrors normalizeSparseDirectories in src/main/ipc/repos/sparse-checkout-directories.ts.
    let mut seen = std::collections::HashSet::new();
    let mut normalized = Vec::new();
    for directory in directories {
        let Some(raw) = directory.as_str() else {
            return Err(failure("directories_invalid"));
        };
        let trimmed = raw.trim();
        if is_absolute_sparse_path(trimmed) {
            return Err(failure("directories_invalid"));
        }
        let slashed = trimmed.replace('\\', "/");
        let entry = slashed.trim_matches('/').to_string();
        if entry.is_empty() || entry == "." {
            continue;
        }
        if entry.split('/').any(|segment| segment == "..") {
            return Err(failure("directories_invalid"));
        }
        if seen.insert(entry.clone()) {
            normalized.push(entry);
        }
    }
    if normalized.is_empty() {
        return Err(failure("directories_required"));
    }
    Ok(normalized)
}

fn random_uuid_v4() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| format!("generate preset id: {error}"))?;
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

fn now_millis() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as f64)
        .unwrap_or(0.0)
}

fn sparse_presets_list(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or(Value::Null);
    let repo_id = required_str(&params, "repoId", "sparsePresets.list")?;
    let map = read_presets_map(ctx)?;
    to_host_value(read_repo_presets(&map, &repo_id)?)
}

fn sparse_presets_save(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "sparsePresets.save requires params".to_string())?;
    let repo_id = required_str(&params, "repoId", "sparsePresets.save")?;
    if !repo_exists(ctx, &repo_id)? {
        return Err(format!("Repo \"{repo_id}\" not found"));
    }
    let name = match normalize_name(params.get("name").and_then(Value::as_str).unwrap_or("")) {
        Ok(name) => name,
        // Validation failures are a typed result, not a transport error, exactly as in Electron.
        Err(failure) => return Ok(failure),
    };
    let directories = match normalize_directories(
        params
            .get("directories")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default(),
    ) {
        Ok(directories) => directories,
        Err(failure) => return Ok(failure),
    };

    let _guard = PRESETS_WRITE_LOCK
        .lock()
        .map_err(|_| "sparse preset write lock poisoned".to_string())?;
    let mut map = read_presets_map(ctx)?;
    let mut presets = read_repo_presets(&map, &repo_id)?;
    let now = now_millis();
    let requested_id = params.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());

    let saved = match requested_id
        .and_then(|id| presets.iter().position(|preset| preset.id == id))
    {
        Some(index) => {
            let existing = &mut presets[index];
            existing.name = name;
            existing.directories = directories;
            existing.updated_at = now;
            existing.clone()
        }
        None => {
            let preset = SparsePreset {
                id: match requested_id {
                    Some(id) => id.to_string(),
                    None => random_uuid_v4()?,
                },
                repo_id: repo_id.clone(),
                name,
                directories,
                created_at: now,
                updated_at: now,
            };
            presets.push(preset.clone());
            preset
        }
    };

    write_repo_presets(ctx, &mut map, &repo_id, &presets)?;
    to_host_value(saved)
}

fn sparse_presets_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "sparsePresets.remove requires params".to_string())?;
    let repo_id = required_str(&params, "repoId", "sparsePresets.remove")?;
    if !repo_exists(ctx, &repo_id)? {
        return Err(format!("Repo \"{repo_id}\" not found"));
    }
    let preset_id = required_str(&params, "presetId", "sparsePresets.remove")?;

    let _guard = PRESETS_WRITE_LOCK
        .lock()
        .map_err(|_| "sparse preset write lock poisoned".to_string())?;
    let mut map = read_presets_map(ctx)?;
    let mut presets = read_repo_presets(&map, &repo_id)?;
    presets.retain(|preset| preset.id != preset_id);
    write_repo_presets(ctx, &mut map, &repo_id, &presets)?;
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("sparsePresets.list", sparse_presets_list),
    ("sparsePresets.save", sparse_presets_save),
    ("sparsePresets.remove", sparse_presets_remove),
];

#[cfg(test)]
mod tests {
    use super::*;

    // Why: these paths decide what a sparse checkout writes, so a traversal slip is a security bug.
    #[test]
    fn normalize_directories_rejects_absolute_and_parent_paths() {
        for raw in ["/etc", "\\Windows", "C:/Users", "src/../../etc", "src/.."] {
            let error = normalize_directories(&[serde_json::json!(raw)])
                .expect_err(&format!("{raw} must be rejected"));
            assert_eq!(error["errorCode"], "directories_invalid", "input: {raw}");
        }
    }

    #[test]
    fn normalize_directories_canonicalizes_like_electron() {
        let normalized = normalize_directories(&[
            serde_json::json!(" src/a/ "),
            serde_json::json!("src\\a"),
            serde_json::json!("./"),
            serde_json::json!(""),
            serde_json::json!("docs"),
        ])
        .expect("valid directories");
        assert_eq!(normalized, vec!["src/a".to_string(), "docs".to_string()]);
    }

    #[test]
    fn normalize_directories_requires_a_surviving_entry() {
        let error = normalize_directories(&[serde_json::json!("."), serde_json::json!("  ")])
            .expect_err("empty result must be rejected");
        assert_eq!(error["errorCode"], "directories_required");
    }

    #[test]
    fn normalize_name_matches_js_utf16_length() {
        assert_eq!(normalize_name("  keep me  ").unwrap(), "keep me");
        assert_eq!(
            normalize_name("   ").unwrap_err()["errorCode"],
            "name_required"
        );
        // 41 emoji = 82 UTF-16 units in JS, so Electron rejects it too.
        let emoji = "😀".repeat(41);
        assert_eq!(
            normalize_name(&emoji).unwrap_err()["errorCode"],
            "name_too_long"
        );
        assert!(normalize_name(&"😀".repeat(40)).is_ok());
    }

    #[test]
    fn random_uuid_v4_is_lowercase_hyphenated_v4() {
        let first = random_uuid_v4().unwrap();
        let second = random_uuid_v4().unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 36);
        let groups: Vec<usize> = first.split('-').map(str::len).collect();
        assert_eq!(groups, vec![8, 4, 4, 4, 12]);
        assert_eq!(&first[14..15], "4");
        assert!(matches!(&first[19..20], "8" | "9" | "a" | "b"));
        assert_eq!(first, first.to_lowercase());
    }
}
