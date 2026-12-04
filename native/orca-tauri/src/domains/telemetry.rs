use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use tauri::Emitter;

const CI_ENV_VARS: &[&str] = &[
    "CI",
    "GITHUB_ACTIONS",
    "GITLAB_CI",
    "CIRCLECI",
    "TRAVIS",
    "BUILDKITE",
    "JENKINS_URL",
    "TEAMCITY_VERSION",
];

const BANNERS: &[&str] = &[
    "none",
    "none",
    "plain_bring",
    "colored_bring",
    "plain_everyday",
    "colored_everyday",
];

const MAIN_OWNED_TELEMETRY_EVENTS: &[&str] = &[
    "agent_dashboard_enabled",
    "agent_token_usage_daily",
    "native_chat_picker_accepts_daily",
    "browser_extension_installed",
    "browser_extension_used",
    "browser_extensions_banner_assigned",
    "app_starred_orca",
    "codex_history_move_status",
    "codex_legacy_history_import",
    "legacy_journal_retirement",
    "daemon_adopted",
    "daemon_async_io_health",
    "daemon_audit_eligibility",
    "daemon_pty_cwd_denied",
    "daemon_pty_cwd_readable",
    "daemon_pty_cwd_denial_capture",
    "star_nag_outcome",
    "feature_interaction_usage_bucket_reached",
    "first_agent_interaction",
    "meaningful_activity_day",
    "native_chat_prompt_submitted",
    "plugin_installed",
    "ssh_remote_runtime_resolved",
    "ssh_host_server_decided",
    "ssh_host_server_conversion",
    "ssh_host_server_deploy_failed",
    "ssh_host_server_move",
    "ssh_host_server_legacy_relay_bridge",
    "wsl_move",
    "wsl_move_orchestrator",
    "wsl_move_undo",
    "wsl_usage_snapshot",
];

const MAX_CONSENT_MUTATIONS_PER_SESSION: usize = 5;
static CONSENT_MUTATIONS: AtomicUsize = AtomicUsize::new(0);

fn is_env_truthy(val: Option<&str>) -> bool {
    matches!(
        val.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true")
    )
}

pub fn resolve_consent_from<F>(settings: &Value, env_lookup: F) -> Value
where
    F: Fn(&str) -> Option<String>,
{
    if is_env_truthy(env_lookup("DO_NOT_TRACK").as_deref()) {
        return json!({ "effective": "disabled", "reason": "do_not_track" });
    }
    if is_env_truthy(env_lookup("ORCA_TELEMETRY_DISABLED").as_deref()) {
        return json!({ "effective": "disabled", "reason": "orca_disabled" });
    }
    if CI_ENV_VARS
        .iter()
        .any(|var| env_lookup(var).is_some_and(|v| !v.is_empty()))
    {
        return json!({ "effective": "disabled", "reason": "ci" });
    }

    let Some(telemetry) = settings.get("telemetry").and_then(Value::as_object) else {
        return json!({ "effective": "pending_banner" });
    };
    match telemetry.get("optedIn").and_then(Value::as_bool) {
        Some(true) => json!({ "effective": "enabled" }),
        Some(false) => json!({ "effective": "disabled", "reason": "user_opt_out" }),
        None => json!({ "effective": "pending_banner" }),
    }
}

pub fn banner_for_install(install_id: &str) -> &'static str {
    let mut hasher = Sha256::new();
    hasher.update(format!("browser-extensions-banner:{install_id}").as_bytes());
    let digest = hasher.finalize();
    let bucket = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) as usize;
    BANNERS[bucket % BANNERS.len()]
}

fn consume_consent_mutation_token() -> bool {
    CONSENT_MUTATIONS
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |current| {
            (current < MAX_CONSENT_MUTATIONS_PER_SESSION).then_some(current + 1)
        })
        .is_ok()
}

fn read_settings_or_empty(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(storage::read_optional_profile_state_domain(app, "settings")?
        .unwrap_or_else(|| json!({})))
}

fn telemetry_get_consent_state(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let settings = read_settings_or_empty(ctx.app)?;
    Ok(resolve_consent_from(&settings, |k| std::env::var(k).ok()))
}

fn telemetry_set_opt_in(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(opted_in) = params
        .as_ref()
        .and_then(|v| v.get("optedIn"))
        .and_then(Value::as_bool)
    else {
        return Ok(Value::Null);
    };

    let mut settings = read_settings_or_empty(ctx.app)?;
    let current_opted_in = settings
        .get("telemetry")
        .and_then(|t| t.get("optedIn"))
        .and_then(Value::as_bool);

    // A repeat opt-out must not rewrite settings or consume a mutation token.
    if !opted_in && current_opted_in == Some(false) {
        return Ok(Value::Null);
    }
    if opted_in && !consume_consent_mutation_token() {
        return Ok(Value::Null);
    }

    let Some(settings_obj) = settings.as_object_mut() else {
        return Err("settings domain is not an object".to_string());
    };
    let mut telemetry_obj = settings_obj
        .get("telemetry")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            let mut m = Map::new();
            m.insert("installId".into(), Value::String(String::new()));
            m.insert("existedBeforeTelemetryRelease".into(), Value::Bool(true));
            m
        });
    telemetry_obj.insert("optedIn".into(), Value::Bool(opted_in));
    if !opted_in {
        telemetry_obj.insert("sharingWasOff".into(), Value::Bool(true));
    } else {
        telemetry_obj.insert("sharingWasOff".into(), Value::Bool(false));
    }
    let updated_telemetry = Value::Object(telemetry_obj);
    settings_obj.insert("telemetry".into(), updated_telemetry.clone());

    storage::write_profile_state_domain(ctx.app, "settings", &settings, None)?;
    let _ = ctx.window.emit(
        "host:settings:changed",
        json!({ "telemetry": updated_telemetry }),
    );
    Ok(Value::Null)
}

fn telemetry_acknowledge_banner(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut settings = read_settings_or_empty(ctx.app)?;
    let Some(telemetry) = settings.get("telemetry").and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    let existed = telemetry
        .get("existedBeforeTelemetryRelease")
        .and_then(Value::as_bool)
        == Some(true);
    let opted_in_null = telemetry
        .get("optedIn")
        .map(Value::is_null)
        .unwrap_or(true);
    if !existed || !opted_in_null {
        return Ok(Value::Null);
    }
    if !consume_consent_mutation_token() {
        return Ok(Value::Null);
    }

    let mut next_telemetry = telemetry.clone();
    next_telemetry.insert("optedIn".into(), Value::Bool(true));
    next_telemetry.insert("sharingWasOff".into(), Value::Bool(false));
    let updated_telemetry = Value::Object(next_telemetry);
    if let Some(obj) = settings.as_object_mut() {
        obj.insert("telemetry".into(), updated_telemetry.clone());
    }
    storage::write_profile_state_domain(ctx.app, "settings", &settings, None)?;
    let _ = ctx.window.emit(
        "host:settings:changed",
        json!({ "telemetry": updated_telemetry }),
    );
    Ok(Value::Null)
}

fn telemetry_assign_browser_extensions_banner(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let mut settings = read_settings_or_empty(ctx.app)?;
    let consent = resolve_consent_from(&settings, |k| std::env::var(k).ok());
    if consent.get("effective").and_then(Value::as_str) != Some("enabled") {
        return Ok(json!({ "status": "not_enrolled" }));
    }

    let install_id = settings
        .get("telemetry")
        .and_then(|t| t.get("installId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let extensions_enabled = settings
        .get("browserExtensionsEnabled")
        .and_then(Value::as_bool)
        == Some(true);

    let ui = storage::read_optional_profile_state_domain(ctx.app, "ui")?.unwrap_or_else(|| json!({}));
    let seen_tour = ui
        .get("contextualToursSeenIds")
        .and_then(Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("browser-extensions")));
    let has_interaction = ui
        .get("featureInteractions")
        .and_then(|fi| fi.get("browser-extensions"))
        .is_some_and(|v| !v.is_null() && *v != Value::Bool(false));

    let Some(install_id) = install_id else {
        return Ok(json!({ "status": "not_ready" }));
    };
    if !extensions_enabled || seen_tour || has_interaction {
        return Ok(json!({ "status": "not_ready" }));
    }

    if let Some(existing) = settings
        .get("telemetry")
        .and_then(|t| t.get("browserExtensionsBanner"))
        .and_then(Value::as_object)
    {
        if existing.get("reported").and_then(Value::as_bool) == Some(true) {
            if let Some(banner) = existing.get("banner").and_then(Value::as_str) {
                if BANNERS.contains(&banner) {
                    return Ok(json!({ "status": "active", "banner": banner }));
                }
            }
        }
    }

    let banner = banner_for_install(&install_id);
    let assigned = json!({
        "banner": banner,
        "assignedAt": storage::now_millis(),
        "hadExtensions": false,
        "reported": true,
    });
    if let Some(telemetry_obj) = settings
        .get_mut("telemetry")
        .and_then(Value::as_object_mut)
    {
        telemetry_obj.insert("browserExtensionsBanner".into(), assigned);
        let updated_telemetry = Value::Object(telemetry_obj.clone());
        storage::write_profile_state_domain(ctx.app, "settings", &settings, None)?;
        let _ = ctx.window.emit(
            "host:settings:changed",
            json!({ "telemetry": updated_telemetry }),
        );
    }
    Ok(json!({ "status": "active", "banner": banner }))
}

fn telemetry_track(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(name) = params
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Bool(false));
    };
    if MAIN_OWNED_TELEMETRY_EVENTS.contains(&name) {
        return Ok(Value::Bool(false));
    }
    if let Some(props) = params.as_ref().and_then(|v| v.get("props")) {
        if !props.is_null() && !props.is_object() {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(false))
}

pub const ROUTES: Routes = &[
    ("telemetryGetConsentState.call", telemetry_get_consent_state),
    ("telemetrySetOptIn.call", telemetry_set_opt_in),
    (
        "telemetryAcknowledgeBanner.call",
        telemetry_acknowledge_banner,
    ),
    (
        "telemetryAssignBrowserExtensionsBanner.call",
        telemetry_assign_browser_extensions_banner,
    ),
    ("telemetryTrack.call", telemetry_track),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_telemetry_consent_precedence() {
        let enabled_settings = json!({ "telemetry": { "optedIn": true } });
        let disabled_settings = json!({ "telemetry": { "optedIn": false } });
        let pending_settings = json!({ "telemetry": { "optedIn": null } });

        assert_eq!(
            resolve_consent_from(&enabled_settings, |k| {
                (k == "DO_NOT_TRACK").then(|| "1".to_string())
            }),
            json!({ "effective": "disabled", "reason": "do_not_track" })
        );
        assert_eq!(
            resolve_consent_from(&enabled_settings, |k| {
                (k == "ORCA_TELEMETRY_DISABLED").then(|| "true".to_string())
            }),
            json!({ "effective": "disabled", "reason": "orca_disabled" })
        );
        assert_eq!(
            resolve_consent_from(&enabled_settings, |k| (k == "CI").then(|| "1".to_string())),
            json!({ "effective": "disabled", "reason": "ci" })
        );
        assert_eq!(
            resolve_consent_from(&enabled_settings, |_| None),
            json!({ "effective": "enabled" })
        );
        assert_eq!(
            resolve_consent_from(&disabled_settings, |_| None),
            json!({ "effective": "disabled", "reason": "user_opt_out" })
        );
        assert_eq!(
            resolve_consent_from(&pending_settings, |_| None),
            json!({ "effective": "pending_banner" })
        );
    }

    #[test]
    fn assigns_deterministic_banner_bucket_and_rejects_main_owned_events() {
        let b1 = banner_for_install("install-123");
        let b2 = banner_for_install("install-123");
        assert_eq!(b1, b2);
        assert!(BANNERS.contains(&b1));
        assert!(MAIN_OWNED_TELEMETRY_EVENTS.contains(&"plugin_installed"));
    }
}
