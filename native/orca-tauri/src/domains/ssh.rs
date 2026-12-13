use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const SSH_CONFIG_HOST_RESULT_LIMIT: usize = 100;
const SSH_TARGETS_DOMAIN: &str = "sshTargets";
const REMOVED_TOMBSTONES_DOMAIN: &str = "removedSshTargetTombstones";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSshHost {
    alias: String,
    hostname: String,
    port: u16,
    username: String,
    identity_files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity_agent: Option<String>,
    identities_only: bool,
    forward_agent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    gssapi_authentication: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy_command: Option<String>,
    proxy_use_fdpass: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    jump_host: Option<String>,
}

struct ActivePortForward {
    entry: Value,
    target_id: String,
    child: Option<Child>,
}

#[derive(Default)]
struct SshRuntimeState {
    config_cache: Option<Vec<ParsedSshHost>>,
    connections: HashMap<String, Value>,
    connection_generation: HashMap<String, u64>,
    forwards: HashMap<String, ActivePortForward>,
    unrestored_by_target: HashMap<String, Vec<Value>>,
    detected_by_target: HashMap<String, Vec<Value>>,
    pending_credentials: HashMap<String, String>,
}

fn state() -> &'static Mutex<SshRuntimeState> {
    static STATE: OnceLock<Mutex<SshRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(SshRuntimeState::default()))
}

fn provider_epoch() -> &'static str {
    static EPOCH: OnceLock<String> = OnceLock::new();
    EPOCH.get_or_init(|| catalog::random_id().unwrap_or_else(|_| "tauri-ssh-epoch".to_string()))
}

fn current_local_username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "root".to_string())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn ssh_config_path() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("ORCA_SSH_CONFIG_PATH") {
        let p = PathBuf::from(override_path);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    home_dir().map(|h| h.join(".ssh").join("config"))
}

/// Rejects empty tokens, whitespace, control chars, or leading `-` so values cannot smuggle
/// OpenSSH `-o` options or command separators.
pub fn validate_ssh_token(raw: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} cannot be empty"));
    }
    if trimmed.starts_with('-') {
        return Err(format!("{field} cannot start with '-'"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\0')
    {
        return Err(format!("{field} contains invalid whitespace or control characters"));
    }
    Ok(trimmed.to_string())
}

pub fn validate_port(raw: u64, field: &str) -> Result<u16, String> {
    let port = u16::try_from(raw).map_err(|_| format!("{field} out of range: {raw}"))?;
    if port == 0 {
        return Err(format!("{field} must be between 1 and 65535"));
    }
    Ok(port)
}

fn strip_ssh_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_directive(line: &str) -> Option<(String, String)> {
    let cleaned = strip_ssh_comment(line).trim();
    if cleaned.is_empty() {
        return None;
    }
    let sep_idx = cleaned.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = cleaned[..sep_idx].trim().to_ascii_lowercase();
    let rest = cleaned[sep_idx + 1..]
        .trim_start_matches(|c: char| c.is_whitespace() || c == '=')
        .trim()
        .to_string();
    if key.is_empty() || rest.is_empty() {
        None
    } else {
        Some((key, rest))
    }
}

fn unquote(val: &str) -> String {
    let trimmed = val.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn parse_ssh_config_str(contents: &str, default_user: &str) -> Vec<ParsedSshHost> {
    #[derive(Default)]
    struct Block {
        patterns: Vec<String>,
        hostname: Option<String>,
        port: Option<u16>,
        user: Option<String>,
        identity_files: Vec<String>,
        identity_agent: Option<String>,
        identities_only: Option<bool>,
        forward_agent: Option<bool>,
        gssapi_authentication: Option<bool>,
        proxy_command: Option<String>,
        proxy_use_fdpass: Option<bool>,
        jump_host: Option<String>,
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut current: Option<Block> = None;

    for raw_line in contents.lines() {
        let Some((key, value)) = split_directive(raw_line) else {
            continue;
        };
        if key == "host" {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let patterns = value
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>();
            current = Some(Block {
                patterns,
                ..Block::default()
            });
            continue;
        }
        if key == "match" {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            continue;
        }
        let Some(ref mut block) = current else {
            continue;
        };
        let v = unquote(&value);
        match key.as_str() {
            "hostname" if block.hostname.is_none() => block.hostname = Some(v),
            "port" if block.port.is_none() => {
                if let Ok(p) = v.parse::<u16>() {
                    if p > 0 {
                        block.port = Some(p);
                    }
                }
            }
            "user" if block.user.is_none() => block.user = Some(v),
            "identityfile" => block.identity_files.push(v),
            "identityagent" if block.identity_agent.is_none() => block.identity_agent = Some(v),
            "identitiesonly" if block.identities_only.is_none() => {
                block.identities_only = Some(v.eq_ignore_ascii_case("yes"));
            }
            "forwardagent" if block.forward_agent.is_none() => {
                block.forward_agent = Some(v.eq_ignore_ascii_case("yes"));
            }
            "gssapiauthentication" if block.gssapi_authentication.is_none() => {
                block.gssapi_authentication = Some(v.eq_ignore_ascii_case("yes"));
            }
            "proxycommand" if block.proxy_command.is_none() => block.proxy_command = Some(v),
            "proxyusefdpass" if block.proxy_use_fdpass.is_none() => {
                block.proxy_use_fdpass = Some(v.eq_ignore_ascii_case("yes"));
            }
            "proxyjump" if block.jump_host.is_none() => block.jump_host = Some(v),
            _ => {}
        }
    }
    if let Some(last) = current {
        blocks.push(last);
    }

    let mut seen = HashSet::new();
    let mut hosts = Vec::new();
    for block in blocks {
        for pat in block.patterns {
            if pat.contains('*') || pat.contains('?') || pat.starts_with('!') {
                continue;
            }
            if !seen.insert(pat.clone()) {
                continue;
            }
            hosts.push(ParsedSshHost {
                hostname: block.hostname.clone().unwrap_or_else(|| pat.clone()),
                alias: pat,
                port: block.port.unwrap_or(22),
                username: block
                    .user
                    .clone()
                    .unwrap_or_else(|| default_user.to_string()),
                identity_files: block.identity_files.clone(),
                identity_agent: block.identity_agent.clone(),
                identities_only: block.identities_only.unwrap_or(false),
                forward_agent: block.forward_agent.unwrap_or(false),
                gssapi_authentication: block.gssapi_authentication,
                proxy_command: block.proxy_command.clone(),
                proxy_use_fdpass: block.proxy_use_fdpass.unwrap_or(false),
                jump_host: block.jump_host.clone(),
            });
        }
    }
    hosts
}

fn load_config_hosts(refresh: bool) -> Vec<ParsedSshHost> {
    if !refresh {
        if let Ok(guard) = state().lock() {
            if let Some(ref cached) = guard.config_cache {
                return cached.clone();
            }
        }
    }
    let parsed = ssh_config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|contents| parse_ssh_config_str(&contents, &current_local_username()))
        .unwrap_or_default();
    if let Ok(mut guard) = state().lock() {
        guard.config_cache = Some(parsed.clone());
    }
    parsed
}

fn resolve_via_ssh_g(alias: &str) -> Option<ParsedSshHost> {
    validate_ssh_token(alias, "alias").ok()?;
    let output = Command::new("ssh")
        .args(["-G", "--", alias])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut hostname = alias.to_string();
    let mut port: u16 = 22;
    let mut username = current_local_username();
    let mut identity_files = Vec::new();
    let mut identity_agent = None;
    let mut identities_only = false;
    let mut forward_agent = false;
    let mut gssapi_authentication = None;
    let mut proxy_command = None;
    let mut proxy_use_fdpass = false;
    let mut jump_host = None;

    for line in stdout.lines() {
        let Some((key, val)) = line.trim().split_once(' ') else {
            continue;
        };
        let v = val.trim();
        if v.is_empty() || v == "none" {
            continue;
        }
        match key {
            "hostname" => hostname = v.to_string(),
            "port" => {
                if let Ok(p) = v.parse::<u16>() {
                    if p > 0 {
                        port = p;
                    }
                }
            }
            "user" => username = v.to_string(),
            "identityfile" => identity_files.push(v.to_string()),
            "identityagent" => identity_agent = Some(v.to_string()),
            "identitiesonly" => identities_only = v.eq_ignore_ascii_case("yes"),
            "forwardagent" => forward_agent = v.eq_ignore_ascii_case("yes"),
            "gssapiauthentication" => gssapi_authentication = Some(v.eq_ignore_ascii_case("yes")),
            "proxycommand" => proxy_command = Some(v.to_string()),
            "proxyusefdpass" => proxy_use_fdpass = v.eq_ignore_ascii_case("yes"),
            "proxyjump" => jump_host = Some(v.to_string()),
            _ => {}
        }
    }

    Some(ParsedSshHost {
        alias: alias.to_string(),
        hostname,
        port,
        username,
        identity_files,
        identity_agent,
        identities_only,
        forward_agent,
        gssapi_authentication,
        proxy_command,
        proxy_use_fdpass,
        jump_host,
    })
}

fn tombstone_matches_target(tombstone: &Value, target: &Value) -> bool {
    let t_config = target.get("configHost").and_then(Value::as_str);
    let b_config = tombstone.get("configHost").and_then(Value::as_str);
    if let (Some(tc), Some(bc)) = (t_config, b_config) {
        if !tc.is_empty() && tc == bc {
            return true;
        }
    }
    let th = target.get("host").and_then(Value::as_str).unwrap_or("");
    let bh = tombstone.get("host").and_then(Value::as_str).unwrap_or("");
    let tu = target.get("username").and_then(Value::as_str).unwrap_or("");
    let bu = tombstone
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("");
    let tp = target.get("port").and_then(Value::as_u64).unwrap_or(22);
    let bp = tombstone.get("port").and_then(Value::as_u64).unwrap_or(22);
    !th.is_empty() && th == bh && tu == bu && tp == bp
}

fn readopt_repos_for_tombstones(
    app: &tauri::AppHandle,
    matched_old_ids: &[String],
    new_target_id: &str,
) -> Result<Vec<Value>, String> {
    if matched_old_ids.is_empty() {
        return Ok(Vec::new());
    }
    let old_set: HashSet<&str> = matched_old_ids.iter().map(String::as_str).collect();
    let mut repos = catalog::read_rows(app, "repos")?;
    let mut by_old: HashMap<String, Vec<String>> = HashMap::new();
    let mut changed = false;

    for repo in &mut repos {
        let Some(obj) = repo.as_object_mut() else {
            continue;
        };
        let conn_id = obj
            .get("connectionId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(old_id) = conn_id {
            if old_set.contains(old_id.as_str()) {
                if let Some(repo_id) = obj.get("id").and_then(Value::as_str) {
                    by_old
                        .entry(old_id)
                        .or_default()
                        .push(repo_id.to_string());
                }
                obj.insert(
                    "connectionId".to_string(),
                    Value::String(new_target_id.to_string()),
                );
                changed = true;
            }
        }
    }

    if changed {
        storage::write_profile_state_domain(app, "repos", &Value::Array(repos), None)?;
    }

    let readoptions = by_old
        .into_iter()
        .map(|(old_target_id, repo_ids)| {
            json!({
                "oldTargetId": old_target_id,
                "newTargetId": new_target_id,
                "repoIds": repo_ids,
            })
        })
        .collect();
    Ok(readoptions)
}

fn normalize_target_create(raw: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let host = validate_ssh_token(
        raw.get("host").and_then(Value::as_str).unwrap_or(""),
        "host",
    )?;
    let username = validate_ssh_token(
        raw.get("username").and_then(Value::as_str).unwrap_or(""),
        "username",
    )?;
    let port_raw = raw.get("port").and_then(Value::as_u64).unwrap_or(22);
    let port = validate_port(port_raw, "port")?;

    let label = catalog::trimmed_text(raw, "label").unwrap_or_else(|| host.clone());
    out.insert("id".to_string(), Value::String(catalog::random_id()?));
    out.insert("generation".to_string(), json!(1));
    out.insert("label".to_string(), Value::String(label));
    out.insert("host".to_string(), Value::String(host));
    out.insert("port".to_string(), json!(port));
    out.insert("username".to_string(), Value::String(username));

    if let Some(cfg) = catalog::trimmed_text(raw, "configHost") {
        let valid_cfg = validate_ssh_token(&cfg, "configHost")?;
        out.insert("configHost".to_string(), Value::String(valid_cfg));
    }

    for key in [
        "owner",
        "identityFile",
        "identityAgent",
        "identitiesOnly",
        "gssapiAuthentication",
        "proxyCommand",
        "jumpHost",
        "source",
        "relayGracePeriodSeconds",
        "allowRemoteCliControl",
        "reconnectOnLaunch",
        "lastRequiredPassphrase",
        "portForwards",
        "systemSshConnectionReuse",
        "systemSshProxyConnectionReuse",
        "remoteRuntime",
    ] {
        if let Some(v) = raw.get(key) {
            if !v.is_null() {
                out.insert(key.to_string(), v.clone());
            }
        }
    }
    Ok(out)
}

fn ssh_list_targets(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    Ok(Value::Array(targets))
}

fn ssh_list_removed_target_labels(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let tombstones = catalog::read_rows(ctx.app, REMOVED_TOMBSTONES_DOMAIN)?;
    let mut map = Map::new();
    for item in tombstones {
        let Some(old_id) = item.get("oldTargetId").and_then(Value::as_str) else {
            continue;
        };
        let label = item
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or(old_id);
        map.insert(old_id.to_string(), Value::String(label.to_string()));
    }
    Ok(Value::Object(map))
}

fn ssh_add_target(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.addTarget")?;
    let input = args
        .get("target")
        .and_then(Value::as_object)
        .ok_or("ssh.addTarget requires 'target'")?;
    let target_map = normalize_target_create(input)?;
    let target_val = Value::Object(target_map.clone());
    let new_id = target_map
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    targets.push(target_val.clone());

    let tombstones = catalog::read_rows(ctx.app, REMOVED_TOMBSTONES_DOMAIN)?;
    let mut kept_tombstones = Vec::with_capacity(tombstones.len());
    let mut matched_old_ids = Vec::new();
    for tomb in tombstones {
        if tombstone_matches_target(&tomb, &target_val) {
            if let Some(old_id) = tomb.get("oldTargetId").and_then(Value::as_str) {
                matched_old_ids.push(old_id.to_string());
            }
        } else {
            kept_tombstones.push(tomb);
        }
    }

    let targets_val = Value::Array(targets);
    let tombstones_val = Value::Array(kept_tombstones);
    storage::write_profile_state_domains(
        ctx.app,
        &[
            (SSH_TARGETS_DOMAIN, &targets_val),
            (REMOVED_TOMBSTONES_DOMAIN, &tombstones_val),
        ],
    )?;

    let repo_readoptions = readopt_repos_for_tombstones(ctx.app, &matched_old_ids, &new_id)?;
    Ok(json!({
        "target": target_val,
        "repoReadoptions": repo_readoptions,
    }))
}

fn ssh_update_target(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.updateTarget")?;
    let id = catalog::required_text(args, "id", "ssh.updateTarget")?;
    let updates = args
        .get("updates")
        .and_then(Value::as_object)
        .ok_or("ssh.updateTarget requires 'updates'")?;

    if let Some(host) = updates.get("host").and_then(Value::as_str) {
        validate_ssh_token(host, "host")?;
    }
    if let Some(user) = updates.get("username").and_then(Value::as_str) {
        validate_ssh_token(user, "username")?;
    }
    if let Some(cfg) = updates.get("configHost").and_then(Value::as_str) {
        if !cfg.trim().is_empty() {
            validate_ssh_token(cfg, "configHost")?;
        }
    }
    if let Some(p) = updates.get("port").and_then(Value::as_u64) {
        validate_port(p, "port")?;
    }

    let mut targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    let mut updated_row = None;
    for row in &mut targets {
        if row.get("id").and_then(Value::as_str) != Some(id.as_str()) {
            continue;
        }
        let Some(obj) = row.as_object_mut() else {
            continue;
        };
        for (k, v) in updates {
            if matches!(
                k.as_str(),
                "id" | "generation"
                    | "orcadProvisioning"
                    | "orcadFence"
                    | "managedServerUnavailable"
                    | "managedServerMoveOffered"
                    | "managedServerLeaveBehind"
                    | "managedServerUpdateFailure"
                    | "managedServerRemoved"
            ) {
                continue;
            }
            if v.is_null() {
                obj.remove(k);
            } else {
                obj.insert(k.clone(), v.clone());
            }
        }
        updated_row = Some(Value::Object(obj.clone()));
        break;
    }

    let Some(updated) = updated_row else {
        return Err(format!("SSH target not found: {id}"));
    };
    storage::write_profile_state_domain(ctx.app, SSH_TARGETS_DOMAIN, &Value::Array(targets), None)?;
    Ok(updated)
}

fn stop_forwards_for_target(target_id: &str) -> Vec<Value> {
    let mut removed = Vec::new();
    if let Ok(mut guard) = state().lock() {
        let ids: Vec<String> = guard
            .forwards
            .iter()
            .filter_map(|(fid, fwd)| (fwd.target_id == target_id).then_some(fid.clone()))
            .collect();
        for fid in ids {
            if let Some(mut fwd) = guard.forwards.remove(&fid) {
                if let Some(ref mut child) = fwd.child {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                removed.push(fwd.entry);
            }
        }
    }
    removed
}

fn ssh_remove_target(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.removeTarget")?;
    let id = catalog::required_text(args, "id", "ssh.removeTarget")?;

    let _ = stop_forwards_for_target(&id);
    if let Ok(mut guard) = state().lock() {
        guard.connections.remove(&id);
        guard.unrestored_by_target.remove(&id);
        guard.detected_by_target.remove(&id);
    }

    let targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    let mut kept = Vec::with_capacity(targets.len());
    let mut removed_target = None;
    for target in targets {
        if target.get("id").and_then(Value::as_str) == Some(id.as_str()) {
            removed_target = Some(target);
        } else {
            kept.push(target);
        }
    }

    if let Some(removed) = removed_target {
        let mut tombstones = catalog::read_rows(ctx.app, REMOVED_TOMBSTONES_DOMAIN)?;
        let mut tomb = json!({
            "oldTargetId": id,
            "host": removed.get("host").cloned().unwrap_or(json!("")),
            "port": removed.get("port").cloned().unwrap_or(json!(22)),
            "username": removed.get("username").cloned().unwrap_or(json!("")),
            "label": removed.get("label").cloned().unwrap_or_else(|| json!(id)),
            "removedAt": catalog::now_ms() as u64,
        });
        if let Some(cfg) = removed.get("configHost").and_then(Value::as_str) {
            if let Some(map) = tomb.as_object_mut() {
                map.insert("configHost".to_string(), Value::String(cfg.to_string()));
            }
        }
        tombstones.push(tomb);

        let kept_val = Value::Array(kept);
        let tombstones_val = Value::Array(tombstones);
        storage::write_profile_state_domains(
            ctx.app,
            &[
                (SSH_TARGETS_DOMAIN, &kept_val),
                (REMOVED_TOMBSTONES_DOMAIN, &tombstones_val),
            ],
        )?;
        let _ = ctx
            .window
            .emit("host:ssh:target-removed", json!({ "targetId": id }));
    }
    Ok(Value::Null)
}

fn ssh_list_config_hosts(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let refresh = args.get("refresh").and_then(Value::as_bool).unwrap_or(false);
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(|q| q.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let parsed = load_config_hosts(refresh);
    let targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    let tombstones = catalog::read_rows(ctx.app, REMOVED_TOMBSTONES_DOMAIN)?;

    let existing_aliases: HashSet<&str> = targets
        .iter()
        .filter_map(|t| t.get("configHost").and_then(Value::as_str))
        .collect();
    let removed_aliases: HashSet<&str> = tombstones
        .iter()
        .filter_map(|t| t.get("configHost").and_then(Value::as_str))
        .collect();

    let total_host_count = parsed.len();
    let mut new_host_count = 0usize;
    let mut matching: Vec<Value> = Vec::new();

    for entry in &parsed {
        let already = existing_aliases.contains(entry.alias.as_str());
        let prev_removed = removed_aliases.contains(entry.alias.as_str());
        if !already && !prev_removed {
            new_host_count += 1;
        }
        let matches_query = query.is_empty()
            || entry.alias.to_ascii_lowercase().contains(&query)
            || entry.hostname.to_ascii_lowercase().contains(&query)
            || entry.username.to_ascii_lowercase().contains(&query);
        if matches_query {
            let mut summary = json!({
                "alias": entry.alias,
                "hostname": entry.hostname,
                "port": entry.port,
                "username": entry.username,
                "alreadyInOrca": already,
            });
            if let Some(map) = summary.as_object_mut() {
                if let Some(first_id) = entry.identity_files.first() {
                    map.insert("identityFile".to_string(), Value::String(first_id.clone()));
                }
                if let Some(ref pc) = entry.proxy_command {
                    map.insert("proxyCommand".to_string(), Value::String(pc.clone()));
                }
                if let Some(ref jh) = entry.jump_host {
                    map.insert("jumpHost".to_string(), Value::String(jh.clone()));
                }
                if prev_removed {
                    map.insert("previouslyRemoved".to_string(), json!(true));
                }
            }
            matching.push(summary);
        }
    }

    let match_count = matching.len();
    let has_more = match_count > SSH_CONFIG_HOST_RESULT_LIMIT;
    matching.truncate(SSH_CONFIG_HOST_RESULT_LIMIT);

    Ok(json!({
        "hosts": matching,
        "totalHostCount": total_host_count,
        "newHostCount": new_host_count,
        "matchCount": match_count,
        "hasMore": has_more,
    }))
}

fn ssh_resolve_config_host(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.resolveConfigHost")?;
    let alias = catalog::required_text(args, "alias", "ssh.resolveConfigHost")?;
    if let Some(resolved) = resolve_via_ssh_g(&alias) {
        return serde_json::to_value(resolved).map_err(|e| format!("serialize ssh config: {e}"));
    }
    let hosts = load_config_hosts(false);
    let found = hosts.into_iter().find(|h| h.alias == alias);
    match found {
        Some(host) => serde_json::to_value(host).map_err(|e| format!("serialize ssh config: {e}")),
        None => Ok(Value::Null),
    }
}

fn ssh_import_config(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let re_adopt = params
        .as_ref()
        .and_then(|v| v.get("reAdopt"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let hosts = load_config_hosts(true);
    let mut targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    let mut tombstones = catalog::read_rows(ctx.app, REMOVED_TOMBSTONES_DOMAIN)?;
    let mut repo_readoptions = Vec::new();
    let mut imported_targets = Vec::new();

    for host in hosts {
        if validate_ssh_token(&host.alias, "alias").is_err() {
            continue;
        }
        let existing_idx = targets
            .iter()
            .position(|t| t.get("configHost").and_then(Value::as_str) == Some(host.alias.as_str()));

        if let Some(idx) = existing_idx {
            if let Some(obj) = targets[idx].as_object_mut() {
                if obj.get("source").and_then(Value::as_str) == Some("ssh-config") {
                    obj.insert("host".to_string(), Value::String(host.hostname.clone()));
                    obj.insert("port".to_string(), json!(host.port));
                    obj.insert("username".to_string(), Value::String(host.username.clone()));
                }
                imported_targets.push(Value::Object(obj.clone()));
            }
            continue;
        }

        let was_removed = tombstones
            .iter()
            .any(|t| t.get("configHost").and_then(Value::as_str) == Some(host.alias.as_str()));
        if was_removed && !re_adopt {
            continue;
        }

        let new_id = catalog::random_id()?;
        let mut target_obj = json!({
            "id": new_id,
            "generation": 1,
            "label": host.alias,
            "configHost": host.alias,
            "host": host.hostname,
            "port": host.port,
            "username": host.username,
            "source": "ssh-config",
        });
        if let Some(map) = target_obj.as_object_mut() {
            if let Some(id_file) = host.identity_files.first() {
                map.insert("identityFile".to_string(), Value::String(id_file.clone()));
            }
            if let Some(ref jump) = host.jump_host {
                map.insert("jumpHost".to_string(), Value::String(jump.clone()));
            }
            if let Some(ref proxy) = host.proxy_command {
                map.insert("proxyCommand".to_string(), Value::String(proxy.clone()));
            }
        }

        let matched_old_ids: Vec<String> = tombstones
            .iter()
            .filter(|t| tombstone_matches_target(t, &target_obj))
            .filter_map(|t| {
                t.get("oldTargetId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        tombstones.retain(|t| !tombstone_matches_target(t, &target_obj));
        if !matched_old_ids.is_empty() {
            if let Ok(mut readopts) =
                readopt_repos_for_tombstones(ctx.app, &matched_old_ids, &new_id)
            {
                repo_readoptions.append(&mut readopts);
            }
        }

        targets.push(target_obj.clone());
        imported_targets.push(target_obj);
    }

    let targets_val = Value::Array(targets);
    let tombstones_val = Value::Array(tombstones);
    storage::write_profile_state_domains(
        ctx.app,
        &[
            (SSH_TARGETS_DOMAIN, &targets_val),
            (REMOVED_TOMBSTONES_DOMAIN, &tombstones_val),
        ],
    )?;

    Ok(json!({
        "targets": imported_targets,
        "repoReadoptions": repo_readoptions,
    }))
}

fn find_target(app: &tauri::AppHandle, target_id: &str) -> Result<Option<Value>, String> {
    let targets = catalog::read_rows(app, SSH_TARGETS_DOMAIN)?;
    Ok(targets
        .into_iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(target_id)))
}

fn ssh_destination_args(target: &Value) -> Result<(Vec<String>, String), String> {
    let mut args = Vec::new();
    if let Some(cfg) = target
        .get("configHost")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let alias = validate_ssh_token(cfg, "configHost")?;
        return Ok((args, alias));
    }
    let host = validate_ssh_token(
        target.get("host").and_then(Value::as_str).unwrap_or(""),
        "host",
    )?;
    let user = validate_ssh_token(
        target.get("username").and_then(Value::as_str).unwrap_or(""),
        "username",
    )?;
    let port = target.get("port").and_then(Value::as_u64).unwrap_or(22);
    let valid_port = validate_port(port, "port")?;
    args.push("-p".to_string());
    args.push(valid_port.to_string());
    if let Some(id_file) = target
        .get("identityFile")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        args.push("-i".to_string());
        args.push(id_file.to_string());
    }
    if target.get("identitiesOnly").and_then(Value::as_bool) == Some(true) {
        args.push("-o".to_string());
        args.push("IdentitiesOnly=yes".to_string());
    }
    if let Some(jump) = target
        .get("jumpHost")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let valid_jump = validate_ssh_token(jump, "jumpHost")?;
        args.push("-J".to_string());
        args.push(valid_jump);
    }
    Ok((args, format!("{user}@{host}")))
}

fn map_uname_to_platform(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("darwin") {
        "darwin"
    } else if lower.contains("mingw") || lower.contains("msys") || lower.contains("windows") {
        "win32"
    } else {
        "linux"
    }
}

fn next_generation_state(target_id: &str, status: &str, error: Option<String>, platform: Option<&str>) -> Value {
    let mut guard = state().lock().ok();
    let conn_gen = if let Some(ref mut g) = guard {
        let entry = g
            .connection_generation
            .entry(target_id.to_string())
            .or_insert(0);
        if status == "connecting" || status == "connected" {
            *entry += 1;
        }
        *entry
    } else {
        1
    };

    let mut obj = json!({
        "targetId": target_id,
        "status": status,
        "error": error,
        "reconnectAttempt": 0,
        "providerEpoch": provider_epoch(),
        "connectionGeneration": conn_gen,
        "supportsFolderDownload": false,
    });
    if let Some(plat) = platform {
        if let Some(map) = obj.as_object_mut() {
            map.insert("remotePlatform".to_string(), Value::String(plat.to_string()));
        }
    }
    if let Some(ref mut g) = guard {
        g.connections.insert(target_id.to_string(), obj.clone());
    }
    obj
}

fn probe_ssh_target(target: &Value) -> Result<(bool, Option<&'static str>, Option<String>), String> {
    let (base_args, dest) = ssh_destination_args(target)?;
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=5",
        "-o",
        "StrictHostKeyChecking=accept-new",
    ]);
    for arg in base_args {
        cmd.arg(arg);
    }
    cmd.args(["--", &dest, "uname -s"]);
    cmd.stdin(Stdio::null());

    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            Ok((true, Some(map_uname_to_platform(&stdout)), None))
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let msg = if stderr.is_empty() {
                format!("SSH exited with status {}", out.status)
            } else {
                stderr
            };
            Ok((false, None, Some(msg)))
        }
        Err(err) => Ok((false, None, Some(format!("Failed to launch ssh: {err}")))),
    }
}

fn mark_target_passphrase_hint(app: &tauri::AppHandle, target_id: &str) {
    if let Ok(mut targets) = catalog::read_rows(app, SSH_TARGETS_DOMAIN) {
        let mut changed = false;
        for row in &mut targets {
            if row.get("id").and_then(Value::as_str) == Some(target_id) {
                if let Some(map) = row.as_object_mut() {
                    map.insert("lastRequiredPassphrase".to_string(), json!(true));
                    changed = true;
                }
            }
        }
        if changed {
            let _ = storage::write_profile_state_domain(
                app,
                SSH_TARGETS_DOMAIN,
                &Value::Array(targets),
                None,
            );
        }
    }
}

fn emit_state_changed(ctx: &Ctx<'_>, target_id: &str, state_val: &Value) {
    let _ = ctx.window.emit(
        "host:ssh:state-changed",
        json!({ "targetId": target_id, "state": state_val }),
    );
}

fn ssh_connect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.connect")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.connect")?;
    let Some(target) = find_target(ctx.app, &target_id)? else {
        return Ok(Value::Null);
    };

    let connecting = next_generation_state(&target_id, "connecting", None, None);
    emit_state_changed(ctx, &target_id, &connecting);

    let (ok, platform, err_msg) = probe_ssh_target(&target)?;
    if ok {
        let connected = next_generation_state(&target_id, "connected", None, platform);
        emit_state_changed(ctx, &target_id, &connected);
        Ok(connected)
    } else {
        let err = err_msg.unwrap_or_else(|| "SSH connection failed".to_string());
        let lower = err.to_ascii_lowercase();
        let status = if lower.contains("permission denied")
            || lower.contains("passphrase")
            || lower.contains("authentication")
        {
            mark_target_passphrase_hint(ctx.app, &target_id);
            "auth-failed"
        } else {
            "error"
        };
        let failed = next_generation_state(&target_id, status, Some(err), None);
        emit_state_changed(ctx, &target_id, &failed);
        Ok(failed)
    }
}

fn ssh_disconnect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.disconnect")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.disconnect")?;
    let _ = stop_forwards_for_target(&target_id);
    let disconnected = next_generation_state(&target_id, "disconnected", None, None);
    emit_state_changed(ctx, &target_id, &disconnected);
    Ok(Value::Null)
}

fn ssh_get_state(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.getState")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.getState")?;
    let guard = state().lock().map_err(|_| "ssh state lock poisoned")?;
    Ok(guard
        .connections
        .get(&target_id)
        .cloned()
        .unwrap_or(Value::Null))
}

fn ssh_needs_passphrase_prompt(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.needsPassphrasePrompt")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.needsPassphrasePrompt")?;
    let needs = find_target(ctx.app, &target_id)?
        .and_then(|t| t.get("lastRequiredPassphrase").and_then(Value::as_bool))
        .unwrap_or(false);
    Ok(Value::Bool(needs))
}

fn ssh_test_connection(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.testConnection")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.testConnection")?;
    let Some(target) = find_target(ctx.app, &target_id)? else {
        return Ok(json!({ "success": false, "error": format!("SSH target not found: {target_id}") }));
    };
    let (ok, platform, err_msg) = probe_ssh_target(&target)?;
    if ok {
        let st = next_generation_state(&target_id, "connected", None, platform);
        emit_state_changed(ctx, &target_id, &st);
        Ok(json!({ "success": true, "state": st }))
    } else {
        let err = err_msg.unwrap_or_else(|| "SSH connection test failed".to_string());
        let st = next_generation_state(&target_id, "error", Some(err.clone()), None);
        emit_state_changed(ctx, &target_id, &st);
        Ok(json!({ "success": false, "error": err, "state": st }))
    }
}

fn emit_port_forwards_changed(ctx: &Ctx<'_>, target_id: &str) {
    let (forwards, unrestored) = if let Ok(guard) = state().lock() {
        let forwards: Vec<Value> = guard
            .forwards
            .values()
            .filter(|f| f.target_id == target_id)
            .map(|f| f.entry.clone())
            .collect();
        let unrestored = guard
            .unrestored_by_target
            .get(target_id)
            .cloned()
            .unwrap_or_default();
        (forwards, unrestored)
    } else {
        (Vec::new(), Vec::new())
    };
    let _ = ctx.window.emit(
        "host:ssh:port-forwards-changed",
        json!({
            "targetId": target_id,
            "forwards": forwards,
            "unrestored": unrestored,
        }),
    );
}

fn spawn_ssh_forward(
    target: &Value,
    local_port: u16,
    remote_host: &str,
    remote_port: u16,
) -> Result<Child, String> {
    let valid_remote_host = validate_ssh_token(remote_host, "remoteHost")?;
    let (base_args, dest) = ssh_destination_args(target)?;
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-N",
        "-o",
        "ExitOnForwardFailure=yes",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=10",
    ]);
    for arg in base_args {
        cmd.arg(arg);
    }
    cmd.arg("-L")
        .arg(format!("127.0.0.1:{local_port}:{valid_remote_host}:{remote_port}"))
        .arg("--")
        .arg(dest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    cmd.spawn()
        .map_err(|e| format!("Failed to start SSH port forward: {e}"))
}

fn save_port_forward_on_target(
    app: &tauri::AppHandle,
    target_id: &str,
    local_port: u16,
    remote_host: &str,
    remote_port: u16,
    label: Option<&str>,
) {
    if let Ok(mut targets) = catalog::read_rows(app, SSH_TARGETS_DOMAIN) {
        let mut changed = false;
        for row in &mut targets {
            if row.get("id").and_then(Value::as_str) != Some(target_id) {
                continue;
            }
            if let Some(obj) = row.as_object_mut() {
                let mut list = obj
                    .get("portForwards")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                list.retain(|f| {
                    !(f.get("localPort").and_then(Value::as_u64) == Some(u64::from(local_port))
                        && f.get("remoteHost").and_then(Value::as_str) == Some(remote_host)
                        && f.get("remotePort").and_then(Value::as_u64)
                            == Some(u64::from(remote_port)))
                });
                let mut item = json!({
                    "localPort": local_port,
                    "remoteHost": remote_host,
                    "remotePort": remote_port,
                });
                if let Some(lbl) = label {
                    if let Some(m) = item.as_object_mut() {
                        m.insert("label".to_string(), Value::String(lbl.to_string()));
                    }
                }
                list.push(item);
                obj.insert("portForwards".to_string(), Value::Array(list));
                changed = true;
            }
        }
        if changed {
            let _ = storage::write_profile_state_domain(
                app,
                SSH_TARGETS_DOMAIN,
                &Value::Array(targets),
                None,
            );
        }
    }
}

fn ssh_add_port_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.addPortForward")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.addPortForward")?;
    let local_port = validate_port(
        args.get("localPort")
            .and_then(Value::as_u64)
            .ok_or("ssh.addPortForward requires localPort")?,
        "localPort",
    )?;
    let remote_host = validate_ssh_token(
        &catalog::required_text(args, "remoteHost", "ssh.addPortForward")?,
        "remoteHost",
    )?;
    let remote_port = validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("ssh.addPortForward requires remotePort")?,
        "remotePort",
    )?;
    let label = catalog::trimmed_text(args, "label");

    let target = find_target(ctx.app, &target_id)?
        .ok_or_else(|| format!("SSH target not found: {target_id}"))?;
    let child = spawn_ssh_forward(&target, local_port, &remote_host, remote_port)?;

    let id = catalog::random_id()?;
    let mut entry = json!({
        "id": id,
        "connectionId": target_id,
        "localPort": local_port,
        "remoteHost": remote_host,
        "remotePort": remote_port,
    });
    if let (Some(lbl), Some(map)) = (label.as_ref(), entry.as_object_mut()) {
        map.insert("label".to_string(), Value::String(lbl.clone()));
    }

    if let Ok(mut guard) = state().lock() {
        guard.forwards.insert(
            id,
            ActivePortForward {
                entry: entry.clone(),
                target_id: target_id.clone(),
                child: Some(child),
            },
        );
    }
    save_port_forward_on_target(
        ctx.app,
        &target_id,
        local_port,
        &remote_host,
        remote_port,
        label.as_deref(),
    );
    emit_port_forwards_changed(ctx, &target_id);
    Ok(entry)
}

fn pick_available_local_port(preferred: u16) -> u16 {
    if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

fn ssh_ensure_port_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.ensurePortForward")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.ensurePortForward")?;
    let remote_port = validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("ssh.ensurePortForward requires remotePort")?,
        "remotePort",
    )?;

    if let Ok(guard) = state().lock() {
        if let Some(existing) = guard.forwards.values().find(|f| {
            f.target_id == target_id
                && f.entry.get("remotePort").and_then(Value::as_u64) == Some(u64::from(remote_port))
        }) {
            return Ok(json!({ "entry": existing.entry, "created": false }));
        }
    }

    let local_port = pick_available_local_port(remote_port);
    let entry = ssh_add_port_forward(
        ctx,
        Some(json!({
            "targetId": target_id,
            "localPort": local_port,
            "remoteHost": "127.0.0.1",
            "remotePort": remote_port,
        })),
    )?;
    Ok(json!({ "entry": entry, "created": true }))
}

fn ssh_update_port_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.updatePortForward")?;
    let id = catalog::required_text(args, "id", "ssh.updatePortForward")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.updatePortForward")?;
    let local_port = validate_port(
        args.get("localPort")
            .and_then(Value::as_u64)
            .ok_or("ssh.updatePortForward requires localPort")?,
        "localPort",
    )?;
    let remote_host = validate_ssh_token(
        &catalog::required_text(args, "remoteHost", "ssh.updatePortForward")?,
        "remoteHost",
    )?;
    let remote_port = validate_port(
        args.get("remotePort")
            .and_then(Value::as_u64)
            .ok_or("ssh.updatePortForward requires remotePort")?,
        "remotePort",
    )?;
    let label = catalog::trimmed_text(args, "label");

    if let Ok(mut guard) = state().lock() {
        if let Some(mut old) = guard.forwards.remove(&id) {
            if let Some(ref mut child) = old.child {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    let target = find_target(ctx.app, &target_id)?
        .ok_or_else(|| format!("SSH target not found: {target_id}"))?;
    let child = spawn_ssh_forward(&target, local_port, &remote_host, remote_port)?;

    let mut entry = json!({
        "id": id,
        "connectionId": target_id,
        "localPort": local_port,
        "remoteHost": remote_host,
        "remotePort": remote_port,
    });
    if let (Some(lbl), Some(map)) = (label.as_ref(), entry.as_object_mut()) {
        map.insert("label".to_string(), Value::String(lbl.clone()));
    }
    if let Ok(mut guard) = state().lock() {
        guard.forwards.insert(
            id,
            ActivePortForward {
                entry: entry.clone(),
                target_id: target_id.clone(),
                child: Some(child),
            },
        );
    }
    save_port_forward_on_target(
        ctx.app,
        &target_id,
        local_port,
        &remote_host,
        remote_port,
        label.as_deref(),
    );
    emit_port_forwards_changed(ctx, &target_id);
    Ok(entry)
}

fn ssh_remove_port_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.removePortForward")?;
    let id = catalog::required_text(args, "id", "ssh.removePortForward")?;
    let removed = {
        let mut guard = state().lock().map_err(|_| "ssh state lock poisoned")?;
        guard.forwards.remove(&id)
    };
    let Some(mut fwd) = removed else {
        return Ok(Value::Null);
    };
    if let Some(ref mut child) = fwd.child {
        let _ = child.kill();
        let _ = child.wait();
    }
    emit_port_forwards_changed(ctx, &fwd.target_id);
    Ok(fwd.entry)
}

fn ssh_list_port_forwards(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let target_filter = params
        .as_ref()
        .and_then(|v| v.get("targetId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let guard = state().lock().map_err(|_| "ssh state lock poisoned")?;
    let list: Vec<Value> = guard
        .forwards
        .values()
        .filter(|f| {
            target_filter
                .as_ref()
                .is_none_or(|tid| &f.target_id == tid)
        })
        .map(|f| f.entry.clone())
        .collect();
    Ok(Value::Array(list))
}

fn ssh_list_unrestored_port_forwards(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.listUnrestoredPortForwards")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.listUnrestoredPortForwards")?;
    let guard = state().lock().map_err(|_| "ssh state lock poisoned")?;
    let list = guard
        .unrestored_by_target
        .get(&target_id)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(list))
}

fn ssh_remove_saved_port_forward(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.removeSavedPortForward")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.removeSavedPortForward")?;
    let local_port = args.get("localPort").and_then(Value::as_u64);
    let remote_host = args.get("remoteHost").and_then(Value::as_str);
    let remote_port = args.get("remotePort").and_then(Value::as_u64);

    let mut targets = catalog::read_rows(ctx.app, SSH_TARGETS_DOMAIN)?;
    let mut changed = false;
    for row in &mut targets {
        if row.get("id").and_then(Value::as_str) != Some(target_id.as_str()) {
            continue;
        }
        if let Some(obj) = row.as_object_mut() {
            if let Some(list) = obj.get_mut("portForwards").and_then(Value::as_array_mut) {
                let before = list.len();
                list.retain(|f| {
                    !(f.get("localPort").and_then(Value::as_u64) == local_port
                        && f.get("remoteHost").and_then(Value::as_str) == remote_host
                        && f.get("remotePort").and_then(Value::as_u64) == remote_port)
                });
                if list.len() != before {
                    changed = true;
                }
            }
        }
    }
    if changed {
        storage::write_profile_state_domain(ctx.app, SSH_TARGETS_DOMAIN, &Value::Array(targets), None)?;
    }
    emit_port_forwards_changed(ctx, &target_id);
    Ok(Value::Null)
}

fn ssh_list_detected_ports(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.listDetectedPorts")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.listDetectedPorts")?;
    let guard = state().lock().map_err(|_| "ssh state lock poisoned")?;
    let list = guard
        .detected_by_target
        .get(&target_id)
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(list))
}

fn shell_single_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

fn ssh_browse_dir(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.browseDir")?;
    let target_id = catalog::required_text(args, "targetId", "ssh.browseDir")?;
    let raw_dir = args
        .get("dirPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("~");
    if raw_dir.contains('\0') || raw_dir.contains('\n') || raw_dir.contains('\r') {
        return Err("Invalid dirPath".to_string());
    }
    let target = find_target(ctx.app, &target_id)?
        .ok_or_else(|| format!("SSH target not found: {target_id}"))?;
    let (base_args, dest) = ssh_destination_args(&target)?;

    let quoted_dir = if raw_dir == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = raw_dir.strip_prefix("~/") {
        format!("\"$HOME\"/{}", shell_single_quote(rest))
    } else {
        shell_single_quote(raw_dir)
    };
    let remote_script = format!(
        "target={quoted_dir}; cd \"$target\" 2>/dev/null || exit 2; pwd -P; for f in .* *; do [ \"$f\" = '.' ] || [ \"$f\" = '..' ] || [ ! -e \"$f\" ] && continue; if [ -d \"$f\" ]; then printf 'D\\t%s\\n' \"$f\"; else printf 'F\\t%s\\n' \"$f\"; fi; done"
    );

    let mut cmd = Command::new("ssh");
    cmd.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=5"]);
    for arg in base_args {
        cmd.arg(arg);
    }
    cmd.args(["--", &dest, "sh", "-lc", &remote_script])
        .stdin(Stdio::null());

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to browse remote directory: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("Remote directory listing failed ({})", output.status)
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    let resolved_path = lines.next().unwrap_or(raw_dir).trim().to_string();
    let mut entries = Vec::new();
    for line in lines {
        let Some((kind, name)) = line.split_once('\t') else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        entries.push(json!({
            "name": name,
            "isDirectory": kind == "D",
        }));
    }

    Ok(json!({
        "entries": entries,
        "resolvedPath": resolved_path,
        "pathFlavor": "posix",
    }))
}

fn ssh_submit_credential(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "ssh.submitCredential")?;
    let request_id = catalog::required_text(args, "requestId", "ssh.submitCredential")?;
    let _value = args.get("value").and_then(Value::as_str);
    if let Ok(mut guard) = state().lock() {
        guard.pending_credentials.remove(&request_id);
    }
    let _ = ctx.window.emit(
        "host:ssh:credential-resolved",
        json!({ "requestId": request_id }),
    );
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("ssh.listTargets", ssh_list_targets),
    ("ssh.listRemovedTargetLabels", ssh_list_removed_target_labels),
    ("ssh.addTarget", ssh_add_target),
    ("ssh.updateTarget", ssh_update_target),
    ("ssh.removeTarget", ssh_remove_target),
    ("ssh.importConfig", ssh_import_config),
    ("ssh.listConfigHosts", ssh_list_config_hosts),
    ("ssh.resolveConfigHost", ssh_resolve_config_host),
    ("ssh.connect", ssh_connect),
    ("ssh.disconnect", ssh_disconnect),
    ("ssh.getState", ssh_get_state),
    ("ssh.needsPassphrasePrompt", ssh_needs_passphrase_prompt),
    ("ssh.testConnection", ssh_test_connection),
    ("ssh.addPortForward", ssh_add_port_forward),
    ("ssh.ensurePortForward", ssh_ensure_port_forward),
    ("ssh.updatePortForward", ssh_update_port_forward),
    ("ssh.removePortForward", ssh_remove_port_forward),
    ("ssh.listPortForwards", ssh_list_port_forwards),
    ("ssh.listUnrestoredPortForwards", ssh_list_unrestored_port_forwards),
    ("ssh.removeSavedPortForward", ssh_remove_saved_port_forward),
    ("ssh.listDetectedPorts", ssh_list_detected_ports),
    ("ssh.browseDir", ssh_browse_dir),
    ("ssh.submitCredential", ssh_submit_credential),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_config_hosts_and_skips_wildcards() {
        let sample = r#"
# Comment line
Host *
  ServerAliveInterval 60

Host devbox dev-alias
  HostName 10.20.30.40
  Port 2222
  User deploy
  IdentityFile "~/.ssh/id_ed25519"
  ProxyJump bastion.internal

Host staging-*.example.com
  User ignored

Host prod
  HostName prod.example.com
"#;
        let hosts = parse_ssh_config_str(sample, "alice");
        assert_eq!(hosts.len(), 3);
        assert_eq!(hosts[0].alias, "devbox");
        assert_eq!(hosts[0].hostname, "10.20.30.40");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[0].username, "deploy");
        assert_eq!(hosts[0].identity_files, vec!["~/.ssh/id_ed25519"]);
        assert_eq!(hosts[0].jump_host.as_deref(), Some("bastion.internal"));

        assert_eq!(hosts[1].alias, "dev-alias");
        assert_eq!(hosts[2].alias, "prod");
        assert_eq!(hosts[2].port, 22);
        assert_eq!(hosts[2].username, "alice");
    }

    #[test]
    fn rejects_ssh_option_injection_and_invalid_ports() {
        assert!(validate_ssh_token("-oProxyCommand=id", "host").is_err());
        assert!(validate_ssh_token("host with space", "host").is_err());
        assert!(validate_ssh_token("bad\nhost", "host").is_err());
        assert!(validate_ssh_token("", "username").is_err());
        assert_eq!(
            validate_ssh_token("  dev.internal  ", "host").unwrap(),
            "dev.internal"
        );

        assert!(validate_port(0, "port").is_err());
        assert!(validate_port(65536, "port").is_err());
        assert_eq!(validate_port(2222, "port").unwrap(), 2222);
    }

    #[test]
    fn matches_removed_tombstone_by_alias_or_endpoint() {
        let tombstone = json!({
            "oldTargetId": "old-1",
            "configHost": "devbox",
            "host": "10.0.0.5",
            "port": 22,
            "username": "ubuntu",
            "label": "Devbox",
        });
        assert!(tombstone_matches_target(
            &tombstone,
            &json!({ "configHost": "devbox", "host": "other", "port": 2222, "username": "root" })
        ));
        assert!(tombstone_matches_target(
            &tombstone,
            &json!({ "host": "10.0.0.5", "port": 22, "username": "ubuntu" })
        ));
        assert!(!tombstone_matches_target(
            &tombstone,
            &json!({ "host": "10.0.0.6", "port": 22, "username": "ubuntu" })
        ));
    }
}
