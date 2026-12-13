use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

type ManagerCacheEntry = (Value, u64);

fn retained_scopes() -> &'static Mutex<HashSet<String>> {
    static SCOPES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SCOPES.get_or_init(|| Mutex::new(HashSet::new()))
}

fn manager_cache() -> &'static Mutex<HashMap<String, ManagerCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, ManagerCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn validate_owner(request: &Value) -> Result<(String, String), String> {
    let owner = request
        .get("owner")
        .and_then(Value::as_object)
        .ok_or("An automation owner is required for external automation requests.")?;
    let authority = owner
        .get("authority")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("An automation owner is required for external automation requests.")?;
    let selector = owner
        .get("selector")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("An automation owner is required for external automation requests.")?;
    Ok((authority.to_string(), selector.to_string()))
}

fn owner_cache_key(authority: &str, selector: &str) -> String {
    format!("{authority}::{selector}")
}

fn openclaw_jobs_path() -> Option<PathBuf> {
    let base = std::env::var_os("OPENCLAW_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".openclaw"))
        })?;
    let jobs = base.join("cron").join("jobs.json");
    jobs.is_file().then_some(jobs)
}

fn probe_local_openclaw_manager() -> Option<Value> {
    let jobs_path = openclaw_jobs_path()?;
    let content = fs::read_to_string(&jobs_path).ok()?;
    let parsed: Value = serde_json::from_str(&content).ok()?;
    let jobs_raw = parsed
        .get("jobs")
        .and_then(Value::as_array)
        .or_else(|| parsed.as_array())?;
    let manager_id = "openclaw:local";
    let jobs: Vec<Value> = jobs_raw
        .iter()
        .filter_map(|job| {
            let id = job.get("id").and_then(Value::as_str)?;
            let name = job.get("name").and_then(Value::as_str).unwrap_or(id);
            let schedule = job
                .get("schedule")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let enabled = job.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let prompt = job
                .get("prompt")
                .and_then(Value::as_str)
                .map(str::to_string);
            let preview = prompt
                .as_deref()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect::<String>();
            Some(json!({
                "id": id,
                "managerId": manager_id,
                "provider": "openclaw",
                "name": name,
                "schedule": schedule,
                "rawSchedule": schedule,
                "enabled": enabled,
                "state": if enabled { "enabled" } else { "paused" },
                "prompt": prompt,
                "promptPreview": preview,
                "nextRunAt": job.get("nextRunAt").cloned().unwrap_or(Value::Null),
                "lastRunAt": job.get("lastRunAt").cloned().unwrap_or(Value::Null),
                "lastStatus": job.get("lastStatus").cloned().unwrap_or(Value::Null),
                "lastError": job.get("lastError").cloned().unwrap_or(Value::Null),
                "workdir": job.get("workdir").cloned().unwrap_or(Value::Null),
                "runCount": job.get("runCount").and_then(Value::as_u64).unwrap_or(0),
                "runs": [],
            }))
        })
        .collect();

    Some(json!({
        "id": manager_id,
        "provider": "openclaw",
        "label": "OpenClaw",
        "targetLabel": "Local",
        "target": { "type": "local" },
        "status": "available",
        "error": Value::Null,
        "canManage": true,
        "jobs": jobs,
    }))
}

fn automations_list_external_manager_for_owner(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let request = params.ok_or("automations.listExternalManagerForOwner requires request")?;
    let (authority, selector) = validate_owner(&request)?;
    let key = owner_cache_key(&authority, &selector);
    let updated_at = now_epoch_ms();

    let manager = if authority == "local" {
        probe_local_openclaw_manager().unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let result = json!({
        "manager": manager,
        "error": Value::Null,
        "updatedAt": updated_at,
    });
    if let Ok(mut cache) = manager_cache().lock() {
        cache.insert(key, (result.clone(), updated_at));
    }
    Ok(result)
}

fn automations_run_external_action_for_owner(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let request = params.ok_or("automations.runExternalActionForOwner requires request")?;
    let (authority, _selector) = validate_owner(&request)?;
    if authority != "local" {
        return Err("External automation actions on remote SSH hosts require an active SSH session.".to_string());
    }
    let job_id = request
        .get("jobId")
        .and_then(Value::as_str)
        .ok_or("jobId is required")?;
    let action = request
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action is required")?;
    let verb = match action {
        "pause" | "resume" | "run" | "delete" => action,
        other => return Err(format!("Unsupported external automation action: {other}")),
    };

    let output = Command::new("openclaw")
        .args(["cron", verb, job_id])
        .output()
        .map_err(|e| format!("Failed to launch openclaw CLI: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("openclaw cron {verb} failed with status {}", output.status)
        } else {
            stderr
        });
    }
    Ok(Value::Null)
}

fn automations_retain_external_scopes(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let mut keys = HashSet::new();
    if let Some(owners) = params
        .as_ref()
        .and_then(|p| p.get("owners"))
        .and_then(Value::as_array)
    {
        for owner in owners {
            if let (Some(auth), Some(sel)) = (
                owner.get("authority").and_then(Value::as_str),
                owner.get("selector").and_then(Value::as_str),
            ) {
                keys.insert(owner_cache_key(auth, sel));
            }
        }
    }
    if let Ok(mut scope_guard) = retained_scopes().lock() {
        *scope_guard = keys.clone();
    }
    if let Ok(mut cache) = manager_cache().lock() {
        cache.retain(|k, _| keys.contains(k));
    }
    Ok(Value::Null)
}

fn canonical_host_id(host_id: &str) -> Option<String> {
    let trimmed = host_id.trim();
    if trimmed == "local" {
        Some("local".to_string())
    } else if trimmed.starts_with("ssh:") && trimmed.len() > 4 {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn automations_snapshot_workspace_name(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("automations.snapshotWorkspaceName requires args")?;
    let workspace_id = args
        .get("workspaceId")
        .and_then(Value::as_str)
        .ok_or("workspaceId is required")?;
    let display_name = args
        .get("displayName")
        .and_then(Value::as_str)
        .ok_or("displayName is required")?;
    let Some(host_id) = args
        .get("hostId")
        .and_then(Value::as_str)
        .and_then(canonical_host_id)
    else {
        return Ok(json!(0));
    };

    let Some(Value::Array(mut runs)) =
        storage::read_optional_profile_state_domain(ctx.app, "automationRuns")?
    else {
        return Ok(json!(0));
    };

    let mut updated = 0_u64;
    for run in &mut runs {
        let Some(obj) = run.as_object_mut() else {
            continue;
        };
        let target_matches = obj
            .get("workspaceTarget")
            .and_then(Value::as_object)
            .map(|t| {
                t.get("id").and_then(Value::as_str) == Some(workspace_id)
                    && t.get("hostId").and_then(Value::as_str) == Some(host_id.as_str())
            })
            .unwrap_or_else(|| {
                obj.get("workspaceId").and_then(Value::as_str) == Some(workspace_id)
                    && obj
                        .get("hostId")
                        .and_then(Value::as_str)
                        .unwrap_or("local")
                        == host_id
            });
        if target_matches {
            obj.insert(
                "workspaceDisplayName".to_string(),
                Value::String(display_name.to_string()),
            );
            updated += 1;
        }
    }
    if updated > 0 {
        storage::write_profile_state_domain(ctx.app, "automationRuns", &Value::Array(runs), None)?;
    }
    Ok(json!(updated))
}

pub const ROUTES: Routes = &[
    (
        "automations.listExternalManagerForOwner",
        automations_list_external_manager_for_owner,
    ),
    (
        "automations.runExternalActionForOwner",
        automations_run_external_action_for_owner,
    ),
    (
        "automations.retainExternalScopes",
        automations_retain_external_scopes,
    ),
    (
        "automations.snapshotWorkspaceName",
        automations_snapshot_workspace_name,
    ),
];
