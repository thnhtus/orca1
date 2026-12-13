use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::path::PathBuf;

fn system_codex_home() -> PathBuf {
    if let Some(codex_home) = std::env::var_os("CODEX_HOME") {
        let trimmed = codex_home.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".codex")
}

fn codex_config_sync_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let config_path = system_codex_home().join("config.toml");
    Ok(json!({
        "state": "synced",
        "reason": null,
        "systemConfigPath": config_path.to_string_lossy(),
    }))
}

pub const ROUTES: Routes = &[("codexConfigSync.status", codex_config_sync_status)];
