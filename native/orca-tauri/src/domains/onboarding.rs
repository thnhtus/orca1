use super::api::{to_host_value, Ctx, Routes};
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

pub const ROUTES: Routes = &[
    ("onboarding.get", onboarding_get),
    ("onboarding.setDocument", onboarding_set_document),
];
