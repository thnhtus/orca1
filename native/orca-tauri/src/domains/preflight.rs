use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

const MAX_PROBE_COMMANDS: usize = 128;

fn expand_tilde(raw: &str) -> PathBuf {
    let rest = raw
        .strip_prefix("~/")
        .or_else(|| if cfg!(windows) { raw.strip_prefix("~\\") } else { None });
    if let Some(sub) = rest {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(sub);
        }
    }
    PathBuf::from(raw)
}

fn candidate_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path_env) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_env));
    }
    #[cfg(unix)]
    {
        for sys in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
            let p = PathBuf::from(sys);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home_dir = PathBuf::from(home);
        for rel in [
            ".local/bin",
            ".cargo/bin",
            ".bun/bin",
            ".nvm/current/bin",
            "bin",
        ] {
            let p = home_dir.join(rel);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }
    }
    dirs
}

pub fn command_exists_in_search_paths(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() || trimmed.contains(['\0', '\r', '\n']) {
        return false;
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        let candidate = expand_tilde(trimmed);
        return candidate.is_file();
    }
    for dir in candidate_bin_dirs() {
        if dir.join(trimmed).is_file() {
            return true;
        }
        #[cfg(target_os = "windows")]
        for ext in [".exe", ".cmd", ".bat"] {
            if dir.join(format!("{trimmed}{ext}")).is_file() {
                return true;
            }
        }
    }
    false
}

fn command_succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub fn classify_zcode_version_output(output: &str, success: bool) -> &'static str {
    if output.contains("Cannot find package '@zcode/tui'")
        || output.contains("Cannot find module '@zcode/tui'")
        || output.contains("Cannot find package \"@zcode/tui\"")
        || output.contains("Cannot find module \"@zcode/tui\"")
    {
        return "missing-tui";
    }
    if success {
        "interactive"
    } else {
        "unknown"
    }
}

fn preflight_check(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let git_installed = command_exists_in_search_paths("git");
    let gh_installed = command_exists_in_search_paths("gh");
    let gh_authenticated = gh_installed && command_succeeds("gh", &["auth", "status"]);
    let glab_installed = command_exists_in_search_paths("glab");
    let glab_authenticated = glab_installed && command_succeeds("glab", &["auth", "status"]);

    Ok(json!({
        "git": { "installed": git_installed },
        "gh": { "installed": gh_installed, "authenticated": gh_authenticated },
        "glab": { "installed": glab_installed, "authenticated": glab_authenticated },
    }))
}

fn preflight_probe_commands(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let raw = params
        .as_ref()
        .and_then(|v| v.get("commands"))
        .and_then(Value::as_array)
        .ok_or_else(|| "preflight.probeCommands requires a commands array".to_string())?;
    if raw.len() > MAX_PROBE_COMMANDS {
        return Err("preflight.probeCommands exceeded command limit".to_string());
    }
    let mut found = Vec::new();
    for item in raw {
        if let Some(cmd) = item.as_str() {
            if command_exists_in_search_paths(cmd) {
                found.push(Value::String(cmd.to_string()));
            }
        }
    }
    Ok(Value::Array(found))
}

fn preflight_zcode_interactive_capability(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if !command_exists_in_search_paths("zcode") {
        return Ok(Value::String("unknown".to_string()));
    }
    let Ok(output) = Command::new("zcode").arg("--version").output() else {
        return Ok(Value::String("unknown".to_string()));
    };
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(Value::String(
        classify_zcode_version_output(&combined, output.status.success()).to_string(),
    ))
}

fn preflight_detect_remote_agents(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let connection_id = params
        .as_ref()
        .and_then(|v| v.get("connectionId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "preflight.detectRemoteAgents requires connectionId".to_string())?;
    Err(format!("SSH host '{connection_id}' is not connected in Tauri host"))
}

fn preflight_detect_remote_windows_terminal_capabilities(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let connection_id = params
        .as_ref()
        .and_then(|v| v.get("connectionId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "preflight.detectRemoteWindowsTerminalCapabilities requires connectionId".to_string()
        })?;
    Err(format!("SSH host '{connection_id}' is not connected in Tauri host"))
}

pub const ROUTES: Routes = &[
    ("preflight.check", preflight_check),
    ("preflight.probeCommands", preflight_probe_commands),
    (
        "preflight.zcodeInteractiveCapability",
        preflight_zcode_interactive_capability,
    ),
    ("preflight.detectRemoteAgents", preflight_detect_remote_agents),
    (
        "preflight.detectRemoteWindowsTerminalCapabilities",
        preflight_detect_remote_windows_terminal_capabilities,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_zcode_missing_tui_output() {
        assert_eq!(
            classify_zcode_version_output("Error: Cannot find package '@zcode/tui'", false),
            "missing-tui"
        );
        assert_eq!(
            classify_zcode_version_output("zcode 1.2.3", true),
            "interactive"
        );
        assert_eq!(
            classify_zcode_version_output("timed out", false),
            "unknown"
        );
    }

    #[test]
    fn probes_explicit_file_path_and_rejects_empty_or_missing() {
        let dir = std::env::temp_dir().join("orca-preflight-probe-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("mock-agent");
        std::fs::write(&bin, "ok").unwrap();

        assert!(command_exists_in_search_paths(&bin.to_string_lossy()));
        assert!(!command_exists_in_search_paths(""));
        assert!(!command_exists_in_search_paths(
            &dir.join("missing").to_string_lossy()
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
