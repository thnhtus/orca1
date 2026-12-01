use super::api::{Ctx, Routes};
use crate::storage;

fn profiles_list(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    storage::read_orca_profiles(ctx.app)
}

fn profiles_auth_status(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    storage::read_orca_profile_auth_status(ctx.app)
}

pub const ROUTES: Routes = &[
    ("orcaProfiles.list", profiles_list),
    ("orcaProfiles.authStatus", profiles_auth_status),
];
