use super::api::{to_host_value, Ctx, Routes};
use crate::{floating_workspace, os_dialogs, storage};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use tauri::Emitter;

const MAX_IMPORT_CONFIG_BYTES: u64 = 1_000_000;

static CACHED_FONTS: OnceLock<Vec<String>> = OnceLock::new();

fn settings_get(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_profile_state_domain(ctx.app, "settings")
}

/// Fields a generic settings writer may not change. The server preference has its own route, and the
/// trusted floating-workspace list is granted only by a host picker; a renderer-written value would
/// be a privilege escalation, so the host keeps the stored one.
const HOST_OWNED_SETTING_KEYS: [&str; 2] =
    ["activeRuntimeEnvironmentId", "floatingTerminalTrustedCwds"];

fn restore_host_owned_settings(document: &mut Value, existing: Option<&Value>) {
    let Some(map) = document.as_object_mut() else {
        return;
    };
    for key in HOST_OWNED_SETTING_KEYS {
        match existing.and_then(|doc| doc.get(key)) {
            Some(value) => {
                map.insert(key.to_string(), value.clone());
            }
            None => {
                map.remove(key);
            }
        }
    }
}

fn settings_set_document(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "settings.setDocument requires params".to_string())?;
    let mut document = params
        .get("settings")
        .cloned()
        .ok_or_else(|| "settings.setDocument requires a settings object".to_string())?;
    if !document.is_object() {
        return Err("settings.setDocument requires a settings object".to_string());
    }
    let existing = storage::read_optional_profile_state_domain(ctx.app, "settings")?;
    restore_host_owned_settings(&mut document, existing.as_ref());
    if let Some(cwd) = document.get("floatingTerminalCwd").and_then(Value::as_str) {
        let sanitized = floating_workspace::sanitize_configured_cwd(ctx.app, cwd)?;
        if let Some(map) = document.as_object_mut() {
            map.insert("floatingTerminalCwd".to_string(), Value::String(sanitized));
        }
    }
    storage::write_profile_state_domain(ctx.app, "settings", &document, None)?;
    let written = storage::read_profile_state_domain(ctx.app, "settings")?;
    let updates = match params.get("updates") {
        Some(Value::Object(map)) => {
            let mut map = map.clone();
            for key in HOST_OWNED_SETTING_KEYS {
                map.remove(key);
            }
            if map.is_empty() {
                return Ok(written);
            }
            Value::Object(map)
        }
        _ => written.clone(),
    };
    let _ = ctx.window.emit("host:settings:changed", updates);
    Ok(written)
}

fn collect_unique_fonts<I: IntoIterator<Item = String>>(items: I) -> Vec<String> {
    let mut set = BTreeSet::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('.') {
            set.insert(trimmed.to_string());
        }
    }
    set.into_iter().collect()
}

fn load_system_font_families() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let Ok(output) = Command::new("/usr/sbin/system_profiler")
            .args(["SPFontsDataType", "-json"])
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let Ok(parsed) = serde_json::from_slice::<Value>(&output.stdout) else {
            return Vec::new();
        };
        let mut families = Vec::new();
        if let Some(fonts) = parsed.get("SPFontsDataType").and_then(Value::as_array) {
            for font in fonts {
                if let Some(typefaces) = font.get("typefaces").and_then(Value::as_array) {
                    for typeface in typefaces {
                        if let Some(family) = typeface.get("family").and_then(Value::as_str) {
                            families.push(family.to_string());
                        }
                    }
                }
            }
        }
        collect_unique_fonts(families)
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      Add-Type -AssemblyName System.Drawing; \
                      (New-Object System.Drawing.Text.InstalledFontCollection).Families | ForEach-Object { $_.Name }";
        let Ok(output) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&output.stdout);
        collect_unique_fonts(text.lines().map(str::to_string))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let Ok(output) = Command::new("fc-list").args([":", "family"]).output() else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let families = text
            .lines()
            .flat_map(|line| line.split(','))
            .map(str::to_string);
        collect_unique_fonts(families)
    }
}

fn settings_list_fonts(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let fonts = CACHED_FONTS.get_or_init(load_system_font_families);
    to_host_value(fonts)
}

fn home_dir_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

fn validate_environment_id_in_store(user_data: &Path, env_id: &str) -> Result<String, String> {
    let path = user_data.join("orca-environments.json");
    let raw = std::fs::read_to_string(&path)
        .map_err(|error| format!("Unknown runtime environment '{env_id}': {error}"))?;
    let parsed: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("parse runtime environments {}: {error}", path.display()))?;
    let items = parsed
        .get("environments")
        .and_then(Value::as_array)
        .or_else(|| parsed.as_array())
        .ok_or_else(|| format!("Unknown runtime environment '{env_id}'"))?;
    let matched = items
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(env_id))
        .and_then(|entry| entry.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Unknown runtime environment '{env_id}'"))?;
    Ok(matched.to_string())
}

fn settings_set_active_runtime_environment_preference(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params = params.unwrap_or(Value::Null);
    let requested = params.get("environmentId").unwrap_or(&Value::Null);
    let resolved_id = match requested {
        Value::Null => None,
        Value::String(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                let user_data = storage::user_data_dir(ctx.app)?;
                Some(validate_environment_id_in_store(&user_data, trimmed)?)
            }
        }
        _ => return Err("Invalid default host for new projects".to_string()),
    };

    let mut doc = storage::read_profile_state_domain(ctx.app, "settings")?;
    let Some(map) = doc.as_object_mut() else {
        return Err("settings domain must be an object".to_string());
    };
    let next_val = match resolved_id {
        Some(ref id) => Value::String(id.clone()),
        None => Value::Null,
    };
    map.insert("activeRuntimeEnvironmentId".to_string(), next_val.clone());
    storage::write_profile_state_domain(ctx.app, "settings", &doc, None)?;
    let written = storage::read_profile_state_domain(ctx.app, "settings")?;
    let _ = ctx.window.emit(
        "host:settings:changed",
        serde_json::json!({ "activeRuntimeEnvironmentId": next_val }),
    );
    Ok(written)
}

fn normalize_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let valid_len = matches!(hex.len(), 3 | 6);
    if !valid_len || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if hex.len() == 3 {
        let chars: Vec<char> = hex.chars().collect();
        return Some(
            format!(
                "#{}{}{}{}{}{}",
                chars[0], chars[0], chars[1], chars[1], chars[2], chars[2]
            )
            .to_ascii_lowercase(),
        );
    }
    Some(format!("#{}", hex.to_ascii_lowercase()))
}

fn palette_key_for_index(index: usize) -> Option<&'static str> {
    match index {
        0 => Some("black"),
        1 => Some("red"),
        2 => Some("green"),
        3 => Some("yellow"),
        4 => Some("blue"),
        5 => Some("magenta"),
        6 => Some("cyan"),
        7 => Some("white"),
        8 => Some("brightBlack"),
        9 => Some("brightRed"),
        10 => Some("brightGreen"),
        11 => Some("brightYellow"),
        12 => Some("brightBlue"),
        13 => Some("brightMagenta"),
        14 => Some("brightCyan"),
        15 => Some("brightWhite"),
        _ => None,
    }
}

fn read_bounded_utf8_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Could not read config: {e}"))?;
    if !meta.is_file() {
        return Err("Not a file".to_string());
    }
    if meta.len() > MAX_IMPORT_CONFIG_BYTES {
        return Err(format!(
            "Config file exceeds {MAX_IMPORT_CONFIG_BYTES} bytes"
        ));
    }
    std::fs::read_to_string(path).map_err(|e| format!("Could not read config: {e}"))
}

fn resolve_import_source_kind<'a>(source: &'a Option<Value>, allowed: &[&str]) -> Option<&'a str> {
    let Some(val) = source.as_ref() else {
        return Some("auto");
    };
    if val.is_null() {
        return Some("auto");
    }
    let kind = val.get("kind").and_then(Value::as_str)?;
    allowed.contains(&kind).then_some(kind)
}

fn compute_settings_diff(current: &Value, next_partial: Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let cur_obj = current.as_object();
    for (k, v) in next_partial {
        let same = cur_obj
            .and_then(|obj| obj.get(&k))
            .is_some_and(|existing| existing == &v);
        if !same {
            out.insert(k, v);
        }
    }
    out
}

fn strip_ghostty_inline_comment(value: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = value.as_bytes();
    for (idx, &ch) in bytes.iter().enumerate() {
        let prev = idx.checked_sub(1).and_then(|p| bytes.get(p).copied());
        match ch {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b'#' if !in_single && !in_double && matches!(prev, Some(b' ' | b'\t')) => {
                return value[..idx].trim();
            }
            _ => {}
        }
    }
    value.trim()
}

pub(crate) fn preview_ghostty_from_contents(
    current_settings: &Value,
    files: &[(PathBuf, String)],
) -> Value {
    let mut scalar_entries: Vec<(String, String)> = Vec::new();
    let mut font_families: Vec<String> = Vec::new();
    let mut palettes: Vec<String> = Vec::new();

    for (_, content) in files {
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((raw_k, raw_v)) = line.split_once('=') else {
                continue;
            };
            let key = raw_k.trim();
            if key.is_empty() {
                continue;
            }
            let mut val = strip_ghostty_inline_comment(raw_v.trim());
            if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
                || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
            {
                val = &val[1..val.len() - 1];
            }
            if key == "font-family" {
                if val.trim().is_empty() {
                    font_families.clear();
                } else {
                    font_families.push(val.to_string());
                }
            } else if key == "palette" {
                palettes.push(val.to_string());
            } else {
                scalar_entries.push((key.to_string(), val.to_string()));
            }
        }
    }

    let mut collapsed = Map::new();
    for (k, v) in scalar_entries {
        collapsed.insert(k, Value::String(v));
    }

    let mut diff_map = Map::new();
    let mut colors = Map::new();
    let mut unsupported: Vec<String> = Vec::new();

    if let Some(primary_font) = font_families.first().filter(|s| !s.trim().is_empty()) {
        diff_map.insert(
            "terminalFontFamily".to_string(),
            Value::String(primary_font.clone()),
        );
    }

    for entry in palettes {
        if let Some((idx_raw, hex_raw)) = entry.split_once('=') {
            if let Ok(idx) = idx_raw.trim().parse::<usize>() {
                if let (Some(key), Some(hex)) =
                    (palette_key_for_index(idx), normalize_hex_color(hex_raw))
                {
                    colors.insert(key.to_string(), Value::String(hex));
                }
            }
        }
    }

    for (key, val_v) in collapsed {
        let Some(val) = val_v.as_str() else {
            continue;
        };
        match key.as_str() {
            "font-size" => {
                if let Ok(size) = val.parse::<f64>() {
                    if (6.0..=72.0).contains(&size) {
                        diff_map.insert("terminalFontSize".to_string(), Value::from(size));
                    }
                }
            }
            "background" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("background".to_string(), Value::String(hex));
                }
            }
            "foreground" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("foreground".to_string(), Value::String(hex));
                }
            }
            "cursor-color" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("cursor".to_string(), Value::String(hex));
                }
            }
            "cursor-text" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("cursorAccent".to_string(), Value::String(hex));
                }
            }
            "selection-background" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("selectionBackground".to_string(), Value::String(hex));
                }
            }
            "selection-foreground" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("selectionForeground".to_string(), Value::String(hex));
                }
            }
            "cursor-style" => {
                let mapped = match val {
                    "block" => Some("block"),
                    "bar" => Some("bar"),
                    "underline" => Some("underline"),
                    _ => None,
                };
                if let Some(style) = mapped {
                    diff_map.insert(
                        "terminalCursorStyle".to_string(),
                        Value::String(style.to_string()),
                    );
                }
            }
            "cursor-style-blink" => {
                if val == "true" {
                    diff_map.insert("terminalCursorBlink".to_string(), Value::Bool(true));
                } else if val == "false" {
                    diff_map.insert("terminalCursorBlink".to_string(), Value::Bool(false));
                }
            }
            "macos-option-as-alt" if cfg!(target_os = "macos") => {
                let mapped = match val {
                    "true" | "on" => Some("true"),
                    "false" | "off" => Some("false"),
                    "left" => Some("left"),
                    "right" => Some("right"),
                    _ => None,
                };
                if let Some(mode) = mapped {
                    diff_map.insert(
                        "terminalMacOptionAsAlt".to_string(),
                        Value::String(mode.to_string()),
                    );
                }
            }
            "background-opacity" => {
                if let Ok(opacity) = val.parse::<f64>() {
                    if (0.0..=1.0).contains(&opacity) {
                        diff_map.insert(
                            "windowMaterial".to_string(),
                            Value::String(
                                if opacity < 1.0 {
                                    "translucent"
                                } else {
                                    "opaque"
                                }
                                .to_string(),
                            ),
                        );
                    }
                }
            }
            "background-blur" | "background-blur-radius" => {
                if val.starts_with("macos-glass-")
                    || val == "true"
                    || val.parse::<i64>().is_ok_and(|r| r > 0)
                {
                    diff_map.insert(
                        "windowMaterial".to_string(),
                        Value::String("blur".to_string()),
                    );
                } else if val == "false" || val == "0" {
                    diff_map.insert(
                        "windowMaterial".to_string(),
                        Value::String("translucent".to_string()),
                    );
                }
            }
            "theme" => {
                // Referenced theme name preserved only in unsupported list when not bundled in Rust.
                unsupported.push(format!("theme ({val})"));
            }
            other => unsupported.push(other.to_string()),
        }
    }

    if !colors.is_empty() {
        let mut merged = current_settings
            .get("terminalColorOverrides")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in colors {
            merged.insert(k, v);
        }
        diff_map.insert("terminalColorOverrides".to_string(), Value::Object(merged));
    }

    let read_paths: Vec<String> = files
        .iter()
        .map(|(p, _)| p.to_string_lossy().into_owned())
        .collect();
    let diff = compute_settings_diff(current_settings, diff_map);
    serde_json::json!({
        "found": true,
        "configPath": read_paths.first().cloned().unwrap_or_default(),
        "configPaths": read_paths,
        "diff": diff,
        "unsupportedKeys": unsupported,
    })
}

fn discover_ghostty_paths() -> Vec<PathBuf> {
    let Some(home) = home_dir_path() else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.clone());
        dirs.push(app_data.join("ghostty"));
    }
    #[cfg(not(windows))]
    {
        let xdg = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".config"));
        dirs.push(xdg.join("ghostty"));
        #[cfg(target_os = "macos")]
        dirs.push(home.join("Library/Application Support/com.mitchellh.ghostty"));
    }
    let mut found = Vec::new();
    for dir in dirs {
        for name in ["config.ghostty", "config"] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                found.push(candidate);
            }
        }
    }
    found
}

fn settings_preview_ghostty_import(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(kind) = resolve_import_source_kind(&params, &["auto", "chooseFile"]) else {
        return Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": [],
            "error": "Invalid Ghostty import source."
        }));
    };
    let paths = if kind == "chooseFile" {
        let picked = os_dialogs::pick_files("Import Ghostty Config", &[], false, None)?;
        if picked.is_empty() {
            return Ok(serde_json::json!({
                "found": false,
                "canceled": true,
                "diff": {},
                "unsupportedKeys": []
            }));
        }
        picked.into_iter().map(PathBuf::from).collect()
    } else {
        discover_ghostty_paths()
    };
    if paths.is_empty() {
        return Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": []
        }));
    }
    let mut loaded = Vec::new();
    let mut first_error = None;
    for path in paths {
        match read_bounded_utf8_file(&path) {
            Ok(content) => loaded.push((path, content)),
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }
    if loaded.is_empty() {
        return Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": [],
            "error": first_error.unwrap_or_else(|| "Could not read config".to_string())
        }));
    }
    let current = storage::read_profile_state_domain(ctx.app, "settings")?;
    Ok(preview_ghostty_from_contents(&current, &loaded))
}

pub(crate) fn preview_kitty_from_content(
    current_settings: &Value,
    path: &Path,
    content: &str,
) -> Value {
    let mut diff_map = Map::new();
    let mut colors = Map::new();
    let mut unsupported: Vec<String> = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim();
        let val = parts.next().unwrap_or("").trim();
        if key.is_empty() || key == "include" || key == "globinclude" || key == "envinclude" {
            continue;
        }
        if let Some(color_idx) = key
            .strip_prefix("color")
            .and_then(|s| s.parse::<usize>().ok())
        {
            if let (Some(slot), Some(hex)) =
                (palette_key_for_index(color_idx), normalize_hex_color(val))
            {
                colors.insert(slot.to_string(), Value::String(hex));
                continue;
            }
        }
        match key {
            "foreground" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("foreground".to_string(), Value::String(hex));
                }
            }
            "background" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("background".to_string(), Value::String(hex));
                }
            }
            "cursor" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("cursor".to_string(), Value::String(hex));
                }
            }
            "cursor_text_color" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("cursorAccent".to_string(), Value::String(hex));
                }
            }
            "selection_foreground" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("selectionForeground".to_string(), Value::String(hex));
                }
            }
            "selection_background" => {
                if let Some(hex) = normalize_hex_color(val) {
                    colors.insert("selectionBackground".to_string(), Value::String(hex));
                }
            }
            "font_family" => {
                let cleaned = val.trim_matches('"').trim_matches('\'').trim();
                if !cleaned.is_empty()
                    && cleaned != "monospace"
                    && cleaned != "auto"
                    && !cleaned.contains('=')
                {
                    diff_map.insert(
                        "terminalFontFamily".to_string(),
                        Value::String(cleaned.to_string()),
                    );
                }
            }
            "font_size" => {
                if let Ok(size) = val.parse::<f64>() {
                    if (6.0..=72.0).contains(&size) {
                        diff_map.insert("terminalFontSize".to_string(), Value::from(size));
                    }
                }
            }
            "cursor_shape" => {
                let mapped = match val {
                    "block" => Some("block"),
                    "beam" => Some("bar"),
                    "underline" => Some("underline"),
                    _ => None,
                };
                if let Some(style) = mapped {
                    diff_map.insert(
                        "terminalCursorStyle".to_string(),
                        Value::String(style.to_string()),
                    );
                }
            }
            "macos_option_as_alt" if cfg!(target_os = "macos") => {
                let mapped = match val {
                    "y" | "yes" | "true" | "both" => Some("true"),
                    "n" | "no" | "false" | "none" => Some("false"),
                    "left" => Some("left"),
                    "right" => Some("right"),
                    _ => None,
                };
                if let Some(mode) = mapped {
                    diff_map.insert(
                        "terminalMacOptionAsAlt".to_string(),
                        Value::String(mode.to_string()),
                    );
                }
            }
            "background_opacity" => {
                if let Ok(opacity) = val.parse::<f64>() {
                    if (0.0..=1.0).contains(&opacity) {
                        diff_map.insert(
                            "windowMaterial".to_string(),
                            Value::String(
                                if opacity < 1.0 {
                                    "translucent"
                                } else {
                                    "opaque"
                                }
                                .to_string(),
                            ),
                        );
                    }
                }
            }
            other => unsupported.push(other.to_string()),
        }
    }

    if !colors.is_empty() {
        let mut merged = current_settings
            .get("terminalColorOverrides")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in colors {
            merged.insert(k, v);
        }
        diff_map.insert("terminalColorOverrides".to_string(), Value::Object(merged));
    }

    let path_str = path.to_string_lossy().into_owned();
    let diff = compute_settings_diff(current_settings, diff_map);
    serde_json::json!({
        "found": true,
        "configPath": path_str,
        "configPaths": [path_str],
        "diff": diff,
        "unsupportedKeys": unsupported,
    })
}

fn discover_kitty_config_path() -> Option<PathBuf> {
    let home = home_dir_path()?;
    if let Some(explicit) = std::env::var_os("KITTY_CONFIG_DIRECTORY").filter(|s| !s.is_empty()) {
        let p = PathBuf::from(explicit).join("kitty.conf");
        return p.is_file().then_some(p);
    }
    if cfg!(windows) {
        return None;
    }
    let mut dirs = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(xdg).join("kitty"));
    }
    dirs.push(home.join(".config/kitty"));
    #[cfg(target_os = "macos")]
    dirs.push(home.join("Library/Preferences/kitty"));
    dirs.into_iter()
        .map(|d| d.join("kitty.conf"))
        .find(|p| p.is_file())
}

fn settings_preview_kitty_import(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(kind) = resolve_import_source_kind(&params, &["auto", "chooseFile"]) else {
        return Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": [],
            "error": "Invalid Kitty import source."
        }));
    };
    let path = if kind == "chooseFile" {
        let picked = os_dialogs::pick_files("Import Kitty Config", &[], false, None)?;
        let Some(first) = picked.into_iter().next() else {
            return Ok(serde_json::json!({
                "found": false,
                "canceled": true,
                "diff": {},
                "unsupportedKeys": []
            }));
        };
        PathBuf::from(first)
    } else if let Some(found) = discover_kitty_config_path() {
        found
    } else {
        return Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": []
        }));
    };

    match read_bounded_utf8_file(&path) {
        Ok(content) => {
            let current = storage::read_profile_state_domain(ctx.app, "settings")?;
            Ok(preview_kitty_from_content(&current, &path, &content))
        }
        Err(err) => Ok(serde_json::json!({
            "found": false,
            "diff": {},
            "unsupportedKeys": [],
            "error": err
        })),
    }
}

pub(crate) fn parse_warp_theme_yaml(
    content: &str,
    label: &str,
    source_label: &str,
    id_suffix: Option<usize>,
) -> Result<Value, String> {
    let mut top_colors: HashMap<&str, String> = HashMap::new();
    let mut normal_colors: HashMap<&str, String> = HashMap::new();
    let mut bright_colors: HashMap<&str, String> = HashMap::new();
    let mut theme_name: Option<String> = None;
    let mut details_mode: Option<String> = None;
    let mut section = "";

    for raw_line in content.lines() {
        let trimmed_end = raw_line.trim_end();
        let trimmed = trimmed_end.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw_line.len() - raw_line.trim_start().len();
        let Some((raw_k, raw_v)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_k.trim();
        let val = raw_v
            .split(" #")
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim_matches('\'');

        if indent == 0 {
            section = match key {
                "terminal_colors" => "terminal_colors",
                _ => "",
            };
            match key {
                "name" if !val.is_empty() => theme_name = Some(val.to_string()),
                "details" => {
                    if val == "darker" || val == "dark" {
                        details_mode = Some("dark".to_string());
                    } else if val == "lighter" || val == "light" {
                        details_mode = Some("light".to_string());
                    }
                }
                "background" => {
                    if let Some(h) = normalize_hex_color(val) {
                        top_colors.insert("background", h);
                    }
                }
                "foreground" => {
                    if let Some(h) = normalize_hex_color(val) {
                        top_colors.insert("foreground", h);
                    }
                }
                "accent" => {
                    if let Some(h) = normalize_hex_color(val) {
                        top_colors.insert("cursor", h);
                    }
                }
                _ => {}
            }
        } else if indent <= 2 && key == "normal" {
            section = "normal";
        } else if indent <= 2 && key == "bright" {
            section = "bright";
        } else if section == "normal" || section == "bright" {
            if let Some(hex) = normalize_hex_color(val) {
                let normalized_key = match key {
                    "black" => Some("black"),
                    "red" => Some("red"),
                    "green" => Some("green"),
                    "yellow" => Some("yellow"),
                    "blue" => Some("blue"),
                    "magenta" => Some("magenta"),
                    "cyan" => Some("cyan"),
                    "white" => Some("white"),
                    _ => None,
                };
                if let Some(c) = normalized_key {
                    if section == "normal" {
                        normal_colors.insert(c, hex);
                    } else {
                        bright_colors.insert(c, hex);
                    }
                }
            }
        }
    }

    let mut terminal = Map::new();
    for (k, v) in top_colors {
        terminal.insert(k.to_string(), Value::String(v));
    }
    for (k, v) in normal_colors {
        terminal.insert(k.to_string(), Value::String(v));
    }
    for (k, v) in bright_colors {
        let bright_key = match k {
            "black" => "brightBlack",
            "red" => "brightRed",
            "green" => "brightGreen",
            "yellow" => "brightYellow",
            "blue" => "brightBlue",
            "magenta" => "brightMagenta",
            "cyan" => "brightCyan",
            "white" => "brightWhite",
            _ => continue,
        };
        terminal.insert(bright_key.to_string(), Value::String(v));
    }
    if terminal.is_empty() {
        return Err("Theme file did not contain any valid terminal colors.".to_string());
    }

    let raw_name = theme_name.unwrap_or_else(|| {
        Path::new(label)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Warp Theme")
            .replace(['_', '-'], " ")
    });
    let base_slug: String = raw_name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let base_id = if base_slug.is_empty() {
        "warp-theme".to_string()
    } else {
        base_slug
    };
    let id = match id_suffix {
        Some(n) if n > 1 => format!("{base_id}-{n}"),
        _ => base_id,
    };
    Ok(serde_json::json!({
        "id": id,
        "name": raw_name,
        "source": "warp",
        "mode": details_mode.unwrap_or_else(|| "unknown".to_string()),
        "terminal": Value::Object(terminal),
        "importedAt": storage::now_millis().to_string(),
        "sourceLabel": source_label,
        "selectionValue": format!("custom:{id}"),
    }))
}

fn discover_warp_theme_dirs() -> Vec<PathBuf> {
    let Some(home) = home_dir_path() else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for folder in [".warp", ".warp-preview", ".warp-oss", ".warp-dev"] {
            dirs.push(home.join(folder).join("themes"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| home.join(".local/share"));
        for app in ["warp-terminal", "warp-terminal-preview"] {
            dirs.push(data_home.join(app).join("themes"));
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local).join("warp");
            dirs.push(base.join("Warp/data/themes"));
            dirs.push(base.join("WarpPreview/data/themes"));
        }
    }
    dirs.into_iter().filter(|d| d.is_dir()).collect()
}

fn collect_yaml_files_in_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_file()
            && path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "yaml" | "yml"))
        {
            out.push(path);
        }
    }
}

fn settings_preview_warp_theme_import(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let Some(kind) = resolve_import_source_kind(&params, &["auto", "chooseFile", "chooseFolder"])
    else {
        return Ok(serde_json::json!({
            "found": false,
            "themes": [],
            "skippedFiles": [],
            "error": "Invalid Warp theme import source."
        }));
    };

    let (source_label, files): (String, Vec<PathBuf>) = match kind {
        "chooseFile" => {
            let picked = os_dialogs::pick_files("Import Warp Theme", &["yaml", "yml"], true, None)?;
            if picked.is_empty() {
                return Ok(serde_json::json!({
                    "found": false,
                    "canceled": true,
                    "themes": [],
                    "skippedFiles": []
                }));
            }
            (
                "Selected file".to_string(),
                picked.into_iter().map(PathBuf::from).collect(),
            )
        }
        "chooseFolder" => {
            let folders = os_dialogs::pick_directories("Import Warp Themes Folder", false, None)?;
            let Some(folder) = folders.into_iter().next() else {
                return Ok(serde_json::json!({
                    "found": false,
                    "canceled": true,
                    "themes": [],
                    "skippedFiles": []
                }));
            };
            let mut found = Vec::new();
            collect_yaml_files_in_dir(Path::new(&folder), &mut found);
            (folder, found)
        }
        _ => {
            let dirs = discover_warp_theme_dirs();
            let mut found = Vec::new();
            for d in &dirs {
                collect_yaml_files_in_dir(d, &mut found);
            }
            let label = dirs
                .first()
                .map(|d| d.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Warp themes".to_string());
            (label, found)
        }
    };

    let mut themes = Vec::new();
    let mut skipped_files = Vec::new();
    let mut seen_counts: HashMap<String, usize> = HashMap::new();

    for path in files {
        let label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("theme.yaml")
            .to_string();
        match read_bounded_utf8_file(&path) {
            Ok(content) => match parse_warp_theme_yaml(&content, &label, &source_label, None) {
                Ok(theme) => {
                    let base_id = theme["id"].as_str().unwrap_or("warp-theme").to_string();
                    let next_count = seen_counts.get(&base_id).copied().unwrap_or(0) + 1;
                    seen_counts.insert(base_id, next_count);
                    if next_count > 1 {
                        if let Ok(rebuilt) =
                            parse_warp_theme_yaml(&content, &label, &source_label, Some(next_count))
                        {
                            themes.push(rebuilt);
                        }
                    } else {
                        themes.push(theme);
                    }
                }
                Err(reason) => {
                    skipped_files.push(serde_json::json!({ "label": label, "reason": reason }));
                }
            },
            Err(reason) => {
                skipped_files.push(serde_json::json!({ "label": label, "reason": reason }));
            }
        }
    }

    Ok(serde_json::json!({
        "found": !themes.is_empty(),
        "sourceLabel": source_label,
        "themes": themes,
        "skippedFiles": skipped_files,
    }))
}

pub const ROUTES: Routes = &[
    ("settings.get", settings_get),
    ("settings.setDocument", settings_set_document),
    (
        "settings.setActiveRuntimeEnvironmentPreference",
        settings_set_active_runtime_environment_preference,
    ),
    ("settings.listFonts", settings_list_fonts),
    (
        "settings.previewGhosttyImport",
        settings_preview_ghostty_import,
    ),
    ("settings.previewKittyImport", settings_preview_kitty_import),
    (
        "settings.previewWarpThemeImport",
        settings_preview_warp_theme_import,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ghostty_kitty_and_warp_theme_previews() {
        let current = serde_json::json!({ "terminalFontSize": 13 });
        let ghostty = preview_ghostty_from_contents(
            &current,
            &[(
                PathBuf::from("/tmp/config.ghostty"),
                "font-family = JetBrains Mono\nfont-size = 15\nbackground = #112233\npalette = 1=#ff5555\ncursor-style = bar\nunknown-key = abc\n".to_string(),
            )],
        );
        assert_eq!(ghostty["found"], true);
        assert_eq!(ghostty["diff"]["terminalFontFamily"], "JetBrains Mono");
        assert_eq!(ghostty["diff"]["terminalFontSize"], 15.0);
        assert_eq!(ghostty["diff"]["terminalColorOverrides"]["red"], "#ff5555");
        assert_eq!(
            ghostty["unsupportedKeys"],
            serde_json::json!(["unknown-key"])
        );

        let kitty = preview_kitty_from_content(
            &current,
            Path::new("/tmp/kitty.conf"),
            "font_family Fira Code\nfont_size 14\ncursor_shape beam\ncolor2 #50fa7b\n",
        );
        assert_eq!(kitty["diff"]["terminalFontFamily"], "Fira Code");
        assert_eq!(kitty["diff"]["terminalCursorStyle"], "bar");
        assert_eq!(kitty["diff"]["terminalColorOverrides"]["green"], "#50fa7b");

        let warp = parse_warp_theme_yaml(
            "name: Dracula\ndetails: darker\nbackground: '#282a36'\nforeground: '#f8f8f2'\nterminal_colors:\n  normal:\n    red: '#ff5555'\n",
            "dracula.yaml",
            "Selected file",
            None,
        )
        .unwrap();
        assert_eq!(warp["id"], "dracula");
        assert_eq!(warp["mode"], "dark");
        assert_eq!(warp["terminal"]["red"], "#ff5555");
    }
}
