use super::api::{to_host_value, Ctx, Routes};
use crate::{os_dialogs, storage};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

const MAX_PET_IMPORT_BYTES: u64 = 10 * 1024 * 1024;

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

pub fn classify_pet_image_ext(path: &Path) -> Option<(&'static str, &'static str)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some((".png", "image/png")),
        "jpg" | "jpeg" => Some((".jpg", "image/jpeg")),
        "gif" => Some((".gif", "image/gif")),
        "webp" => Some((".webp", "image/webp")),
        "svg" => Some((".svg", "image/svg+xml")),
        _ => None,
    }
}

pub fn validate_bundle_manifest_path(raw: &str) -> Result<PathBuf, (&'static str, &'static str)> {
    let trimmed = raw.trim();
    let p = Path::new(trimmed);
    if trimmed.is_empty() || p.is_absolute() || trimmed.contains('\\') && Path::new(trimmed).is_absolute() {
        return Err((
            "sheetPathNotRelative",
            "spritesheetPath must be relative to the bundle.",
        ));
    }
    if trimmed == "." {
        return Err((
            "sheetPathIsRoot",
            "spritesheetPath must point to a file, not the bundle root.",
        ));
    }
    let mut normalized = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => normalized.push(seg),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(("sheetPathEscapes", "spritesheetPath escapes the bundle."));
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err((
            "sheetPathIsRoot",
            "spritesheetPath must point to a file, not the bundle root.",
        ));
    }
    Ok(normalized)
}

fn pet_failure(code: &str, message: &str) -> Value {
    json!({
        "ok": false,
        "error": message,
        "errorCode": code,
    })
}

fn pet_import(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files(
        "Pick pet",
        &["png", "jpg", "jpeg", "gif", "webp", "svg"],
        false,
        None,
    )?;
    let Some(src_str) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let src = Path::new(&src_str);
    let Some((ext, mime_type)) = classify_pet_image_ext(src) else {
        return Ok(pet_failure(
            "unsupportedFile",
            "Unsupported file. Pick a PNG, APNG, JPG, GIF, WebP, or SVG.",
        ));
    };
    let Ok(meta) = std::fs::metadata(src) else {
        return Ok(pet_failure(
            "fileUnreadable",
            "Could not read the selected file.",
        ));
    };
    if !meta.is_file() {
        return Ok(pet_failure("notAFile", "Selected path is not a file"));
    }
    if meta.len() > MAX_PET_IMPORT_BYTES {
        return Ok(pet_failure(
            "fileTooLarge",
            "File is too large. Max is 10 MB.",
        ));
    }

    let dir = pets_dir(&storage::user_data_dir(ctx.app)?);
    if std::fs::create_dir_all(&dir).is_err() {
        return Ok(pet_failure("saveFailed", "Could not save the pet."));
    }
    let id = storage::random_uuid_v4()?;
    let file_name = format!("{id}{ext}");
    let dest = dir.join(&file_name);
    if std::fs::copy(src, &dest).is_err() {
        let _ = std::fs::remove_file(&dest);
        return Ok(pet_failure("saveFailed", "Could not save the pet."));
    }

    let label = src
        .file_stem()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect::<String>())
        .unwrap_or_else(|| "Custom pet".to_string());

    Ok(json!({
        "id": id,
        "label": label,
        "fileName": file_name,
        "mimeType": mime_type,
        "kind": "image",
    }))
}

fn pet_import_bundle(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_directories("Pick pet bundle", false, None)?;
    let Some(bundle_dir_str) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let bundle_dir = Path::new(&bundle_dir_str);
    let manifest_path = bundle_dir.join("pet.json");
    let Ok(manifest_lstat) = std::fs::symlink_metadata(&manifest_path) else {
        return Ok(pet_failure("manifestMissing", "Bundle is missing pet.json."));
    };
    if manifest_lstat.file_type().is_symlink() {
        return Ok(pet_failure(
            "manifestSymlink",
            "pet.json must not be a symlink.",
        ));
    }
    let Ok(manifest_raw) = std::fs::read_to_string(&manifest_path) else {
        return Ok(pet_failure(
            "pathUnreadable",
            "Could not read the selected path.",
        ));
    };
    let Ok(manifest) = serde_json::from_str::<Value>(&manifest_raw) else {
        return Ok(pet_failure("manifestInvalid", "pet.json is invalid."));
    };
    let Some(sheet_rel_raw) = manifest.get("spritesheetPath").and_then(Value::as_str) else {
        return Ok(pet_failure("manifestInvalid", "pet.json is invalid."));
    };
    let rel_sheet = match validate_bundle_manifest_path(sheet_rel_raw) {
        Ok(p) => p,
        Err((code, msg)) => return Ok(pet_failure(code, msg)),
    };
    let src_sheet = bundle_dir.join(&rel_sheet);
    let Ok(sheet_lstat) = std::fs::symlink_metadata(&src_sheet) else {
        return Ok(pet_failure("sheetNotFound", "Spritesheet file not found."));
    };
    if sheet_lstat.file_type().is_symlink() {
        return Ok(pet_failure(
            "sheetSymlink",
            "spritesheet must not be a symlink.",
        ));
    }
    if !sheet_lstat.is_file() {
        return Ok(pet_failure(
            "sheetNotAFile",
            "Spritesheet path is not a file.",
        ));
    }
    if sheet_lstat.len() > MAX_PET_IMPORT_BYTES {
        return Ok(pet_failure("sheetTooLarge", "Spritesheet is too large."));
    }
    let Some((ext, mime_type)) = classify_pet_image_ext(&src_sheet) else {
        return Ok(pet_failure(
            "sheetUnsupportedType",
            "Spritesheet must be a PNG, APNG, JPG, GIF, or WebP.",
        ));
    };
    if mime_type == "image/svg+xml" {
        return Ok(pet_failure(
            "sheetUnsupportedType",
            "Spritesheet must be a PNG, APNG, JPG, GIF, or WebP.",
        ));
    }

    let id = storage::random_uuid_v4()?;
    let dest_dir = pets_dir(&storage::user_data_dir(ctx.app)?).join(&id);
    if std::fs::create_dir_all(&dest_dir).is_err() {
        return Ok(pet_failure(
            "bundleSaveFailed",
            "Could not save the pet bundle.",
        ));
    }
    let sheet_file_name = format!("spritesheet{ext}");
    if std::fs::copy(&manifest_path, dest_dir.join("pet.json")).is_err()
        || std::fs::copy(&src_sheet, dest_dir.join(&sheet_file_name)).is_err()
    {
        let _ = std::fs::remove_dir_all(&dest_dir);
        return Ok(pet_failure(
            "bundleSaveFailed",
            "Could not save the pet bundle.",
        ));
    }

    let label = manifest
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect::<String>())
        .unwrap_or_else(|| "Pet bundle".to_string());

    Ok(json!({
        "id": id,
        "label": label,
        "fileName": sheet_file_name,
        "mimeType": mime_type,
        "kind": "bundle",
    }))
}

fn parse_request(params: Option<Value>, method: &str) -> Result<PetFileRequest, String> {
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

fn pet_read(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let request = parse_request(params, "pet:read")?;
    let kind = request.kind.as_deref().unwrap_or("image");
    let root = pets_dir(&storage::user_data_dir(ctx.app)?);
    let Some(path) = resolve_pet_file(&root, &request.id, &request.file_name, kind) else {
        return Ok(Value::Null);
    };
    match std::fs::read(&path) {
        Ok(bytes) => to_host_value(bytes),
        Err(_) => Ok(Value::Null),
    }
}

fn pet_delete(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let request = parse_request(params, "pet:delete")?;
    if !is_safe_pet_id(&request.id) {
        return Ok(Value::Null);
    }
    let kind = request.kind.as_deref().unwrap_or("image");
    let root = pets_dir(&storage::user_data_dir(ctx.app)?);
    if kind == "bundle" {
        let target = root.join(&request.id);
        let _ = std::fs::remove_dir_all(target);
        return Ok(Value::Null);
    }
    if let Some(path) = resolve_pet_file(&root, &request.id, &request.file_name, "image") {
        let _ = std::fs::remove_file(path);
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("pet.import", pet_import),
    ("pet.importPetBundle", pet_import_bundle),
    ("pet.read", pet_read),
    ("pet.delete", pet_delete),
];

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

    #[test]
    fn classifies_pet_extensions_and_validates_bundle_sheet_paths() {
        assert_eq!(
            classify_pet_image_ext(Path::new("cat.PNG")),
            Some((".png", "image/png"))
        );
        assert_eq!(classify_pet_image_ext(Path::new("bad.exe")), None);
        assert_eq!(
            validate_bundle_manifest_path("assets/sheet.png"),
            Ok(PathBuf::from("assets/sheet.png"))
        );
        assert_eq!(
            validate_bundle_manifest_path("../secret.png").unwrap_err().0,
            "sheetPathEscapes"
        );
        assert_eq!(
            validate_bundle_manifest_path(".").unwrap_err().0,
            "sheetPathIsRoot"
        );
    }
}
