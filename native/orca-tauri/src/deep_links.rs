//! D1.4 deep links & `orca://` forwarding: argv + second-instance hand-off into the pending
//! queues that `domains::ui` serves to the renderer, following `src/main/startup/deep-link-state.ts`.
//!
//! Only one process owns the instance lock, so a second launch forwards its argv to the running
//! host over a loopback socket (`ORCA_TAURI_INSTANCE_ADDR`) and exits instead of opening a window.

use crate::domains::ui;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_FORWARD_BYTES: u64 = 64 * 1024;
const RESEND_WINDOW: Duration = Duration::from_secs(3);
const BURST_LIMIT: usize = 5;

fn instance_addr_path(user_data: &Path) -> PathBuf {
    user_data.join("orca-tauri.instance")
}

/// Writes the running host's loopback address so a later launch can hand its argv over.
pub fn publish_instance_addr(user_data: &Path, addr: &str) -> Result<(), String> {
    let path = instance_addr_path(user_data);
    let temp = path.with_extension("instance.tmp");
    std::fs::write(&temp, addr).map_err(|error| format!("write {}: {error}", temp.display()))?;
    std::fs::rename(&temp, &path).map_err(|error| format!("rename instance addr: {error}"))
}

pub fn read_instance_addr(user_data: &Path) -> Option<String> {
    std::fs::read_to_string(instance_addr_path(user_data))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub fn clear_instance_addr(user_data: &Path) {
    let _ = std::fs::remove_file(instance_addr_path(user_data));
}

/// Sends this launch's argv to the running host; false when no live instance accepted it.
pub fn forward_to_running_instance(user_data: &Path, argv: &[String]) -> bool {
    let Some(addr) = read_instance_addr(user_data) else {
        return false;
    };
    let Ok(mut stream) = TcpStream::connect(&addr) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(RESEND_WINDOW));
    let line = argv.join("\n");
    stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok()
}

/// One-shot listener on loopback: each accepted connection carries an argv block for `deliver`.
pub fn spawn_instance_listener(
    deliver: impl Fn(&[String]) + Send + 'static,
) -> Result<String, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|error| format!("bind instance: {error}"))?;
    let addr = listener
        .local_addr()
        .map_err(|error| format!("instance addr: {error}"))?
        .to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut buffer = String::new();
            let _ = stream.take(MAX_FORWARD_BYTES).read_to_string(&mut buffer);
            let argv: Vec<String> = buffer
                .split('\n')
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .collect();
            if !argv.is_empty() {
                deliver(&argv);
            }
        }
    });
    Ok(addr)
}

/// Same values `URL` would expose for `orca://` links: host means the `//` authority.
struct OrcaUrl<'a> {
    host: &'a str,
    path: &'a str,
    query: &'a str,
}

fn parse_orca_url(value: &str) -> Option<OrcaUrl<'_>> {
    let rest = value.trim().strip_prefix("orca://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, query),
        None => (rest, ""),
    };
    let host = rest.split_once('/').map_or(rest, |(host, _)| host);
    // URL.pathname keeps its leading slash; `orca://bot` has none to keep.
    let path = rest.strip_prefix(host).unwrap_or("");
    Some(OrcaUrl {
        host,
        path: if path.is_empty() { "/" } else { path },
        query,
    })
}

fn is_share_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=128).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

/// `parseShareId` for skills/bots: a bare id, `orca://<kind>/share/<id>`, or an Orca share https URL.
fn parse_share_id(value: &str, kind: &str) -> Option<String> {
    let trimmed = value.trim();
    if is_share_id(trimmed) {
        return Some(trimmed.to_string());
    }
    let path_of = |path: &str| -> Option<String> {
        let path = path.trim_matches('/');
        let rest = path.strip_prefix(&format!("{kind}/share/"))?;
        let id = rest.trim_end_matches('/');
        (!id.contains('/') && is_share_id(id)).then(|| id.to_string())
    };
    if trimmed.starts_with("orca://") {
        let url = parse_orca_url(trimmed)?;
        return path_of(&format!("{}{}", url.host, url.path));
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or(authority)
        .split(':')
        .next()?;
    let production = matches!(host, "app.orca.dev" | "share.orca.dev" | "share.onorca.dev");
    let development = matches!(host, "localhost" | "127.0.0.1");
    if !(scheme == "https" && production || scheme == "http" && development) {
        return None;
    }
    path_of(&format!("/{path}"))
}

/// `isPluginInstallLinkArgument`: anything shaped like `orca://plugins/` or `orca://plugins?`.
fn is_plugin_install_link(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.starts_with("orca://plugins/") || lower.starts_with("orca://plugins?")
}

fn plugin_install_link(argv: &[String]) -> Option<String> {
    argv.iter()
        .find(|value| is_plugin_install_link(value))
        .map(|value| value.trim().chars().take(2049).collect())
}

/// `parseBotDeepLink`/`parseBotAccessRequestDeepLink`/`parseConnectorLinkDeepLink`, kept in their
/// `BotDeepLinkOutcome` shapes so the renderer's pull handler stays identical to Electron's.
fn parse_bot_link(value: &str) -> Option<Value> {
    let url = parse_orca_url(value)?;
    let segments: Vec<&str> = url
        .path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let query = |key: &str| -> Option<String> {
        url.query.split('&').find_map(|pair| {
            let (name, raw) = pair.split_once('=')?;
            (name == key).then(|| percent_decode(raw))
        })
    };
    if url.host == "bot" && segments.first() == Some(&"access-request") {
        return query("t").map(|token| json!({ "kind": "access-request", "token": token }));
    }
    if matches!(url.host, "linear" | "github") && segments == ["link"] {
        return query("t")
            .map(|token| json!({ "kind": "connector-link", "source": url.host, "token": token }));
    }
    if url.host != "bot" || segments.len() != 1 {
        return None;
    }
    let bot_id = segments[0];
    if !is_share_id(bot_id) || bot_id == "access-request" {
        return None;
    }
    let mut link = json!({ "botId": bot_id });
    if let Some(conversation) = query("conversation") {
        let (source, external_id) = conversation.split_once(':')?;
        if source.is_empty() || external_id.is_empty() {
            return None;
        }
        link["conversation"] = json!({ "source": source, "externalId": external_id });
    }
    if let Some(session_id) = query("session") {
        link["sessionId"] = json!(session_id);
    }
    if let Some(item_id) = query("item") {
        link["itemId"] = json!(item_id);
    }
    Some(json!({ "kind": "bot", "link": link }))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(if bytes[index] == b'+' {
            b' '
        } else {
            bytes[index]
        });
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One launch's argv routed into the pending queues, with Electron's 3s repeat window and burst cap.
pub fn deliver(argv: &[String]) {
    let skill = argv.iter().find_map(|value| {
        let id = parse_share_id(value, "skills")?;
        (value.contains("/skills/share/") || value.starts_with("orca:")).then_some(id)
    });
    if let Some(share_id) = skill {
        ui::enqueue_recent_share(ui::ShareKind::Skill, share_id, RESEND_WINDOW, BURST_LIMIT);
    }
    if let Some(link) = plugin_install_link(argv) {
        ui::enqueue_plugin_install_link(link);
    }
    for value in argv {
        if let Some(link) = parse_bot_link(value) {
            ui::enqueue_bot_link(link);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_skill_share_forms() {
        assert_eq!(
            parse_share_id("abc_123", "skills").as_deref(),
            Some("abc_123")
        );
        assert_eq!(
            parse_share_id("orca://skills/share/abc_123", "skills").as_deref(),
            Some("abc_123")
        );
        assert_eq!(
            parse_share_id("https://share.orca.dev/skills/share/abc_123/", "skills").as_deref(),
            Some("abc_123")
        );
        assert_eq!(
            parse_share_id("https://evil.example/skills/share/abc", "skills"),
            None
        );
        assert_eq!(parse_share_id("orca://bots/share/abc", "skills"), None);
    }

    #[test]
    fn routes_argv_like_electron() {
        deliver(&argv(&["orca://skills/share/s1"]));
        assert_eq!(ui::take_pending_skill_share().as_deref(), Some("s1"));
        // A repeat inside the window must not stack a second page.
        deliver(&argv(&["orca://skills/share/s1"]));
        assert_eq!(ui::take_pending_skill_share(), None);
    }

    #[test]
    fn parses_bot_links_and_rejects_junk() {
        let chat = parse_bot_link("orca://bot/bot_1?conversation=slack:C123&session=s1").unwrap();
        assert_eq!(chat["kind"], "bot");
        assert_eq!(chat["link"]["botId"], "bot_1");
        assert_eq!(chat["link"]["conversation"]["source"], "slack");
        assert_eq!(
            parse_bot_link("orca://bot/access-request?t=tok").unwrap()["kind"],
            "access-request"
        );
        assert_eq!(
            parse_bot_link("orca://linear/link?t=code").unwrap()["source"],
            "linear"
        );
        assert!(parse_bot_link("orca://bot/bad%2Fid").is_none());
        assert!(parse_bot_link("https://example.com/bot/x").is_none());
    }

    #[test]
    fn forwards_argv_between_instances() {
        let dir = std::env::temp_dir().join(format!("orca-instance-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = received.clone();
        let addr = spawn_instance_listener(move |argv| {
            sink.lock().unwrap().extend(argv.iter().cloned());
        })
        .unwrap();
        publish_instance_addr(&dir, &addr).unwrap();
        assert!(forward_to_running_instance(
            &dir,
            &argv(&["orca://skills/share/x"])
        ));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(*received.lock().unwrap(), argv(&["orca://skills/share/x"]));
        clear_instance_addr(&dir);
        assert!(!forward_to_running_instance(
            &dir,
            &argv(&["orca://skills/share/x"])
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
