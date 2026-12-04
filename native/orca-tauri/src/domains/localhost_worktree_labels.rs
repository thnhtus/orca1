use super::api::{to_host_value, Ctx, Routes};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};

const MAX_HOST_LABEL_LEN: usize = 48;

#[derive(Clone)]
struct RegisteredRoute {
    target_host: String,
    target_port: u16,
    is_https: bool,
}

#[derive(Default)]
struct ProxyState {
    listen_port: Option<u16>,
    routes: HashMap<String, RegisteredRoute>,
    route_keys: HashMap<String, String>,
}

static PROXY_STATE: OnceLock<Mutex<ProxyState>> = OnceLock::new();

fn proxy_state() -> &'static Mutex<ProxyState> {
    PROXY_STATE.get_or_init(|| Mutex::new(ProxyState::default()))
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    matches!(bare.as_str(), "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | "::")
}

fn connectable_loopback_host(host: &str) -> String {
    let bare = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    match bare.as_str() {
        "0.0.0.0" | "localhost" => "127.0.0.1".to_string(),
        "::" | "::1" => "127.0.0.1".to_string(),
        other => other.to_string(),
    }
}

pub(crate) fn parse_loopback_target_url(raw: &str) -> Result<(String, u16, String, bool), String> {
    let trimmed = raw.trim();
    let (is_https, rest) = if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else {
        return Err("Localhost label target is not a valid URL.".to_string());
    };

    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("Localhost label target is not a valid URL.".to_string());
    }

    let (host, port_str) = if authority.starts_with('[') {
        let Some(end_bracket) = authority.find(']') else {
            return Err("Localhost label target is not a valid URL.".to_string());
        };
        let host = &authority[..=end_bracket];
        let after = &authority[end_bracket + 1..];
        let port = after.strip_prefix(':');
        (host, port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h, Some(p))
    } else {
        (authority, None)
    };

    if !is_loopback_host(host) {
        return Err("Localhost label target is not an allowed workspace port.".to_string());
    }

    let default_port = if is_https { 443 } else { 80 };
    let port = match port_str {
        Some(p) => p
            .parse::<u16>()
            .map_err(|_| "Localhost label target has an invalid port.".to_string())?,
        None => default_port,
    };

    Ok((
        connectable_loopback_host(host),
        port,
        path_part.to_string(),
        is_https,
    ))
}

pub(crate) fn slugify_worktree_label(value: &str) -> String {
    let mut cleaned = String::new();
    let mut prev_dash = false;
    for ch in value.trim().to_ascii_lowercase().chars() {
        if ch == '\'' || ch == '"' {
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            cleaned.push(ch);
            prev_dash = false;
        } else if !prev_dash && !cleaned.is_empty() {
            cleaned.push('-');
            prev_dash = true;
        }
        if cleaned.len() >= MAX_HOST_LABEL_LEN {
            break;
        }
    }
    let trimmed = cleaned.trim_end_matches('-');
    if trimmed.is_empty() {
        "workspace".to_string()
    } else {
        trimmed.to_string()
    }
}

fn build_host_label(project_name: &str, worktree_name: &str) -> String {
    let proj = slugify_worktree_label(project_name);
    let wt_trimmed = worktree_name.trim().trim_end_matches("main").trim();
    if wt_trimmed.is_empty() || wt_trimmed.eq_ignore_ascii_case("main") {
        return proj;
    }
    let wt = slugify_worktree_label(wt_trimmed);
    let combined = format!("{wt}-{proj}");
    combined
        .chars()
        .take(MAX_HOST_LABEL_LEN)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

fn handle_proxy_connection(mut client: TcpStream) {
    let _ = client.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut buf = vec![0u8; 16 * 1024];
    let Ok(n) = client.read(&mut buf) else {
        return;
    };
    if n == 0 {
        return;
    }
    let req_str = String::from_utf8_lossy(&buf[..n]);
    let host_header = req_str
        .lines()
        .find_map(|line| {
            let (name, val) = line.split_once(':')?;
            name.trim().eq_ignore_ascii_case("host").then(|| val.trim())
        })
        .unwrap_or("");
    let hostname = host_header
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let label = hostname.strip_suffix(".orca.localhost").unwrap_or("");

    let route = proxy_state()
        .lock()
        .ok()
        .and_then(|guard| guard.routes.get(label).cloned());

    let Some(route) = route else {
        let _ = client.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if route.is_https {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    }

    let Ok(mut upstream) = TcpStream::connect((route.target_host.as_str(), route.target_port))
    else {
        let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let _ = upstream.write_all(&buf[..n]);
    let mut resp_buf = Vec::new();
    let _ = upstream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut tmp = [0u8; 8192];
    while let Ok(read_n) = upstream.read(&mut tmp) {
        if read_n == 0 {
            break;
        }
        resp_buf.extend_from_slice(&tmp[..read_n]);
        if resp_buf.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    let _ = client.write_all(&resp_buf);
}

fn ensure_proxy_listener() -> Result<u16, String> {
    let mut guard = proxy_state()
        .lock()
        .map_err(|_| "localhost proxy lock poisoned".to_string())?;
    if let Some(port) = guard.listen_port {
        return Ok(port);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|e| format!("bind localhost proxy listener: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("read localhost proxy addr: {e}"))?
        .port();
    guard.listen_port = Some(port);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || handle_proxy_connection(stream));
        }
    });
    Ok(port)
}

fn register_route(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "Invalid localhost label route.".to_string())?;
    let required_str = |key: &str| -> Result<String, String> {
        params
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("Invalid localhost label {key}."))
    };

    let target_url = required_str("targetUrl")?;
    let project_name = required_str("projectName")?;
    let worktree_name = required_str("worktreeName")?;
    let (target_host, target_port, target_path, is_https) = parse_loopback_target_url(&target_url)?;
    let proxy_port = ensure_proxy_listener()?;

    let route_key = format!(
        "{}\0{}\0{}:{}{}",
        params.get("worktreeId").and_then(Value::as_str).unwrap_or(""),
        worktree_name,
        target_host,
        target_port,
        target_path
    );
    let base_label = build_host_label(&project_name, &worktree_name);

    let mut guard = proxy_state()
        .lock()
        .map_err(|_| "localhost proxy lock poisoned".to_string())?;
    let label = if let Some(existing) = guard.route_keys.get(&route_key) {
        existing.clone()
    } else if !guard.routes.contains_key(&base_label) {
        base_label
    } else {
        let mut suffix = 2usize;
        loop {
            let candidate = format!("{base_label}-{suffix}");
            if !guard.routes.contains_key(&candidate) {
                break candidate;
            }
            suffix += 1;
        }
    };

    let registered = RegisteredRoute {
        target_host,
        target_port,
        is_https,
    };
    guard.routes.insert(label.clone(), registered);
    guard.route_keys.insert(route_key, label.clone());

    let url = format!("http://{label}.orca.localhost:{proxy_port}{target_path}");
    to_host_value(serde_json::json!({
        "url": url,
        "label": label,
    }))
}

pub const ROUTES: Routes = &[("localhostWorktreeLabels.register", register_route)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_loopback_targets_and_builds_slugs() {
        let ok = parse_loopback_target_url("http://localhost:5173/app").unwrap();
        assert_eq!(ok.0, "127.0.0.1");
        assert_eq!(ok.1, 5173);
        assert_eq!(ok.2, "/app");

        assert!(parse_loopback_target_url("http://example.com:8080/").is_err());
        assert!(parse_loopback_target_url("file:///etc/passwd").is_err());
        assert_eq!(build_host_label("My App", "feat/login"), "feat-login-my-app");
    }
}
