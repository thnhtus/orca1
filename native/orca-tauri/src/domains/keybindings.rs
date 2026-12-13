use super::api::{to_host_value, Ctx, Routes};
use crate::{os_shell, storage};
use tauri::Emitter;

fn keybindings_get(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    to_host_value(storage::read_keybindings())
}

fn keybindings_set_document(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let document = params
        .as_ref()
        .and_then(|params| params.get("document"))
        .ok_or_else(|| "keybindings.setDocument requires a document".to_string())?;
    storage::write_keybindings(document)?;
    // Electron broadcasts `keybindings:changed` to every window on write; a second window
    // would otherwise keep the shortcuts it loaded at startup.
    let read = storage::read_keybindings();
    let _ = ctx.window.emit("host:keybindings:changed", &read);
    to_host_value(read)
}

fn keybindings_open_file(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let path = storage::keybindings_path();
    os_shell::open_path_in_default_app(&path)?;
    to_host_value(storage::read_keybindings())
}

fn keybindings_reveal_file(
    _ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let path = storage::keybindings_path();
    os_shell::reveal_in_file_manager(&path)?;
    to_host_value(storage::read_keybindings())
}

pub const ROUTES: Routes = &[
    ("keybindings.get", keybindings_get),
    ("keybindings.setDocument", keybindings_set_document),
    ("keybindings.openFile", keybindings_open_file),
    ("keybindings.revealFile", keybindings_reveal_file),
];
