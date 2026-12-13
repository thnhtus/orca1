use super::api::{to_host_value, Ctx, Routes};
use serde_json::Value;

pub(crate) fn validate_redeem_code(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("Invalid Slack handoff code".to_string());
    }
    Ok(trimmed)
}

fn slack_hand_off_redeem(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let code = params
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(Value::as_str)
        .ok_or_else(|| "slackHandOff.redeem requires code".to_string())?;
    let _ = validate_redeem_code(code)?;
    to_host_value(serde_json::json!({
        "ok": false,
        "code": "not-authenticated",
        "message": "Sign in to Orca Cloud to link Slack.",
    }))
}

pub const ROUTES: Routes = &[("slackHandOff.redeem", slack_hand_off_redeem)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_slack_handoff_code_bounds() {
        assert!(validate_redeem_code("").is_err());
        assert!(validate_redeem_code(&"a".repeat(129)).is_err());
        assert_eq!(validate_redeem_code(" code-123 ").unwrap(), "code-123");
    }
}
