use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::collections::BTreeSet;
use std::process::Command;
use std::sync::OnceLock;
use tauri::Emitter;

static CACHED_FONTS: OnceLock<Vec<String>> = OnceLock::new();

fn settings_get(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_profile_state_domain(ctx.app, "settings")
}

fn settings_set_document(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "settings.setDocument requires params".to_string())?;
    let document = params
        .get("settings")
        .ok_or_else(|| "settings.setDocument requires a settings object".to_string())?;
    if !document.is_object() {
        return Err("settings.setDocument requires a settings object".to_string());
    }
    storage::write_profile_state_domain(ctx.app, "settings", document, None)?;
    let written = storage::read_profile_state_domain(ctx.app, "settings")?;
    let updates = params.get("updates").unwrap_or(&written);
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

pub const ROUTES: Routes = &[
    ("settings.get", settings_get),
    ("settings.setDocument", settings_set_document),
    ("settings.listFonts", settings_list_fonts),
];
