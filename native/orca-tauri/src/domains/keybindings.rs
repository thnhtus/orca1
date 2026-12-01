use super::api::{to_host_value, Ctx, Routes};
use tauri::Emitter;
use crate::storage;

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

pub const ROUTES: Routes = &[
    ("keybindings.get", keybindings_get),
    ("keybindings.setDocument", keybindings_set_document),
];
