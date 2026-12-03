use super::api::{to_host_value, Ctx, Routes};
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppIdentity {
    name: String,
    #[serde(rename = "isDev")]
    is_dev: bool,
    #[serde(rename = "devLabel")]
    dev_label: Option<String>,
    #[serde(rename = "devBranch")]
    dev_branch: Option<String>,
    #[serde(rename = "devWorktreeName")]
    dev_worktree_name: Option<String>,
    #[serde(rename = "devRepoRoot")]
    dev_repo_root: Option<String>,
    #[serde(rename = "dockBadgeLabel")]
    dock_badge_label: Option<String>,
}

const MAX_LABEL_LENGTH: usize = 80;

fn clean_env_value(value: Option<String>) -> Option<String> {
    let trimmed = value?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() > MAX_LABEL_LENGTH {
        let mut out = trimmed.chars().take(MAX_LABEL_LENGTH - 3).collect::<String>();
        out.push_str("...");
        return Some(out);
    }
    Some(trimmed)
}

fn last_path_segment(value: &str) -> String {
    let normalized = value.replace('\\', "/");
    normalized
        .split('/')
        .rfind(|s| !s.is_empty())
        .unwrap_or(value)
        .to_string()
}

fn format_label(branch: Option<&str>, worktree_name: Option<&str>) -> Option<String> {
    match (branch, worktree_name) {
        (Some(b), Some(w)) => {
            if b == w || last_path_segment(b) == w {
                Some(w.to_string())
            } else {
                Some(format!("{w} @ {b}"))
            }
        }
        (Some(b), None) => Some(b.to_string()),
        (None, Some(w)) => Some(w.to_string()),
        (None, None) => None,
    }
}

fn resolve_identity() -> AppIdentity {
    // Mirrors Electron getDevInstanceIdentity(!app.isPackaged).
    // Tauri debug build maps to dev; release maps to packaged.
    let is_dev = cfg!(debug_assertions);

    if !is_dev {
        return AppIdentity {
            name: "Orca".to_string(),
            is_dev: false,
            dev_label: None,
            dev_branch: None,
            dev_worktree_name: None,
            dev_repo_root: None,
            dock_badge_label: None,
        };
    }

    let repo_root = clean_env_value(std::env::var("ORCA_DEV_REPO_ROOT").ok());
    let branch = clean_env_value(std::env::var("ORCA_DEV_BRANCH").ok());
    let cwd_basename = std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    let worktree_name = clean_env_value(std::env::var("ORCA_DEV_WORKTREE_NAME").ok())
        .or_else(|| clean_env_value(repo_root.as_ref().map(|r| last_path_segment(r))))
        .or_else(|| clean_env_value(cwd_basename));
    let dev_label = clean_env_value(std::env::var("ORCA_DEV_INSTANCE_LABEL").ok())
        .or_else(|| format_label(branch.as_deref(), worktree_name.as_deref()));
    let dock_title = clean_env_value(std::env::var("ORCA_DEV_DOCK_TITLE").ok()).or_else(|| {
        Some(format!(
            "Orca: {}",
            branch.as_deref().or(dev_label.as_deref()).unwrap_or("dev")
        ))
    });

    AppIdentity {
        name: dock_title.unwrap_or_else(|| "Orca".to_string()),
        is_dev: true,
        dev_label,
        dev_branch: branch,
        dev_worktree_name: worktree_name,
        dev_repo_root: repo_root,
        dock_badge_label: None,
    }
}

fn app_get_identity(_ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    to_host_value(resolve_identity())
}

fn is_ventura_requirement(minimum_macos_version: &serde_json::Value) -> bool {
    minimum_macos_version
        .as_str()
        .map(|s| s.split('.').next() == Some("13"))
        .unwrap_or(false)
}

fn get_intel_ventura_support(model_identifier: &str) -> &'static str {
    const VENTURA_INTEL_MODELS: &[(&str, i32, i32)] = &[
        ("MacBookAir", 8, 9),
        ("MacBookPro", 14, 16),
        ("MacBook", 10, 10),
        ("Macmini", 8, 8),
        ("iMacPro", 1, 1),
        ("iMac", 18, 20),
        ("MacPro", 7, 7),
    ];

    for (name, min_major, max_major) in VENTURA_INTEL_MODELS {
        if !model_identifier.starts_with(name) {
            continue;
        }
        let rest = &model_identifier[name.len()..];
        let mut parts = rest.split(',');
        let major_str = parts.next().unwrap_or("");
        let minor_str = parts.next().unwrap_or("");
        if parts.next().is_some() {
            return "unknown";
        }
        let Ok(major) = major_str.parse::<i32>() else {
            return "unknown";
        };
        let Ok(minor) = minor_str.parse::<i32>() else {
            return "unknown";
        };
        if major < 1 || minor < 1 {
            return "unknown";
        }
        if major < *min_major {
            return "unsupported";
        }
        return if major <= *max_major { "supported" } else { "unknown" };
    }
    "unknown"
}

fn read_intel_ventura_support() -> &'static str {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.model"])
        .output();
    let Ok(output) = output else {
        return "unknown";
    };
    if !output.status.success() {
        return "unknown";
    }
    let model = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if model.is_empty() {
        return "unknown";
    }
    get_intel_ventura_support(&model)
}

fn runs_under_rosetta() -> bool {
    Command::new("/usr/sbin/sysctl")
        .args(["-n", "sysctl.proc_translated"])
        .output()
        .map(|output| output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "1")
        .unwrap_or(false)
}

fn app_get_macos_upgrade_support(
    _ctx: &Ctx<'_>,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let minimum_macos_version = params.unwrap_or(serde_json::Value::Null);

    if std::env::consts::OS != "macos" {
        return to_host_value("unknown");
    }

    // Every Apple Silicon Mac supports macOS 13 through 26.
    if std::env::consts::ARCH == "aarch64" || runs_under_rosetta() {
        return to_host_value("supported");
    }

    if !is_ventura_requirement(&minimum_macos_version) {
        return to_host_value("unknown");
    }

    to_host_value(read_intel_ventura_support())
}

fn app_quit(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ctx.app.exit(0);
    Ok(serde_json::Value::Null)
}

fn app_restart(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    ctx.app.restart();
}

fn app_reload(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    use tauri::Manager;
    let webview = ctx
        .app
        .get_webview_window(ctx.window.label())
        .ok_or_else(|| format!("window '{}' not found", ctx.window.label()))?;
    webview
        .eval("window.location.reload()")
        .map_err(|error| format!("reload window: {error}"))?;
    Ok(serde_json::Value::Null)
}

pub const ROUTES: Routes = &[
    ("app.getIdentity", app_get_identity),
    ("app.getMacosUpgradeSupport", app_get_macos_upgrade_support),
    ("app.quit", app_quit),
    ("app.relaunch", app_restart),
    ("app.restart", app_restart),
    ("app.reload", app_reload),
];
