use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PetFileRequest {
    id: String,
    file_name: String,
    #[serde(default)]
    kind: Option<String>,
}

/// Storage IDs are main-generated UUIDs (`8-4-4-4-12` hex); rejecting anything else keeps the
/// ID safe as a path segment.
fn is_safe_pet_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    bytes.iter().enumerate().all(|(index, &byte)| {
        if matches!(index, 8 | 13 | 18 | 23) {
            byte == b'-'
        } else {
            byte.is_ascii_hexdigit()
        }
    })
}

/// Only a single plain filename segment is allowed (no separators or dot-segments).
fn is_safe_file_name(file_name: &str) -> bool {
    !file_name.is_empty()
        && file_name != "."
        && file_name != ".."
        && !file_name.contains('/')
        && !file_name.contains('\\')
        && !file_name.contains('\0')
}

fn pets_dir(user_data: &Path) -> PathBuf {
    // Preserves uploaded pets across the sidekicks-to-pets rename (matches pet-storage-paths.ts).
    user_data.join("sidekicks").join("custom")
}

fn resolve_pet_file(root: &Path, id: &str, file_name: &str, kind: &str) -> Option<PathBuf> {
    if !is_safe_pet_id(id) || !is_safe_file_name(file_name) {
        return None;
    }
    match kind {
        "bundle" => Some(root.join(id).join(file_name)),
        "image" => {
            if !file_name.starts_with(&format!("{id}.")) {
                return None;
            }
            Some(root.join(file_name))
        }
        _ => None,
    }
}

fn parse_request(params: Option<serde_json::Value>, method: &str) -> Result<PetFileRequest, String> {
    let value = params.ok_or_else(|| format!("Invalid {method} arguments"))?;
    let request: PetFileRequest =
        serde_json::from_value(value).map_err(|_| format!("Invalid {method} arguments"))?;
    if let Some(kind) = request.kind.as_deref() {
        if kind != "image" && kind != "bundle" {
            return Err(format!("Invalid {method} arguments"));
        }
    }
    Ok(request)
}

fn pet_read(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let request = parse_request(params, "pet:read")?;
    let kind = request.kind.as_deref().unwrap_or("image");
    let root = pets_dir(&storage::user_data_dir(ctx.app)?);
    let Some(path) = resolve_pet_file(&root, &request.id, &request.file_name, kind) else {
        return Ok(serde_json::Value::Null);
    };
    match std::fs::read(&path) {
        Ok(bytes) => to_host_value(bytes),
        Err(_) => Ok(serde_json::Value::Null),
    }
}

fn pet_delete(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let request = parse_request(params, "pet:delete")?;
    if !is_safe_pet_id(&request.id) {
        return Ok(serde_json::Value::Null);
    }
    let kind = request.kind.as_deref().unwrap_or("image");
    let root = pets_dir(&storage::user_data_dir(ctx.app)?);
    if kind == "bundle" {
        let target = root.join(&request.id);
        let _ = std::fs::remove_dir_all(target);
        return Ok(serde_json::Value::Null);
    }
    if let Some(path) = resolve_pet_file(&root, &request.id, &request.file_name, "image") {
        let _ = std::fs::remove_file(path);
    }
    Ok(serde_json::Value::Null)
}

pub const ROUTES: Routes = &[("pet.read", pet_read), ("pet.delete", pet_delete)];

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_ID: &str = "12345678-1234-4abc-9def-1234567890ab";

    #[test]
    fn rejects_non_uuid_and_traversal_paths() {
        let root = Path::new("/tmp/orca/sidekicks/custom");
        assert!(resolve_pet_file(root, "../escape", "x.png", "image").is_none());
        assert!(resolve_pet_file(root, VALID_ID, "../secret.png", "image").is_none());
        assert!(resolve_pet_file(root, VALID_ID, "other-id.png", "image").is_none());
        assert!(resolve_pet_file(root, VALID_ID, "..", "bundle").is_none());
        assert!(resolve_pet_file(root, VALID_ID, "sub/sprite.png", "bundle").is_none());
    }

    #[test]
    fn resolves_valid_image_and_bundle_paths() {
        let root = Path::new("/tmp/orca/sidekicks/custom");
        assert_eq!(
            resolve_pet_file(root, VALID_ID, &format!("{VALID_ID}.png"), "image"),
            Some(root.join(format!("{VALID_ID}.png")))
        );
        assert_eq!(
            resolve_pet_file(root, VALID_ID, "sheet.png", "bundle"),
            Some(root.join(VALID_ID).join("sheet.png"))
        );
    }
}
