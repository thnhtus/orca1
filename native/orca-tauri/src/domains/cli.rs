use super::api::{to_host_value, Ctx, Routes};
use serde_json::Value;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

fn node_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn resolve_cli_install_paths() -> (Option<PathBuf>, PathBuf, Option<PathBuf>) {
    let exe = std::env::current_exe().ok();
    let home = home_dir();

    #[cfg(target_os = "macos")]
    {
        let bin_dir = if Path::new("/usr/local/bin").exists() {
            PathBuf::from("/usr/local/bin")
        } else {
            home.join(".local/bin")
        };
        let target = bin_dir.join("orca");
        let launcher = exe.as_ref().and_then(|p| {
            p.parent()
                .map(|dir| dir.join("../Resources/cli/orca"))
                .filter(|cand| cand.exists())
                .or_else(|| Some(p.clone()))
        });
        (Some(bin_dir), target, launcher)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let bin_dir = home.join(".local/bin");
        let target = bin_dir.join("orca");
        let launcher = exe.as_ref().and_then(|p| {
            p.parent()
                .map(|dir| dir.join("resources/cli/orca"))
                .filter(|cand| cand.exists())
                .or_else(|| Some(p.clone()))
        });
        (Some(bin_dir), target, launcher)
    }

    #[cfg(windows)]
    {
        let local_app = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"));
        let bin_dir = local_app.join("Programs/Orca/cli");
        let target = bin_dir.join("orca.cmd");
        let launcher = exe;
        (Some(bin_dir), target, launcher)
    }
}

fn path_contains_dir(dir: &Path) -> Option<bool> {
    let path_var = std::env::var_os("PATH")?;
    let needle = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    Some(std::env::split_paths(&path_var).any(|entry| {
        std::fs::canonicalize(&entry).unwrap_or(entry) == needle
    }))
}

pub(crate) fn compute_local_cli_status(
    bin_dir: Option<&Path>,
    command_path: &Path,
    launcher_path: Option<&Path>,
) -> ValueStatus {
    let current_target = std::fs::read_link(command_path)
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let exists = command_path.exists() || command_path.is_symlink();
    let state = if !exists {
        "not_installed"
    } else if let (Some(cur), Some(launcher)) = (&current_target, launcher_path) {
        let cur_canon = std::fs::canonicalize(cur).unwrap_or_else(|_| PathBuf::from(cur));
        let launch_canon = std::fs::canonicalize(launcher).unwrap_or_else(|_| launcher.to_path_buf());
        if cur_canon == launch_canon {
            "installed"
        } else {
            "conflict"
        }
    } else if command_path.is_file() {
        "installed"
    } else {
        "stale"
    };

    ValueStatus {
        platform: node_platform(),
        command_name: "orca",
        command_path: exists.then(|| command_path.to_string_lossy().into_owned()),
        path_directory: bin_dir.map(|p| p.to_string_lossy().into_owned()),
        path_configured: bin_dir.and_then(path_contains_dir),
        launcher_path: launcher_path.map(|p| p.to_string_lossy().into_owned()),
        install_method: Some(if cfg!(windows) { "wrapper" } else { "symlink" }),
        supported: launcher_path.is_some(),
        state,
        current_target,
        unsupported_reason: launcher_path.is_none().then_some("launcher_missing"),
        detail: None,
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ValueStatus {
    platform: &'static str,
    command_name: &'static str,
    command_path: Option<String>,
    path_directory: Option<String>,
    path_configured: Option<bool>,
    launcher_path: Option<String>,
    install_method: Option<&'static str>,
    supported: bool,
    state: &'static str,
    current_target: Option<String>,
    unsupported_reason: Option<&'static str>,
    detail: Option<String>,
}

fn cli_get_install_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let (bin_dir, target, launcher) = resolve_cli_install_paths();
    to_host_value(compute_local_cli_status(
        bin_dir.as_deref(),
        &target,
        launcher.as_deref(),
    ))
}

fn cli_install(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let (bin_dir, target, launcher) = resolve_cli_install_paths();
    if let Some(ref dir) = bin_dir {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("create CLI dir {}: {e}", dir.display()))?;
    }
    if let Some(ref launcher_path) = launcher {
        if target.exists() || target.is_symlink() {
            let _ = std::fs::remove_file(&target);
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(launcher_path, &target)
                .map_err(|e| format!("symlink CLI {}: {e}", target.display()))?;
        }
        #[cfg(windows)]
        {
            let script = format!("@echo off\r\n\"{}\" %*\r\n", launcher_path.display());
            std::fs::write(&target, script)
                .map_err(|e| format!("write CLI wrapper {}: {e}", target.display()))?;
        }
    }
    to_host_value(compute_local_cli_status(
        bin_dir.as_deref(),
        &target,
        launcher.as_deref(),
    ))
}

fn cli_remove(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let (bin_dir, target, launcher) = resolve_cli_install_paths();
    if target.exists() || target.is_symlink() {
        std::fs::remove_file(&target)
            .map_err(|e| format!("remove CLI {}: {e}", target.display()))?;
    }
    to_host_value(compute_local_cli_status(
        bin_dir.as_deref(),
        &target,
        launcher.as_deref(),
    ))
}

fn wsl_unsupported_status(detail: Option<String>) -> Result<Value, String> {
    to_host_value(ValueStatus {
        platform: node_platform(),
        command_name: "orca",
        command_path: None,
        path_directory: None,
        path_configured: None,
        launcher_path: None,
        install_method: None,
        supported: false,
        state: "unsupported",
        current_target: None,
        unsupported_reason: Some("platform_not_supported"),
        detail,
    })
}

fn cli_get_wsl_install_status(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    #[cfg(not(windows))]
    {
        let _ = params;
        wsl_unsupported_status(None)
    }
    #[cfg(windows)]
    {
        let distro = params
            .as_ref()
            .and_then(|v| v.get("distro"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut cmd = Command::new("wsl.exe");
        if let Some(d) = distro {
            cmd.args(["-d", d]);
        }
        cmd.args(["--", "which", "orca"]);
        let Ok(out) = cmd.output() else {
            return wsl_unsupported_status(Some("wsl.exe not available".to_string()));
        };
        let path_out = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let installed = out.status.success() && !path_out.is_empty();
        to_host_value(ValueStatus {
            platform: "win32",
            command_name: "orca",
            command_path: installed.then_some(path_out),
            path_directory: Some("~/.local/bin".to_string()),
            path_configured: Some(true),
            launcher_path: None,
            install_method: Some("symlink"),
            supported: true,
            state: if installed {
                "installed"
            } else {
                "not_installed"
            },
            current_target: None,
            unsupported_reason: None,
            detail: None,
        })
    }
}

fn cli_install_wsl(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    #[cfg(not(windows))]
    {
        let _ = params;
        wsl_unsupported_status(None)
    }
    #[cfg(windows)]
    {
        let _ = Command::new("wsl.exe");
        cli_get_wsl_install_status(_ctx, params)
    }
}

fn cli_remove_wsl(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    #[cfg(not(windows))]
    {
        let _ = params;
        wsl_unsupported_status(None)
    }
    #[cfg(windows)]
    {
        let distro = params
            .as_ref()
            .and_then(|v| v.get("distro"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut cmd = Command::new("wsl.exe");
        if let Some(d) = distro {
            cmd.args(["-d", d]);
        }
        cmd.args(["--", "rm", "-f", "$HOME/.local/bin/orca"]);
        let _ = cmd.status();
        cli_get_wsl_install_status(_ctx, params)
    }
}

pub const ROUTES: Routes = &[
    ("cli.getInstallStatus", cli_get_install_status),
    ("cli.install", cli_install),
    ("cli.remove", cli_remove),
    ("cli.getWslInstallStatus", cli_get_wsl_install_status),
    ("cli.installWsl", cli_install_wsl),
    ("cli.removeWsl", cli_remove_wsl),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_not_installed_and_installed_status() {
        let base = std::env::temp_dir().join("orca-cli-status-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let launcher = base.join("launcher");
        std::fs::write(&launcher, "#!/bin/sh\n").unwrap();
        let link = base.join("orca");

        let missing = compute_local_cli_status(Some(&base), &link, Some(&launcher));
        assert_eq!(missing.state, "not_installed");
        assert!(missing.supported);

        #[cfg(unix)]
        std::os::unix::fs::symlink(&launcher, &link).unwrap();
        #[cfg(unix)]
        {
            let installed = compute_local_cli_status(Some(&base), &link, Some(&launcher));
            assert_eq!(installed.state, "installed");
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
