use super::api::{Ctx, Routes};
use crate::{os_dialogs, storage};
use serde_json::{json, Value};

const CUSTOM_APP_ICON_MAX_BYTES: usize = 10 * 1024 * 1024;
const CUSTOM_APP_ICON_MIN_SIDE: u32 = 64;
const CUSTOM_APP_ICON_MAX_SIDE: u32 = 2048;

fn custom_app_icon_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(storage::user_data_dir(app)?
        .join("app-icon")
        .join("custom.png"))
}

/// Live macOS Dock tile update. `None` restores the bundle/default icon. The mutation must run on
/// the main thread; `run_on_main_thread` also covers host_call threads (spawn_blocking).
#[cfg(target_os = "macos")]
fn set_dock_tile(app: &tauri::AppHandle, bytes: Option<Vec<u8>>) {
    let _ = app.run_on_main_thread(move || unsafe {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if ns_app.is_null() {
            return;
        }
        match bytes {
            Some(bytes) => {
                let data: *mut AnyObject = msg_send![class!(NSData), alloc];
                let data: *mut AnyObject =
                    msg_send![data, initWithBytes: bytes.as_ptr(), length: bytes.len()];
                if data.is_null() {
                    return;
                }
                let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
                let image: *mut AnyObject = msg_send![image, initWithData: data];
                if image.is_null() {
                    return;
                }
                let _: () = msg_send![ns_app, setApplicationIconImage: image];
            }
            None => {
                let _: () = msg_send![ns_app, setApplicationIconImage: std::ptr::null_mut::<AnyObject>()];
            }
        }
    });
}

#[cfg(not(target_os = "macos"))]
fn set_dock_tile(_app: &tauri::AppHandle, _bytes: Option<Vec<u8>>) {}

/// Re-apply a previously imported custom icon to the live Dock tile at startup. No-op when absent.
pub fn apply_saved_custom_icon(app: &tauri::AppHandle) {
    let Ok(path) = custom_app_icon_path(app) else {
        return;
    };
    if let Ok(bytes) = std::fs::read(&path) {
        set_dock_tile(app, Some(bytes));
    }
}

fn read_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 24 || bytes[0..8] != PNG_SIG {
        return None;
    }
    let ihdr_len = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if ihdr_len != 13 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w > 0 && h > 0).then_some((w, h))
}

fn read_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xff || bytes[1] != 0xd8 {
        return None;
    }
    let mut offset = 2usize;
    while offset < bytes.len() {
        while offset < bytes.len() && bytes[offset] != 0xff {
            offset += 1;
        }
        while offset < bytes.len() && bytes[offset] == 0xff {
            offset += 1;
        }
        let marker = *bytes.get(offset)?;
        offset += 1;
        if matches!(marker, 0x00 | 0xd9 | 0xda) {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            continue;
        }
        let seg_len = u16::from_be_bytes([*bytes.get(offset)?, *bytes.get(offset + 1)?]) as usize;
        if seg_len < 2 || offset + seg_len > bytes.len() {
            return None;
        }
        if matches!(
            marker,
            0xc0 | 0xc1 | 0xc2 | 0xc3 | 0xc5 | 0xc6 | 0xc7 | 0xc9 | 0xca | 0xcb | 0xcd | 0xce
                | 0xcf
        ) {
            if seg_len < 7 {
                return None;
            }
            let h = u16::from_be_bytes([*bytes.get(offset + 3)?, *bytes.get(offset + 4)?]) as u32;
            let w = u16::from_be_bytes([*bytes.get(offset + 5)?, *bytes.get(offset + 6)?]) as u32;
            return (w > 0 && h > 0).then_some((w, h));
        }
        offset += seg_len;
    }
    None
}

pub fn validate_custom_app_icon_bytes(bytes: &[u8]) -> Result<&'static str, &'static str> {
    if bytes.len() > CUSTOM_APP_ICON_MAX_BYTES {
        return Err("tooLarge");
    }
    let is_png = bytes.len() >= 8 && bytes[0..4] == [0x89, 0x50, 0x4e, 0x47];
    let is_jpeg = bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] == 0xd8;
    if !is_png && !is_jpeg {
        return Err("unsupportedFormat");
    }
    let Some((width, height)) = (if is_png {
        read_png_dimensions(bytes)
    } else {
        read_jpeg_dimensions(bytes)
    }) else {
        return Err("undecodable");
    };
    if width != height {
        return Err("notSquare");
    }
    if width < CUSTOM_APP_ICON_MIN_SIDE {
        return Err("tooSmall");
    }
    if width > CUSTOM_APP_ICON_MAX_SIDE {
        return Err("tooBig");
    }
    Ok(if is_png { "image/png" } else { "image/jpeg" })
}

fn app_icon_read_custom_preview(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let path = custom_app_icon_path(ctx.app)?;
    match std::fs::read(&path) {
        Ok(bytes) => {
            let mime = if bytes.starts_with(b"\x89PNG") {
                "image/png"
            } else {
                "image/jpeg"
            };
            Ok(Value::String(format!(
                "data:{mime};base64,{}",
                os_dialogs::encode_base64(&bytes)
            )))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(format!("read custom app icon {}: {error}", path.display())),
    }
}

fn app_icon_import_custom(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let picked = os_dialogs::pick_files("Choose app icon", &["png", "jpg", "jpeg"], false, None)?;
    let Some(source_path) = picked.into_iter().next() else {
        return Ok(Value::Null);
    };
    let Ok(meta) = std::fs::metadata(&source_path) else {
        return Ok(json!({ "ok": false, "code": "unreadable" }));
    };
    if !meta.is_file() {
        return Ok(json!({ "ok": false, "code": "unreadable" }));
    }
    if meta.len() as usize > CUSTOM_APP_ICON_MAX_BYTES {
        return Ok(json!({ "ok": false, "code": "tooLarge" }));
    }
    let Ok(bytes) = std::fs::read(&source_path) else {
        return Ok(json!({ "ok": false, "code": "unreadable" }));
    };
    let mime = match validate_custom_app_icon_bytes(&bytes) {
        Ok(mime) => mime,
        Err(code) => return Ok(json!({ "ok": false, "code": code })),
    };

    let dest = custom_app_icon_path(ctx.app)?;
    if let Some(parent) = dest.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return Ok(json!({ "ok": false, "code": "saveFailed" }));
        }
    }
    let tmp = dest.with_extension("png.tmp");
    if std::fs::write(&tmp, &bytes).is_err() || std::fs::rename(&tmp, &dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Ok(json!({ "ok": false, "code": "saveFailed" }));
    }

    let preview_data_url = format!("data:{mime};base64,{}", os_dialogs::encode_base64(&bytes));
    set_dock_tile(ctx.app, Some(bytes));
    Ok(json!({ "ok": true, "previewDataUrl": preview_data_url }))
}

fn app_icon_remove_custom(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let path = custom_app_icon_path(ctx.app)?;
    match std::fs::remove_file(&path) {
        Ok(()) => {
            set_dock_tile(ctx.app, None);
            Ok(Value::Null)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(error) => Err(format!("remove custom app icon {}: {error}", path.display())),
    }
}

pub const ROUTES: Routes = &[
    ("appIcon.importCustom", app_icon_import_custom),
    ("appIcon.readCustomPreview", app_icon_read_custom_preview),
    ("appIcon.removeCustom", app_icon_remove_custom),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_png_with_dimensions(w: u32, h: u32) -> Vec<u8> {
        let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&w.to_be_bytes());
        bytes.extend_from_slice(&h.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn validates_png_dimensions_and_rejects_bad_icons() {
        assert_eq!(
            validate_custom_app_icon_bytes(&fake_png_with_dimensions(256, 256)),
            Ok("image/png")
        );
        assert_eq!(
            validate_custom_app_icon_bytes(&fake_png_with_dimensions(256, 128)),
            Err("notSquare")
        );
        assert_eq!(
            validate_custom_app_icon_bytes(&fake_png_with_dimensions(32, 32)),
            Err("tooSmall")
        );
        assert_eq!(
            validate_custom_app_icon_bytes(&fake_png_with_dimensions(4096, 4096)),
            Err("tooBig")
        );
        assert_eq!(
            validate_custom_app_icon_bytes(b"not-an-image"),
            Err("unsupportedFormat")
        );
    }
}
