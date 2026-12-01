use super::api::{Ctx, Routes};
use crate::storage;

fn onboarding_get(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    storage::read_onboarding_state(ctx.app)
}

pub const ROUTES: Routes = &[("onboarding.get", onboarding_get)];
