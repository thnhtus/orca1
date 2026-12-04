use super::api::{to_host_value, Ctx, Routes};
use crate::{daemon_client, os_shell, storage};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const UNINSTALL_STEPS: &[&str] = &[
    "agent-hooks",
    "cli-command",
    "background-service",
    "hook-scripts",
    "ssh-hosts",
    "terminal-daemon",
];

static CACHED_PLAN: OnceLock<Mutex<Option<Value>>> = OnceLock::new();

fn cached_plan_slot() -> &'static Mutex<Option<Value>> {
    CACHED_PLAN.get_or_init(|| Mutex::new(None))
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub(crate) fn display_with_tilde(path: &Path, home: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(home) {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.to_string_lossy().replace('\\', "/"));
    }
    path.to_string_lossy().into_owned()
}

pub(crate) fn detect_install_identity() -> (&'static str, Option<String>, Option<String>) {
    let exe = std::env::current_exe().ok();
    #[cfg(target_os = "macos")]
    {
        if let Some(ref p) = exe {
            let s = p.to_string_lossy();
            if let Some(app_idx) = s.find(".app/Contents/") {
                let app_bundle = s[..app_idx + 4].to_string();
                let is_cask = std::path::Path::new("/opt/homebrew/Caskroom/orca").exists()
                    || std::path::Path::new("/usr/local/Caskroom/orca").exists();
                if is_cask {
                    return (
                        "mac-homebrew",
                        Some(app_bundle),
                        Some("brew uninstall --cask orca".to_string()),
                    );
                }
                return ("mac-app", Some(app_bundle), None);
            }
        }
        ("mac-app", None, None)
    }
    #[cfg(windows)]
    {
        let dir = exe
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().into_owned());
        ("windows-installer", dir, None)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(appimage) = std::env::var("APPIMAGE") {
            if !appimage.trim().is_empty() {
                return ("linux-appimage", Some(appimage), None);
            }
        }
        let app_dir = exe
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_string_lossy().into_owned());
        ("linux-package", app_dir, None)
    }
}

fn find_cli_symlink(home: &Path) -> Option<PathBuf> {
    let candidates = [
        home.join(".local/bin/orca"),
        PathBuf::from("/usr/local/bin/orca"),
        PathBuf::from("/opt/homebrew/bin/orca"),
    ];
    candidates.into_iter().find(|p| p.exists() || p.is_symlink())
}

fn find_hook_scripts_dir(user_data: &Path) -> Option<PathBuf> {
    let dir = user_data.join("hooks");
    dir.exists().then_some(dir)
}

fn find_background_service_path(home: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let plist = home.join("Library/LaunchAgents/com.stably.orca.agent.plist");
        plist.exists().then_some(plist)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let unit = home.join(".config/systemd/user/orca-daemon.service");
        unit.exists().then_some(unit)
    }
    #[cfg(windows)]
    {
        let _ = home;
        None
    }
}

fn build_plan(app: &tauri::AppHandle) -> Result<Value, String> {
    let home = home_dir();
    let user_data = storage::user_data_dir(app)?;
    let (install_kind, app_path, remove_app_command) = detect_install_identity();

    let mut agents = Vec::new();
    let claude_settings = home.join(".claude/settings.json");
    if claude_settings.exists() {
        agents.push(serde_json::json!({
            "agent": "claude",
            "paths": [{ "path": display_with_tilde(&claude_settings, &home), "orcaData": null }],
            "state": "present",
            "detail": null,
        }));
    }

    let cli_command = find_cli_symlink(&home).map(|p| {
        serde_json::json!({
            "commandName": "orca",
            "location": display_with_tilde(&p, &home),
            "state": "present",
            "detail": null,
        })
    });

    let background_service = find_background_service_path(&home).map(|p| {
        serde_json::json!({
            "location": display_with_tilde(&p, &home),
            "state": "present",
            "detail": null,
        })
    });

    let hook_scripts = find_hook_scripts_dir(&user_data).map(|p| {
        serde_json::json!({
            "location": display_with_tilde(&p, &home),
            "state": "present",
            "detail": null,
        })
    });

    let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
    let sock =
        daemon_client::daemon_socket_path(&runtime_dir, daemon_client::DAEMON_PROTOCOL_VERSION);
    #[cfg(unix)]
    let daemon_live =
        daemon_client::probe_unix_endpoint(&sock) == daemon_client::EndpointLiveness::Occupied;
    #[cfg(not(unix))]
    let daemon_live = sock.exists();
    let terminal_daemon = daemon_live.then(|| {
        serde_json::json!({
            "location": display_with_tilde(&user_data, &home),
            "state": "present",
            "detail": null,
        })
    });

    let mut hosts = Vec::new();
    if let Ok(Some(Value::Array(items))) = storage::read_optional_profile_state_domain(app, "repos") {
        let mut seen = std::collections::HashSet::new();
        for repo in items {
            if let Some(conn) = repo
                .get("connectionId")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                if seen.insert(conn.to_string()) {
                    hosts.push(serde_json::json!({
                        "hostId": conn,
                        "label": conn,
                        "connected": false,
                        "state": "needs-user",
                        "detail": null,
                    }));
                }
            }
        }
    }

    Ok(serde_json::json!({
        "installKind": install_kind,
        "agents": agents,
        "cliCommand": cli_command,
        "backgroundService": background_service,
        "hookScripts": hook_scripts,
        "hosts": hosts,
        "terminalDaemon": terminal_daemon,
        "otherOrcaBuildName": null,
        "appPath": app_path,
        "removeAppCommand": remove_app_command,
    }))
}

fn orca_uninstall_get_plan(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let plan = build_plan(ctx.app)?;
    if let Ok(mut guard) = cached_plan_slot().lock() {
        *guard = Some(plan.clone());
    }
    Ok(plan)
}

fn orca_uninstall_run_step(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "Unknown uninstall step: missing".to_string())?;
    let step = params
        .get("step")
        .and_then(Value::as_str)
        .ok_or_else(|| "Unknown uninstall step: missing".to_string())?;
    if !UNINSTALL_STEPS.contains(&step) {
        return Err(format!("Unknown uninstall step: {step}"));
    }

    let mut plan = if let Ok(guard) = cached_plan_slot().lock() {
        match guard.clone() {
            Some(existing) => existing,
            None => build_plan(ctx.app)?,
        }
    } else {
        build_plan(ctx.app)?
    };

    let home = home_dir();
    let user_data = storage::user_data_dir(ctx.app)?;
    match step {
        "agent-hooks" => {
            if let Ok(mut settings) = storage::read_profile_state_domain(ctx.app, "settings") {
                if let Some(obj) = settings.as_object_mut() {
                    obj.insert("agentStatusHooksEnabled".to_string(), Value::Bool(false));
                    let _ =
                        storage::write_profile_state_domain(ctx.app, "settings", &settings, None);
                }
            }
            if let Some(Value::Array(agents)) = plan.get_mut("agents") {
                for entry in agents {
                    if let Some(obj) = entry.as_object_mut() {
                        obj.insert("state".to_string(), Value::String("removed".to_string()));
                    }
                }
            }
        }
        "cli-command" => {
            if let Some(cli) = find_cli_symlink(&home) {
                let res = std::fs::remove_file(&cli);
                if let Some(Value::Object(entry)) = plan.get_mut("cliCommand") {
                    match res {
                        Ok(()) => {
                            entry.insert("state".to_string(), Value::String("removed".to_string()));
                        }
                        Err(err) => {
                            entry.insert("state".to_string(), Value::String("error".to_string()));
                            entry.insert("detail".to_string(), Value::String(err.to_string()));
                        }
                    }
                }
            }
        }
        "background-service" => {
            if let Some(service_path) = find_background_service_path(&home) {
                let res = std::fs::remove_file(&service_path);
                if let Some(Value::Object(entry)) = plan.get_mut("backgroundService") {
                    match res {
                        Ok(()) => {
                            entry.insert("state".to_string(), Value::String("removed".to_string()));
                        }
                        Err(err) => {
                            entry.insert("state".to_string(), Value::String("error".to_string()));
                            entry.insert("detail".to_string(), Value::String(err.to_string()));
                        }
                    }
                }
            }
        }
        "hook-scripts" => {
            if let Some(hooks_dir) = find_hook_scripts_dir(&user_data) {
                let res = std::fs::remove_dir_all(&hooks_dir);
                if let Some(Value::Object(entry)) = plan.get_mut("hookScripts") {
                    match res {
                        Ok(()) => {
                            entry.insert("state".to_string(), Value::String("removed".to_string()));
                        }
                        Err(err) => {
                            entry.insert("state".to_string(), Value::String("error".to_string()));
                            entry.insert("detail".to_string(), Value::String(err.to_string()));
                        }
                    }
                }
            }
        }
        "terminal-daemon" => {
            let runtime_dir = daemon_client::resolve_daemon_runtime_dir(&user_data);
            let sock = daemon_client::daemon_socket_path(
                &runtime_dir,
                daemon_client::DAEMON_PROTOCOL_VERSION,
            );
            if sock.exists() {
                let _ = std::fs::remove_file(&sock);
            }
            if let Some(Value::Object(entry)) = plan.get_mut("terminalDaemon") {
                entry.insert("state".to_string(), Value::String("removed".to_string()));
            }
        }
        _ => {}
    }

    if let Ok(mut guard) = cached_plan_slot().lock() {
        *guard = Some(plan.clone());
    }
    to_host_value(plan)
}

fn orca_uninstall_finish(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let action = params
        .as_ref()
        .and_then(|v| v.get("action"))
        .and_then(Value::as_str)
        .unwrap_or("quit");
    let app_path = cached_plan_slot()
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .and_then(|p| p.get("appPath").and_then(Value::as_str).map(str::to_string))
        .or_else(|| detect_install_identity().1);

    if action == "reveal-app" {
        if let Some(path) = app_path {
            os_shell::reveal_in_file_manager(Path::new(&path))?;
        }
        return Ok(Value::Null);
    }
    if action == "quit" {
        ctx.app.exit(0);
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("orcaUninstall.getPlan", orca_uninstall_get_plan),
    ("orcaUninstall.runStep", orca_uninstall_run_step),
    ("orcaUninstall.finish", orca_uninstall_finish),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_tilde_paths_and_detects_install_kind() {
        let home = PathBuf::from("/Users/tester");
        assert_eq!(
            display_with_tilde(&home.join(".local/bin/orca"), &home),
            "~/.local/bin/orca"
        );
        let (kind, _, _) = detect_install_identity();
        assert!(!kind.is_empty());
    }
}
