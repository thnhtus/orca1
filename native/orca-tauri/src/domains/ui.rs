use super::api::{Ctx, Routes};
use crate::storage;

fn ui_get(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    storage::read_profile_state_domain(ctx.app, "ui")
}

pub const ROUTES: Routes = &[("ui.get", ui_get)];
