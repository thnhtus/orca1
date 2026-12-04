use super::api::{to_host_value, Ctx, Routes};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_DESCRIPTION_CHARS: usize = 500;

static CANCELLED_REQUESTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn cancelled() -> &'static Mutex<HashSet<String>> {
    CANCELLED_REQUESTS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn probe_cli_exists(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let p = dir.join(binary);
        #[cfg(windows)]
        {
            if p.is_file() {
                return true;
            }
            for ext in ["exe", "cmd", "bat"] {
                if dir.join(format!("{binary}.{ext}")).is_file() {
                    return true;
                }
            }
            false
        }
        #[cfg(not(windows))]
        {
            p.is_file()
        }
    })
}

fn is_agent_signed_in(agent: &str) -> bool {
    let home = home_dir();
    match agent {
        "codex" => {
            std::env::var_os("OPENAI_API_KEY").is_some_and(|v| !v.is_empty())
                || home.join(".codex/auth.json").is_file()
        }
        "grok" => {
            std::env::var_os("XAI_API_KEY").is_some_and(|v| !v.is_empty())
                || home.join(".grok/config.json").is_file()
                || home.join(".config/grok/auth.json").is_file()
        }
        _ => false,
    }
}

fn avatar_capability(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut agents = Vec::new();
    for agent in ["codex", "grok"] {
        if probe_cli_exists(agent) {
            let status = if is_agent_signed_in(agent) {
                "ready"
            } else {
                "signed-out"
            };
            agents.push(json!({ "agent": agent, "status": status }));
        }
    }
    to_host_value(json!({ "agents": agents }))
}

pub(crate) fn validate_generate_request(
    params: &Option<Value>,
) -> Result<(&str, &str, &str), String> {
    let params = params
        .as_ref()
        .ok_or_else(|| "Invalid avatar generation args".to_string())?;
    let request_id = params
        .get("requestId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| "Invalid requestId".to_string())?;
    let description = params
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_DESCRIPTION_CHARS)
        .ok_or_else(|| "Invalid description".to_string())?;
    let agent = params
        .get("agent")
        .and_then(Value::as_str)
        .filter(|&a| a == "codex" || a == "grok")
        .ok_or_else(|| "Unsupported avatar agent".to_string())?;
    Ok((request_id, description, agent))
}

fn avatar_generate(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let (request_id, _description, agent) = validate_generate_request(&params)?;
    if let Ok(mut guard) = cancelled().lock() {
        if guard.remove(request_id) {
            return Ok(json!({ "ok": false, "error": "canceled", "agent": agent }));
        }
    }
    if !probe_cli_exists(agent) {
        return Ok(json!({ "ok": false, "error": "unavailable", "agent": agent }));
    }
    if !is_agent_signed_in(agent) {
        return Ok(json!({ "ok": false, "error": "signed-out", "agent": agent }));
    }
    Ok(json!({ "ok": false, "error": "no-image", "agent": agent }))
}

fn avatar_cancel(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(id) = params
        .as_ref()
        .and_then(|v| v.get("requestId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
    {
        if let Ok(mut guard) = cancelled().lock() {
            guard.insert(id.to_string());
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("avatarGeneration.capability", avatar_capability),
    ("avatarGeneration.generate", avatar_generate),
    ("avatarGeneration.cancel", avatar_cancel),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_avatar_generation_request_bounds() {
        assert!(validate_generate_request(&Some(json!({
            "requestId": "req-1",
            "description": "a robot mascot",
            "agent": "codex"
        })))
        .is_ok());

        assert!(validate_generate_request(&Some(json!({
            "requestId": "req-1",
            "description": " ",
            "agent": "codex"
        })))
        .is_err());

        assert!(validate_generate_request(&Some(json!({
            "requestId": "req-1",
            "description": "ok",
            "agent": "unknown"
        })))
        .is_err());
    }
}
