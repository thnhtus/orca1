use super::api::{Ctx, Routes};
use crate::storage;

fn onboarding_get(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    storage::read_onboarding_state(ctx.app)
}

/// Writes the whole row the renderer assembled. Sanitizing and merging updates live in
/// `src/shared/onboarding/onboarding-normalization.ts` so Electron and this host cannot drift.
fn onboarding_set_document(
    ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let params = params.ok_or_else(|| "onboarding.setDocument requires params".to_string())?;
    let document = params
        .get("document")
        .ok_or_else(|| "onboarding.setDocument requires a document".to_string())?;
    if !document.is_object() {
        return Err("onboarding.setDocument requires a document object".to_string());
    }

    storage::write_profile_state_domain(ctx.app, "onboarding", document, None)?;
    storage::read_onboarding_state(ctx.app)
}

/// Returns the stored `chatUiLaunchTipAudience` domain or `null` when absent so the renderer
/// resolves the launch tip variant through the shared audience parser.
fn onboarding_get_chat_ui_launch_tip_audience(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    match storage::read_profile_state_domain(ctx.app, "chatUiLaunchTipAudience") {
        Ok(stored) => Ok(stored),
        Err(error) if error.starts_with("missing profile state domain") => {
            Ok(serde_json::Value::Null)
        }
        Err(error) => Err(error),
    }
}

pub const ROUTES: Routes = &[
    ("onboarding.get", onboarding_get),
    ("onboarding.setDocument", onboarding_set_document),
    (
        "onboarding.getChatUiLaunchTipAudience",
        onboarding_get_chat_ui_launch_tip_audience,
    ),
];
