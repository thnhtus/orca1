use super::api::{Ctx, Routes};
use crate::{os_shell, storage};
use serde_json::{json, Value};
use std::process::Command;
use tauri::Emitter;

const ORCA_GITHUB_URL: &str = "https://github.com/stablyai/orca";
const STAR_NAG_COOLDOWN_MS: u64 = 3 * 24 * 60 * 60 * 1000;
const STAR_NAG_INITIAL_THRESHOLD: u64 = 3;

fn read_ui_or_empty(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(storage::read_optional_profile_state_domain(app, "ui")?.unwrap_or_else(|| json!({})))
}

fn write_ui_and_emit(ctx: &Ctx<'_>, ui: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(ctx.app, "ui", ui, None)?;
    let _ = ctx.window.emit("host:ui:stateChanged", ui);
    Ok(())
}

fn is_cooldown_active(ui: &Value, now_ms: u64) -> bool {
    ui.get("starNagDeferredUntil")
        .and_then(Value::as_u64)
        .is_some_and(|until| until > now_ms)
}

fn is_gh_authenticated() -> bool {
    Command::new("gh")
        .args(["auth", "status"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn defer_star_nag(ctx: &Ctx<'_>) -> Result<(), String> {
    let mut ui = read_ui_or_empty(ctx.app)?;
    let now = storage::now_millis();
    let current_threshold = ui
        .get("starNagNextThreshold")
        .and_then(Value::as_u64)
        .unwrap_or(STAR_NAG_INITIAL_THRESHOLD);
    let next_threshold = current_threshold.saturating_mul(2).max(STAR_NAG_INITIAL_THRESHOLD);
    if let Some(obj) = ui.as_object_mut() {
        obj.insert("starNagNextThreshold".into(), Value::from(next_threshold));
        obj.insert(
            "starNagDeferredUntil".into(),
            Value::from(now.saturating_add(STAR_NAG_COOLDOWN_MS)),
        );
    }
    write_ui_and_emit(ctx, &ui)?;
    let _ = ctx.window.emit("host:starNag:hide", ());
    Ok(())
}

fn complete_star_nag(ctx: &Ctx<'_>) -> Result<(), String> {
    let mut ui = read_ui_or_empty(ctx.app)?;
    if let Some(obj) = ui.as_object_mut() {
        obj.insert("starNagCompleted".into(), Value::Bool(true));
        obj.insert("starNagDeferredUntil".into(), Value::Null);
    }
    write_ui_and_emit(ctx, &ui)?;
    let _ = ctx.window.emit("host:starNag:hide", ());
    Ok(())
}

fn star_nag_dismiss(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    defer_star_nag(ctx)?;
    Ok(Value::Null)
}

fn star_nag_later(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    defer_star_nag(ctx)?;
    Ok(Value::Null)
}

fn star_nag_complete(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    complete_star_nag(ctx)?;
    Ok(Value::Null)
}

fn star_nag_disable(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    complete_star_nag(ctx)?;
    Ok(Value::Null)
}

fn star_nag_open_web(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    os_shell::open_external_url(ORCA_GITHUB_URL)?;
    defer_star_nag(ctx)?;
    Ok(Value::Null)
}

fn star_nag_star_orca(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let starred = Command::new("gh")
        .args(["api", "-X", "PUT", "/user/starred/stablyai/orca"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if starred {
        complete_star_nag(ctx)?;
    }
    Ok(Value::Bool(starred))
}

fn star_nag_force_show(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mode = if is_gh_authenticated() { "gh" } else { "web" };
    let _ = ctx
        .window
        .emit("host:starNag:show", json!({ "mode": mode, "surface": "card" }));
    Ok(Value::Null)
}

fn star_nag_agent_value_moment(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let ui = read_ui_or_empty(ctx.app)?;
    if ui.get("starNagCompleted").and_then(Value::as_bool) == Some(true)
        || is_cooldown_active(&ui, storage::now_millis())
    {
        return Ok(json!({ "status": "skipped" }));
    }
    let mode = if is_gh_authenticated() { "gh" } else { "web" };
    Ok(json!({ "status": "ready", "mode": mode }))
}

fn star_nag_show_agent_value_moment(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let mode = if is_gh_authenticated() { "gh" } else { "web" };
    let _ = ctx.window.emit(
        "host:starNag:show",
        json!({ "mode": mode, "surface": "toast" }),
    );
    Ok(Value::Null)
}

fn star_nag_onboarding_completed(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let ui = read_ui_or_empty(ctx.app)?;
    if ui.get("starNagCompleted").and_then(Value::as_bool) == Some(true)
        || is_cooldown_active(&ui, storage::now_millis())
    {
        return Ok(Value::Null);
    }
    let mode = if is_gh_authenticated() { "gh" } else { "web" };
    let _ = ctx
        .window
        .emit("host:starNag:show", json!({ "mode": mode, "surface": "card" }));
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("starNag.dismiss", star_nag_dismiss),
    ("starNag.later", star_nag_later),
    ("starNag.complete", star_nag_complete),
    ("starNag.disable", star_nag_disable),
    ("starNag.openWeb", star_nag_open_web),
    ("starNag.starOrca", star_nag_star_orca),
    ("starNag.forceShow", star_nag_force_show),
    ("starNag.agentValueMoment", star_nag_agent_value_moment),
    (
        "starNag.showAgentValueMoment",
        star_nag_show_agent_value_moment,
    ),
    (
        "starNag.onboardingCompleted",
        star_nag_onboarding_completed,
    ),
];
