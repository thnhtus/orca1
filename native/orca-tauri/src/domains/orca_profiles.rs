use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

fn profiles_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_orca_profiles(ctx.app)
}

fn profiles_auth_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    storage::read_orca_profile_auth_status(ctx.app)
}

fn profiles_create_local(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let name = params
        .as_ref()
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str);
    storage::create_local_orca_profile(ctx.app, name)
}

fn profiles_switch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|value| value.get("profileId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "orcaProfiles.switchProfile requires profileId".to_string())?;
    let outcome = storage::switch_active_orca_profile(ctx.app, profile_id)?;
    if outcome.get("status").and_then(Value::as_str) == Some("relaunching") {
        let app = ctx.app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            app.restart();
        });
    }
    Ok(outcome)
}

pub const ROUTES: Routes = &[
    ("orcaProfiles.list", profiles_list),
    ("orcaProfiles.authStatus", profiles_auth_status),
    ("orcaProfiles.createLocal", profiles_create_local),
    ("orcaProfiles.switchProfile", profiles_switch),
];
