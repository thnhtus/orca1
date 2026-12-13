use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

fn active_move_distros() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn emit_progress(ctx: &Ctx<'_>, distro: &str, phase: &str, message: &str) {
    let _ = ctx.window.emit(
        "host:wslMove:progress",
        json!({
            "distro": distro,
            "phase": phase,
            "message": message,
        }),
    );
}

fn wsl_move_preview(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let distro = params
        .as_ref()
        .and_then(|p| p.get("distro"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !cfg!(windows) {
        return Ok(json!({
            "ok": false,
            "reason": "wsl_move_unavailable",
            "distro": distro,
        }));
    }
    Ok(json!({
        "ok": false,
        "reason": "wsl_move_nothing_new",
        "distro": distro,
    }))
}

fn wsl_move_start(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let distro = params
        .as_ref()
        .and_then(|p| p.get("distro"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !cfg!(windows) {
        return Ok(json!({
            "ok": false,
            "reason": "wsl_move_unavailable",
        }));
    }
    emit_progress(ctx, distro, "checking", "Checking WSL move prerequisites");
    Ok(json!({
        "ok": false,
        "reason": "wsl_move_unavailable",
    }))
}

fn wsl_move_list_unfinished(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let list = storage::read_optional_profile_state_domain(ctx.app, "wslMoveUnfinished")?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    Ok(Value::Array(list))
}

fn wsl_move_is_running(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let running = active_move_distros()
        .lock()
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    Ok(Value::Bool(running))
}

fn wsl_move_cancel(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let distro = params
        .as_ref()
        .and_then(|p| p.get("distro").and_then(Value::as_str).or_else(|| p.as_str()));
    let removed = match distro {
        Some(d) => active_move_distros()
            .lock()
            .map(|mut s| s.remove(d))
            .unwrap_or(false),
        None => false,
    };
    Ok(Value::Bool(removed))
}

fn wsl_move_list_pending_renderer_rewrites(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let list = storage::read_optional_profile_state_domain(ctx.app, "wslMovePendingRewrites")?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    Ok(Value::Array(list))
}

fn wsl_move_record_store_rewritten(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let migration_id = params
        .as_ref()
        .and_then(|p| p.get("migrationId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut list = storage::read_optional_profile_state_domain(ctx.app, "wslMovePendingRewrites")?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    list.retain(|entry| entry.get("migrationId").and_then(Value::as_str) != Some(migration_id));
    storage::write_profile_state_domain(ctx.app, "wslMovePendingRewrites", &Value::Array(list), None)?;
    Ok(json!({ "recorded": true }))
}

fn wsl_move_use_project_here_again(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("wslMove.useProjectHereAgain requires project")?;
    let kind = args.get("kind").and_then(Value::as_str).unwrap_or("repo");
    let id = args.get("id").and_then(Value::as_str).ok_or("id is required")?;
    let domain = if kind == "folder" {
        "folderWorkspaces"
    } else {
        "repos"
    };
    let mut rows = storage::read_optional_profile_state_domain(ctx.app, domain)?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut released = false;
    for row in &mut rows {
        if row.get("id").and_then(Value::as_str) == Some(id) {
            if let Some(obj) = row.as_object_mut() {
                if obj.remove("wslMovedTo").is_some() {
                    released = true;
                }
            }
        }
    }
    if released {
        storage::write_profile_state_domain(ctx.app, domain, &Value::Array(rows), None)?;
        let _ = ctx.window.emit("host:repos:changed", ());
    }
    Ok(json!({ "ok": true, "released": released }))
}

fn wsl_move_list_orchestrator(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if !cfg!(windows) {
        return Ok(Value::Array(Vec::new()));
    }
    let list = storage::read_optional_profile_state_domain(ctx.app, "wslMoveOrchestrator")?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    Ok(Value::Array(list))
}

fn wsl_move_orchestrator_user_action(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

fn wsl_move_orchestrator_project_opened(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

fn wsl_move_answer_orchestrator_slept_panes(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("wslMove.preview", wsl_move_preview),
    ("wslMove.start", wsl_move_start),
    ("wslMove.listUnfinished", wsl_move_list_unfinished),
    ("wslMove.isRunning", wsl_move_is_running),
    ("wslMove.cancel", wsl_move_cancel),
    (
        "wslMove.listPendingRendererRewrites",
        wsl_move_list_pending_renderer_rewrites,
    ),
    (
        "wslMove.recordStoreRewritten",
        wsl_move_record_store_rewritten,
    ),
    (
        "wslMove.useProjectHereAgain",
        wsl_move_use_project_here_again,
    ),
    ("wslMove.listOrchestrator", wsl_move_list_orchestrator),
    (
        "wslMove.orchestratorUserAction",
        wsl_move_orchestrator_user_action,
    ),
    (
        "wslMove.orchestratorProjectOpened",
        wsl_move_orchestrator_project_opened,
    ),
    (
        "wslMove.answerOrchestratorSleptPanes",
        wsl_move_answer_orchestrator_slept_panes,
    ),
];
