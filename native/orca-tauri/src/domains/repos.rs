use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

/// Mirrors `withoutWslMovedRepos`: local rows moved to a WSL host are hidden from `repos.list`.
fn is_visible_repo(repo: &Value) -> bool {
    repo.get("wslMovedTo")
        .map(Value::is_null)
        .unwrap_or(true)
}

fn repos_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let Some(Value::Array(repos)) = storage::read_optional_profile_state_domain(ctx.app, "repos")?
    else {
        return Ok(Value::Array(Vec::new()));
    };
    let visible: Vec<Value> = repos.into_iter().filter(is_visible_repo).collect();
    Ok(Value::Array(visible))
}

pub const ROUTES: Routes = &[("repos.list", repos_list)];
