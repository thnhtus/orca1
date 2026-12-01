use super::api::{Ctx, Routes};
use crate::storage;

fn settings_get(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    storage::read_profile_state_domain(ctx.app, "settings")
}

pub const ROUTES: Routes = &[("settings.get", settings_get)];
