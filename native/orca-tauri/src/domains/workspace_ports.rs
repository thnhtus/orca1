use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

fn node_platform_str() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

fn normalize_connect_host(bind_host: &str) -> String {
    let bare = bind_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if bare == "0.0.0.0" || bare == "::" || bare == "*" || bare.is_empty() {
        "localhost".to_string()
    } else {
        bare.to_string()
    }
}

pub(crate) fn is_allowed_probe_host(host: &str) -> bool {
    let bare = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    matches!(bare.as_str(), "localhost" | "127.0.0.1" | "::1")
}

#[derive(Clone)]
struct WorktreeCandidate {
    id: String,
    repo_id: String,
    display_name: String,
    path: String,
}

fn load_local_worktrees(app: &tauri::AppHandle, filter_repo_id: Option<&str>) -> Vec<WorktreeCandidate> {
    let mut out = Vec::new();
    let Ok(Some(Value::Array(repos))) = storage::read_optional_profile_state_domain(app, "repos") else {
        return out;
    };
    let folder_workspaces = storage::read_optional_profile_state_domain(app, "folderWorkspaces")
        .ok()
        .flatten();
    if let Some(Value::Array(folders)) = folder_workspaces {
        for folder in folders {
            if folder
                .get("connectionId")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
            {
                continue;
            }
            let Some(path) = folder.get("folderPath").and_then(Value::as_str) else {
                continue;
            };
            let id = folder
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or(path)
                .to_string();
            let repo_id = folder
                .get("repoId")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_string();
            if filter_repo_id.is_some_and(|target| target != repo_id) {
                continue;
            }
            let display_name = folder
                .get("displayName")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(path)
                .to_string();
            out.push(WorktreeCandidate {
                id,
                repo_id,
                display_name,
                path: path.to_string(),
            });
        }
    }

    for repo in repos {
        if repo
            .get("connectionId")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            continue;
        }
        let Some(repo_id) = repo.get("id").and_then(Value::as_str) else {
            continue;
        };
        if filter_repo_id.is_some_and(|target| target != repo_id) {
            continue;
        }
        let Some(repo_path) = repo.get("path").and_then(Value::as_str) else {
            continue;
        };
        let display_name = repo
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(repo_path)
            .to_string();
        out.push(WorktreeCandidate {
            id: repo_id.to_string(),
            repo_id: repo_id.to_string(),
            display_name,
            path: repo_path.to_string(),
        });
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RawListener {
    pub pid: u32,
    pub process_name: String,
    pub bind_host: String,
    pub port: u16,
}

pub(crate) fn parse_lsof_listeners(stdout: &str) -> Vec<RawListener> {
    let mut out = Vec::new();
    let mut seen: HashSet<(u32, u16, String)> = HashSet::new();
    let mut current_pid: Option<u32> = None;
    let mut current_cmd = String::new();

    for line in stdout.lines() {
        let Some(prefix) = line.chars().next() else {
            continue;
        };
        let rest = &line[prefix.len_utf8()..];
        match prefix {
            'p' => {
                current_pid = rest.trim().parse::<u32>().ok();
                current_cmd.clear();
            }
            'c' => {
                current_cmd = rest.trim().to_string();
            }
            'n' => {
                let Some(pid) = current_pid else {
                    continue;
                };
                if let Some((host_raw, port_raw)) = rest.trim().rsplit_once(':') {
                    if let Ok(port) = port_raw.parse::<u16>() {
                        let bind_host = host_raw.to_string();
                        if seen.insert((pid, port, bind_host.clone())) {
                            out.push(RawListener {
                                pid,
                                process_name: current_cmd.clone(),
                                bind_host,
                                port,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn collect_process_cwds(pids: &[u32]) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    if pids.is_empty() || cfg!(windows) {
        return map;
    }
    let pid_list: Vec<String> = pids.iter().map(u32::to_string).collect();
    let Ok(output) = Command::new("lsof")
        .args(["-a", "-p", &pid_list.join(","), "-d", "cwd", "-Fn"])
        .output()
    else {
        return map;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut cur_pid: Option<u32> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('p') {
            cur_pid = rest.trim().parse::<u32>().ok();
        } else if let Some(rest) = line.strip_prefix('n') {
            if let Some(pid) = cur_pid {
                map.insert(pid, rest.trim().to_string());
            }
        }
    }
    map
}

fn scan_raw_listeners() -> Vec<RawListener> {
    #[cfg(unix)]
    {
        let Ok(output) = Command::new("lsof")
            .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])
            .output()
        else {
            return Vec::new();
        };
        parse_lsof_listeners(&String::from_utf8_lossy(&output.stdout))
    }
    #[cfg(windows)]
    {
        let Ok(output) = Command::new("netstat")
            .args(["-ano", "-p", "TCP"])
            .output()
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 5 && cols[0] == "TCP" && cols[3] == "LISTENING" {
                if let (Some((host, port_s)), Ok(pid)) = (cols[1].rsplit_once(':'), cols[4].parse::<u32>()) {
                    if let Ok(port) = port_s.parse::<u16>() {
                        if seen.insert((pid, port, host.to_string())) {
                            out.push(RawListener {
                                pid,
                                process_name: String::new(),
                                bind_host: host.to_string(),
                                port,
                            });
                        }
                    }
                }
            }
        }
        out
    }
}

fn match_owner<'a>(
    cwd: Option<&str>,
    worktrees: &'a [WorktreeCandidate],
) -> Option<&'a WorktreeCandidate> {
    let cwd = Path::new(cwd?);
    worktrees
        .iter()
        .filter(|wt| cwd.starts_with(PathBuf::from(&wt.path)))
        .max_by_key(|wt| wt.path.len())
}

fn workspace_ports_scan(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let repo_id = params
        .as_ref()
        .and_then(|v| v.get("repoId"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    let worktrees = load_local_worktrees(ctx.app, repo_id);
    let listeners = scan_raw_listeners();
    let unique_pids: Vec<u32> = listeners
        .iter()
        .map(|l| l.pid)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let cwds = collect_process_cwds(&unique_pids);

    let mut ports = Vec::new();
    for listener in listeners {
        let connect_host = normalize_connect_host(&listener.bind_host);
        let cwd = cwds.get(&listener.pid).map(String::as_str);
        let id = format!("{}:{}:{}", listener.pid, listener.bind_host, listener.port);
        let proc_lower = listener.process_name.to_ascii_lowercase();
        let is_container = proc_lower.contains("docker")
            || proc_lower.contains("orbstack")
            || proc_lower.contains("podman")
            || proc_lower.contains("colima");

        if let Some(owner) = match_owner(cwd, &worktrees) {
            ports.push(serde_json::json!({
                "id": id,
                "kind": "workspace",
                "bindHost": listener.bind_host,
                "connectHost": connect_host,
                "port": listener.port,
                "pid": listener.pid,
                "processName": listener.process_name,
                "protocol": "http",
                "owner": {
                    "worktreeId": owner.id,
                    "repoId": owner.repo_id,
                    "displayName": owner.display_name,
                    "path": owner.path,
                    "confidence": "cwd",
                }
            }));
        } else if repo_id.is_none() {
            ports.push(serde_json::json!({
                "id": id,
                "kind": if is_container { "container" } else { "external" },
                "bindHost": listener.bind_host,
                "connectHost": connect_host,
                "port": listener.port,
                "pid": listener.pid,
                "processName": listener.process_name,
                "protocol": "http",
            }));
        }
    }

    to_host_value(serde_json::json!({
        "platform": node_platform_str(),
        "scannedAt": storage::now_millis(),
        "ports": ports,
    }))
}

fn workspace_ports_kill(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(serde_json::json!({ "ok": false, "reason": "Invalid process or port." }));
    };
    let Some(pid_u64) = params.get("pid").and_then(Value::as_u64) else {
        return Ok(serde_json::json!({ "ok": false, "reason": "Invalid process or port." }));
    };
    let Some(port_u64) = params.get("port").and_then(Value::as_u64) else {
        return Ok(serde_json::json!({ "ok": false, "reason": "Invalid process or port." }));
    };
    let (Ok(pid), Ok(port)) = (u32::try_from(pid_u64), u16::try_from(port_u64)) else {
        return Ok(serde_json::json!({ "ok": false, "reason": "Invalid process or port." }));
    };
    if pid <= 1 || pid == std::process::id() {
        return Ok(serde_json::json!({ "ok": false, "reason": "Refusing to stop system or host process." }));
    }

    // Require live workspace ownership before sending a termination signal.
    let worktrees = load_local_worktrees(
        ctx.app,
        params.get("repoId").and_then(Value::as_str),
    );
    let listeners = scan_raw_listeners();
    if !listeners.iter().any(|l| l.pid == pid && l.port == port) {
        return Ok(serde_json::json!({ "ok": false, "reason": "Port is no longer listening." }));
    }
    let cwds = collect_process_cwds(&[pid]);
    if match_owner(cwds.get(&pid).map(String::as_str), &worktrees).is_none() {
        return Ok(serde_json::json!({ "ok": false, "reason": "Process is outside active workspaces." }));
    }

    #[cfg(unix)]
    let status = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status();
    #[cfg(windows)]
    let status = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .status();

    match status {
        Ok(s) if s.success() => Ok(serde_json::json!({ "ok": true })),
        Ok(_) => Ok(serde_json::json!({ "ok": false, "reason": "Could not stop process." })),
        Err(err) => Ok(serde_json::json!({ "ok": false, "reason": err.to_string() })),
    }
}

pub(crate) fn extract_html_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title")?;
    let close = lower[start..].find('>')?;
    let body_start = start + close + 1;
    let end = lower[body_start..].find("</title>")?;
    let trimmed = html[body_start..body_start + end].trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn workspace_ports_probe_page(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let not_page = serde_json::json!({ "kind": "not-page" });
    let Some(params) = params else {
        return Ok(not_page);
    };
    let Some(host) = params.get("host").and_then(Value::as_str) else {
        return Ok(not_page);
    };
    let Some(port) = params
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
    else {
        return Ok(not_page);
    };
    let protocol = params
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or("http");
    if !is_allowed_probe_host(host) || !matches!(protocol, "http" | "https") {
        return Ok(not_page);
    }

    let formatted_host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let url = format!("{protocol}://{formatted_host}:{port}/");
    let Ok(output) = Command::new("curl")
        .args([
            "-sS",
            "-k",
            "--max-time",
            "2",
            "--max-filesize",
            "131072",
            url.as_str(),
        ])
        .output()
    else {
        return Ok(not_page);
    };
    if !output.status.success() {
        return Ok(not_page);
    }
    let body = String::from_utf8_lossy(&output.stdout);
    let trimmed = body.trim_start();
    let looks_html = trimmed.starts_with("<!DOCTYPE")
        || trimmed.starts_with("<!doctype")
        || trimmed.starts_with("<html")
        || trimmed.contains("<title");
    if !looks_html {
        return Ok(not_page);
    }
    Ok(serde_json::json!({
        "kind": "page",
        "title": extract_html_title(&body),
        "faviconDataUrl": null,
    }))
}

pub const ROUTES: Routes = &[
    ("workspacePorts.scan", workspace_ports_scan),
    ("workspacePorts.kill", workspace_ports_kill),
    ("workspacePorts.probePage", workspace_ports_probe_page),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lsof_listeners_and_validates_loopback_probes() {
        let sample = "p1234\ncnode\nn*:5173\nn127.0.0.1:3000\n";
        let listeners = parse_lsof_listeners(sample);
        assert_eq!(listeners.len(), 2);
        assert_eq!(listeners[0].port, 5173);
        assert_eq!(normalize_connect_host(&listeners[0].bind_host), "localhost");
        assert!(is_allowed_probe_host("127.0.0.1"));
        assert!(!is_allowed_probe_host("192.168.1.5"));
        assert_eq!(
            extract_html_title("<html><head><title>Vite App</title></head></html>").as_deref(),
            Some("Vite App")
        );
    }
}
