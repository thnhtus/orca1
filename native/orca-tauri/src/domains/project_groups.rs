use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

fn project_groups_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(Value::Array(groups)) =
        storage::read_optional_profile_state_domain(ctx.app, "projectGroups")?
    else {
        return Ok(Value::Array(Vec::new()));
    };
    Ok(Value::Array(groups))
}

pub const ROUTES: Routes = &[("projectGroups.list", project_groups_list)];
