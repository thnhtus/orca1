use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

fn is_visible_folder_workspace(entry: &Value) -> bool {
    entry
        .get("wslMovedTo")
        .map(Value::is_null)
        .unwrap_or(true)
}

fn folder_workspaces_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(Value::Array(entries)) =
        storage::read_optional_profile_state_domain(ctx.app, "folderWorkspaces")?
    else {
        return Ok(Value::Array(Vec::new()));
    };
    let visible: Vec<Value> = entries
        .into_iter()
        .filter(is_visible_folder_workspace)
        .collect();
    Ok(Value::Array(visible))
}

pub const ROUTES: Routes = &[("folderWorkspaces.list", folder_workspaces_list)];
