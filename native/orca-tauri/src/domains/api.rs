use serde::Serialize;

/// What one `host_call` route may touch. Domains get the app handle for storage paths and the
/// calling window for events; anything else they need must come from their own device access.
pub struct Ctx<'a> {
    pub app: &'a tauri::AppHandle,
    pub window: &'a tauri::Window,
    /// Cancelled when the renderer aborts this request (`host_cancel` with the same requestId).
    pub cancel: crate::cancellation::CancelToken,
}

pub type Handler = for<'ctx, 'app> fn(
    &'ctx Ctx<'app>,
    Option<serde_json::Value>,
) -> Result<serde_json::Value, String>;

/// Every route is registered here; `host_call` answers only methods that appear in some ROUTES.
pub type Routes = &'static [(&'static str, Handler)];

pub fn to_host_value<T: Serialize>(value: T) -> Result<serde_json::Value, String> {
    serde_json::to_value(value).map_err(|error| format!("serialize host response: {error}"))
}
