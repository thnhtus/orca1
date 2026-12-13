use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

#[derive(Default)]
struct AgentStatusState {
    statuses: HashMap<String, Value>,
    retired_panes: HashSet<String>,
    migration_unsupported: HashMap<String, Value>,
    list_verdicts: Option<Value>,
}

fn state_lock() -> &'static Mutex<AgentStatusState> {
    static STATE: OnceLock<Mutex<AgentStatusState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(AgentStatusState::default()))
}

fn identity_matches(status: &Value, identity: &Value) -> bool {
    let Some(pane_key) = identity.get("paneKey").and_then(Value::as_str) else {
        return false;
    };
    let received_at = identity.get("receivedAt").and_then(Value::as_u64);
    let state_started_at = identity.get("stateStartedAt").and_then(Value::as_u64);
    status.get("paneKey").and_then(Value::as_str) == Some(pane_key)
        && status.get("receivedAt").and_then(Value::as_u64) == received_at
        && status.get("stateStartedAt").and_then(Value::as_u64) == state_started_at
}

fn retire_pane_in_state(state: &mut AgentStatusState, pane_key: &str) {
    state.retired_panes.insert(pane_key.to_string());
    state.statuses.remove(pane_key);
}

fn restore_pane_in_state(state: &mut AgentStatusState, pane_key: &str) {
    state.retired_panes.remove(pane_key);
}

fn transfer_pane_in_state(state: &mut AgentStatusState, from_pane: &str, to_pane: &str) {
    state.retired_panes.remove(from_pane);
    state.retired_panes.remove(to_pane);
    if let Some(mut entry) = state.statuses.remove(from_pane) {
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("paneKey".to_string(), Value::String(to_pane.to_string()));
        }
        state.statuses.insert(to_pane.to_string(), entry);
    }
}

fn agent_status_get_snapshot(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
    Ok(Value::Array(guard.statuses.values().cloned().collect()))
}

fn agent_status_infer_interrupt(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let pane_key = params
        .as_ref()
        .and_then(|p| p.get("paneKey"))
        .and_then(Value::as_str);
    let Some(key) = pane_key else {
        return Ok(Value::Bool(false));
    };
    let updated = {
        let mut guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
        if let Some(entry) = guard.statuses.get_mut(key) {
            entry["state"] = json!("done");
            Some(entry.clone())
        } else {
            None
        }
    };
    if let Some(payload) = updated {
        let _ = ctx.window.emit("host:agentStatus:set", payload);
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(false))
}

fn agent_status_infer_question_answered(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let pane_key = params
        .as_ref()
        .and_then(|p| p.get("paneKey"))
        .and_then(Value::as_str);
    let Some(key) = pane_key else {
        return Ok(Value::Bool(false));
    };
    let updated = {
        let mut guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
        if let Some(entry) = guard.statuses.get_mut(key) {
            if entry.get("state").and_then(Value::as_str) == Some("needs_input") {
                entry["state"] = json!("working");
                Some(entry.clone())
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(payload) = updated {
        let _ = ctx.window.emit("host:agentStatus:set", payload);
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(false))
}

fn agent_status_has_verifiable_agent_process(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn agent_status_has_restart_offers(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn agent_status_get_migration_unsupported_snapshot(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
    Ok(Value::Array(
        guard.migration_unsupported.values().cloned().collect(),
    ))
}

fn agent_status_drop(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(pane_key) = params
        .as_ref()
        .and_then(|p| p.get("paneKey").and_then(Value::as_str).or_else(|| p.as_str()))
    {
        if let Ok(mut guard) = state_lock().lock() {
            guard.statuses.remove(pane_key);
        }
        let _ = ctx
            .window
            .emit("host:agentStatus:clear", json!({ "paneKey": pane_key }));
    }
    Ok(Value::Null)
}

fn agent_status_drop_persisted(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(ref identity) = params {
        if let Some(pane_key) = identity.get("paneKey").and_then(Value::as_str) {
            let removed = {
                let mut guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
                if guard
                    .statuses
                    .get(pane_key)
                    .map(|s| identity_matches(s, identity))
                    .unwrap_or(false)
                {
                    guard.statuses.remove(pane_key);
                    true
                } else {
                    false
                }
            };
            if removed {
                let _ = ctx
                    .window
                    .emit("host:agentStatus:clear", json!({ "paneKey": pane_key }));
            }
        }
    }
    Ok(Value::Null)
}

fn agent_status_drop_persisted_batch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let identities = params
        .as_ref()
        .and_then(|p| p.get("identities").and_then(Value::as_array).or_else(|| p.as_array()));
    if let Some(list) = identities {
        for identity in list {
            let _ = agent_status_drop_persisted(ctx, Some(identity.clone()));
        }
    }
    Ok(Value::Null)
}

fn agent_status_reconcile_ended_process(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    agent_status_drop(ctx, params)
}

fn agent_status_drop_by_tab_prefix(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let tab_id = params
        .as_ref()
        .and_then(|p| p.get("tabId").and_then(Value::as_str).or_else(|| p.as_str()));
    if let Some(tid) = tab_id {
        let cleared: Vec<String> = {
            let mut guard = state_lock().lock().map_err(|_| "agentStatus state poisoned")?;
            let keys: Vec<String> = guard
                .statuses
                .iter()
                .filter(|(k, v)| {
                    k.starts_with(tid) || v.get("tabId").and_then(Value::as_str) == Some(tid)
                })
                .map(|(k, _)| k.clone())
                .collect();
            for k in &keys {
                guard.statuses.remove(k);
            }
            keys
        };
        for key in cleared {
            let _ = ctx
                .window
                .emit("host:agentStatus:clear", json!({ "paneKey": key }));
        }
    }
    Ok(Value::Null)
}

fn agent_status_retire_pane_authority(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(pane_key) = params
        .as_ref()
        .and_then(|p| p.get("paneKey"))
        .and_then(Value::as_str)
    {
        if let Ok(mut guard) = state_lock().lock() {
            retire_pane_in_state(&mut guard, pane_key);
        }
    }
    Ok(Value::Null)
}

fn agent_status_restore_pane_authority(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(pane_key) = params
        .as_ref()
        .and_then(|p| p.get("paneKey").and_then(Value::as_str).or_else(|| p.as_str()))
    {
        if let Ok(mut guard) = state_lock().lock() {
            restore_pane_in_state(&mut guard, pane_key);
        }
    }
    Ok(Value::Null)
}

fn agent_status_transfer_pane_authority(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    if let Some(obj) = params.as_ref().and_then(Value::as_object) {
        if let (Some(from_pane), Some(to_pane)) = (
            obj.get("fromPaneKey").and_then(Value::as_str),
            obj.get("toPaneKey").and_then(Value::as_str),
        ) {
            if let Ok(mut guard) = state_lock().lock() {
                transfer_pane_in_state(&mut guard, from_pane, to_pane);
            }
        }
    }
    Ok(Value::Null)
}

fn agent_status_publish_list_verdicts(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let update = params.and_then(|p| p.get("update").cloned()).unwrap_or(Value::Null);
    if let Ok(mut guard) = state_lock().lock() {
        guard.list_verdicts = if update.is_null() { None } else { Some(update) };
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("agentStatus.getSnapshot", agent_status_get_snapshot),
    ("agentStatus.inferInterrupt", agent_status_infer_interrupt),
    (
        "agentStatus.inferQuestionAnswered",
        agent_status_infer_question_answered,
    ),
    (
        "agentStatus.hasVerifiableAgentProcess",
        agent_status_has_verifiable_agent_process,
    ),
    (
        "agentStatus.hasRestartOffers",
        agent_status_has_restart_offers,
    ),
    (
        "agentStatus.getMigrationUnsupportedSnapshot",
        agent_status_get_migration_unsupported_snapshot,
    ),
    ("agentStatus.drop", agent_status_drop),
    ("agentStatus.dropPersisted", agent_status_drop_persisted),
    (
        "agentStatus.dropPersistedBatch",
        agent_status_drop_persisted_batch,
    ),
    (
        "agentStatus.reconcileEndedProcess",
        agent_status_reconcile_ended_process,
    ),
    ("agentStatus.dropByTabPrefix", agent_status_drop_by_tab_prefix),
    (
        "agentStatus.retirePaneAuthority",
        agent_status_retire_pane_authority,
    ),
    (
        "agentStatus.restorePaneAuthority",
        agent_status_restore_pane_authority,
    ),
    (
        "agentStatus.transferPaneAuthority",
        agent_status_transfer_pane_authority,
    ),
    (
        "agentStatus.publishListVerdicts",
        agent_status_publish_list_verdicts,
    ),
];

#[cfg(test)]
mod tests {
    use super::{
        identity_matches, restore_pane_in_state, retire_pane_in_state, transfer_pane_in_state,
        AgentStatusState,
    };
    use serde_json::json;

    #[test]
    fn enforces_pane_authority_retirement_and_identity_matching() {
        let mut state = AgentStatusState::default();
        let entry = json!({
            "paneKey": "pane-1",
            "receivedAt": 100,
            "stateStartedAt": 90,
            "state": "working",
        });
        assert!(identity_matches(
            &entry,
            &json!({ "paneKey": "pane-1", "receivedAt": 100, "stateStartedAt": 90 })
        ));
        assert!(!identity_matches(
            &entry,
            &json!({ "paneKey": "pane-1", "receivedAt": 101, "stateStartedAt": 90 })
        ));

        state.statuses.insert("pane-1".into(), entry);
        transfer_pane_in_state(&mut state, "pane-1", "pane-2");
        assert!(!state.statuses.contains_key("pane-1"));
        assert_eq!(state.statuses["pane-2"]["paneKey"], "pane-2");

        retire_pane_in_state(&mut state, "pane-2");
        assert!(state.retired_panes.contains("pane-2"));
        assert!(!state.statuses.contains_key("pane-2"));

        restore_pane_in_state(&mut state, "pane-2");
        assert!(!state.retired_panes.contains("pane-2"));
    }
}
