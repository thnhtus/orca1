use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};

pub fn normalize_computer_awake_mode(
    mode: Option<&str>,
    legacy_auto: Option<bool>,
) -> &'static str {
    let explicit = match mode {
        Some("on") => Some("on"),
        Some("off") => Some("off"),
        Some("auto") => Some("auto"),
        _ => None,
    };
    let Some(explicit_mode) = explicit else {
        return if legacy_auto == Some(true) {
            "auto"
        } else {
            "off"
        };
    };
    if let Some(legacy) = legacy_auto {
        if legacy != (explicit_mode != "off") {
            return if legacy { "auto" } else { "off" };
        }
    }
    explicit_mode
}

fn agent_awake_get_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let settings =
        storage::read_optional_profile_state_domain(ctx.app, "settings")?.unwrap_or_else(|| json!({}));
    let mode_raw = settings.get("computerAwakeMode").and_then(Value::as_str);
    let legacy_raw = settings
        .get("keepComputerAwakeWhileAgentsRun")
        .and_then(Value::as_bool);
    let mode = normalize_computer_awake_mode(mode_raw, legacy_raw);
    Ok(json!({
        "mode": mode,
        "active": mode == "on",
    }))
}

pub const ROUTES: Routes = &[("agentAwake.getStatus", agent_awake_get_status)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_computer_awake_mode_matching_shared_contract() {
        assert_eq!(normalize_computer_awake_mode(Some("on"), Some(true)), "on");
        assert_eq!(normalize_computer_awake_mode(Some("off"), Some(false)), "off");
        assert_eq!(normalize_computer_awake_mode(None, Some(true)), "auto");
        assert_eq!(normalize_computer_awake_mode(None, None), "off");
        assert_eq!(normalize_computer_awake_mode(Some("on"), Some(false)), "off");
    }
}
