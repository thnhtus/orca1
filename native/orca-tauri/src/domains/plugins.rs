use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

const PLUGIN_CONSENTS_DOMAIN: &str = "pluginConsents";
const PLUGIN_SETTINGS_DOMAIN: &str = "pluginSettings";
const PLUGIN_MARKETPLACES_DOMAIN: &str = "pluginMarketplaces";

#[derive(Clone)]
struct FrameSession {
    plugin_key: String,
    surface: String,
    contribution_id: String,
}

#[derive(Default)]
struct PluginRuntimeState {
    sessions: HashMap<String, FrameSession>,
    panel_state: HashMap<String, Value>,
    logs: HashMap<String, Vec<Value>>,
    status_bar: Map<String, Value>,
    auto_update: Option<Value>,
}

fn state() -> &'static Mutex<PluginRuntimeState> {
    static STATE: OnceLock<Mutex<PluginRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(PluginRuntimeState::default()))
}

fn plugins_root(user_data: &Path) -> PathBuf {
    user_data.join("plugins")
}

pub fn validate_plugin_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    if key.is_empty() || key.len() > 200 {
        return Err("Invalid pluginKey length".to_string());
    }
    if key == "." || key == ".." || key.contains("..") {
        return Err(format!("Invalid pluginKey traversal: {key}"));
    }
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@'))
    {
        return Err(format!("Invalid pluginKey characters: {key}"));
    }
    Ok(key.to_string())
}

pub fn resolve_plugin_asset_path(plugin_dir: &Path, rel_path: &str) -> Result<PathBuf, String> {
    if rel_path.contains('\0') {
        return Err("Asset path contains NUL byte".to_string());
    }
    let clean_rel = rel_path.trim().trim_start_matches(['/', '\\']);
    if clean_rel.is_empty() {
        return Err("Asset path is empty".to_string());
    }
    let rel = Path::new(clean_rel);
    if rel.is_absolute() {
        return Err("Asset path must be relative".to_string());
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err("Asset path contains invalid path component".to_string()),
        }
    }
    let canonical_root = fs::canonicalize(plugin_dir)
        .map_err(|e| format!("canonicalize plugin dir {}: {e}", plugin_dir.display()))?;
    let joined = canonical_root.join(rel);
    let canonical_target = fs::canonicalize(&joined)
        .map_err(|e| format!("resolve asset {}: {e}", joined.display()))?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err("Asset path escapes plugin directory".to_string());
    }
    Ok(canonical_target)
}

fn compute_dir_content_hash(root: &Path) -> Result<String, String> {
    fn walk(base: &Path, dir: &Path, acc: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("stat {}: {e}", path.display()))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if path.file_name().and_then(|s| s.to_str()) == Some(".git") {
                    continue;
                }
                walk(base, &path, acc)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .map_err(|e| format!("strip prefix: {e}"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
                acc.insert(rel, bytes);
            }
        }
        Ok(())
    }

    let mut files = BTreeMap::new();
    walk(root, root, &mut files)?;
    let mut hasher = Sha256::new();
    for (rel, bytes) in files {
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update(bytes);
        hasher.update([0u8]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn compute_consent_fingerprint(manifest: &Value, content_hash: &str) -> String {
    let caps = manifest
        .get("capabilities")
        .map(Value::to_string)
        .unwrap_or_else(|| "[]".to_string());
    let mut hasher = Sha256::new();
    hasher.update(content_hash.as_bytes());
    hasher.update(b":");
    hasher.update(caps.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn find_manifest_file(plugin_dir: &Path) -> Option<PathBuf> {
    for name in ["orca-plugin.json", "plugin.json", "manifest.json"] {
        let p = plugin_dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn read_json_object_domain(app: &tauri::AppHandle, domain: &str) -> Map<String, Value> {
    storage::read_optional_profile_state_domain(app, domain)
        .ok()
        .flatten()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn read_consents(app: &tauri::AppHandle) -> Map<String, Value> {
    read_json_object_domain(app, PLUGIN_CONSENTS_DOMAIN)
}

fn build_plugin_list_entry(
    plugin_key: &str,
    plugin_dir: &Path,
    consents: &Map<String, Value>,
) -> Value {
    let Some(manifest_path) = find_manifest_file(plugin_dir) else {
        return json!({
            "pluginKey": plugin_key,
            "consentFingerprint": Value::Null,
            "name": plugin_key,
            "version": "0.0.0",
            "publisher": "unknown",
            "status": "invalid",
            "needsReconsent": false,
            "error": "Missing orca-plugin.json manifest",
            "isDev": false,
            "official": false,
            "bundled": false,
            "capabilities": [],
            "panels": [],
            "commands": [],
            "hasWorker": false,
            "restarts": 0,
        });
    };

    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        return json!({
            "pluginKey": plugin_key,
            "consentFingerprint": Value::Null,
            "name": plugin_key,
            "version": "0.0.0",
            "publisher": "unknown",
            "status": "invalid",
            "needsReconsent": false,
            "error": "Failed to read manifest",
            "isDev": false,
            "official": false,
            "bundled": false,
            "capabilities": [],
            "panels": [],
            "commands": [],
            "hasWorker": false,
            "restarts": 0,
        });
    };
    let Ok(manifest) = serde_json::from_str::<Value>(&raw) else {
        return json!({
            "pluginKey": plugin_key,
            "consentFingerprint": Value::Null,
            "name": plugin_key,
            "version": "0.0.0",
            "publisher": "unknown",
            "status": "invalid",
            "needsReconsent": false,
            "error": "Invalid JSON in plugin manifest",
            "isDev": false,
            "official": false,
            "bundled": false,
            "capabilities": [],
            "panels": [],
            "commands": [],
            "hasWorker": false,
            "restarts": 0,
        });
    };

    let content_hash = compute_dir_content_hash(plugin_dir).unwrap_or_default();
    let fingerprint = compute_consent_fingerprint(&manifest, &content_hash);
    let record = consents.get(plugin_key).and_then(Value::as_object);
    let enabled = record
        .and_then(|r| r.get("enabled").and_then(Value::as_bool))
        .unwrap_or(false);
    let consented_fp = record
        .and_then(|r| r.get("consentFingerprint").and_then(Value::as_str))
        .unwrap_or("");
    let needs_reconsent = !consented_fp.is_empty() && consented_fp != fingerprint;
    let status = if !enabled {
        if consented_fp.is_empty() || needs_reconsent {
            "pending"
        } else {
            "disabled"
        }
    } else if needs_reconsent {
        "pending"
    } else {
        "idle"
    };

    let name = manifest
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(plugin_key);
    let version = manifest
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0");
    let publisher = manifest
        .pointer("/author/name")
        .or_else(|| manifest.get("publisher"))
        .and_then(Value::as_str)
        .unwrap_or_else(|| plugin_key.split('.').next().unwrap_or("local"));

    let panels: Vec<Value> = manifest
        .pointer("/contributes/panels")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let id = p.get("id").and_then(Value::as_str)?;
                    let title = p.get("title").and_then(Value::as_str).unwrap_or(id);
                    let mut obj = json!({
                        "id": id,
                        "title": title,
                        "tabKey": format!("plugin:{plugin_key}:{id}"),
                    });
                    if let Some(icon) = p.get("icon").and_then(Value::as_str) {
                        obj.as_object_mut()
                            .unwrap()
                            .insert("icon".to_string(), Value::String(icon.to_string()));
                    }
                    Some(obj)
                })
                .collect()
        })
        .unwrap_or_default();

    let has_worker = manifest
        .get("main")
        .and_then(Value::as_str)
        .is_some_and(|m| !m.trim().is_empty());

    let mut entry = json!({
        "pluginKey": plugin_key,
        "consentFingerprint": fingerprint,
        "name": name,
        "version": version,
        "publisher": publisher,
        "status": status,
        "needsReconsent": needs_reconsent,
        "isDev": false,
        "official": false,
        "bundled": false,
        "capabilities": manifest.get("capabilities").cloned().unwrap_or_else(|| json!([])),
        "panels": panels,
        "commands": manifest.pointer("/contributes/commands").cloned().unwrap_or_else(|| json!([])),
        "hasWorker": has_worker,
        "restarts": 0,
        "source": {
            "kind": "local-path",
            "reference": plugin_dir.to_string_lossy(),
            "path": plugin_dir.to_string_lossy(),
            "resolvedCommit": Value::Null,
            "contentHash": content_hash,
        },
    });
    if let (Some(desc), Some(obj)) = (
        manifest.get("description").and_then(Value::as_str),
        entry.as_object_mut(),
    ) {
        obj.insert("description".to_string(), Value::String(desc.to_string()));
    }
    entry
}

fn discover_plugins_in_dir(plugins_dir: &Path, consents: &Map<String, Value>) -> Vec<Value> {
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            if validate_plugin_key(name).is_ok() {
                keys.push(name.to_string());
            }
        }
    }
    keys.sort();
    keys.into_iter()
        .map(|k| build_plugin_list_entry(&k, &plugins_dir.join(&k), consents))
        .collect()
}

pub fn wrap_plugin_html_with_csp(raw_html: &str, theme: Option<&Value>) -> String {
    let scheme = theme
        .and_then(|t| t.get("colorScheme"))
        .and_then(Value::as_str)
        .unwrap_or("dark");
    let csp = "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: orca-plugin:; font-src 'self' data: orca-plugin:;\">";
    let theme_attr = if scheme == "light" { "light" } else { "dark" };
    if raw_html.to_ascii_lowercase().contains("<head>") {
        raw_html.replacen("<head>", &format!("<head>{csp}<meta name=\"color-scheme\" content=\"{theme_attr}\">"), 1)
    } else {
        format!("<!doctype html><html data-theme=\"{theme_attr}\"><head>{csp}</head><body>{raw_html}</body></html>")
    }
}

fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Custom protocol handler for `orca-plugin://<plugin-key>/<asset-path>` (ADR-0006).
pub fn handle_plugin_protocol(
    ctx: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let respond = |status: u16, ct: &str, body: Vec<u8>| {
        tauri::http::Response::builder()
            .status(status)
            .header("Content-Type", ct)
            .header(
                "Content-Security-Policy",
                "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:;",
            )
            .body(body)
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
    };

    let uri = request.uri();
    let Some(host) = uri.host() else {
        return respond(400, "text/plain", b"Missing plugin key".to_vec());
    };
    let Ok(plugin_key) = validate_plugin_key(host) else {
        return respond(403, "text/plain", b"Invalid plugin key".to_vec());
    };
    let Ok(user_data) = storage::user_data_dir(ctx.app_handle()) else {
        return respond(500, "text/plain", b"Failed to resolve userData".to_vec());
    };
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    let rel_path = uri.path().trim_start_matches('/');
    let Ok(asset_path) = resolve_plugin_asset_path(&plugin_dir, rel_path) else {
        return respond(404, "text/plain", b"Plugin asset not found".to_vec());
    };
    let Ok(bytes) = fs::read(&asset_path) else {
        return respond(404, "text/plain", b"Failed to read plugin asset".to_vec());
    };
    respond(200, content_type_for_path(&asset_path), bytes)
}

fn list_entries_for_app(app: &tauri::AppHandle) -> Result<Vec<Value>, String> {
    let user_data = storage::user_data_dir(app)?;
    let consents = read_consents(app);
    Ok(discover_plugins_in_dir(&plugins_root(&user_data), &consents))
}

fn emit_plugins_changed(ctx: &Ctx<'_>, reason: &str) {
    let _ = ctx
        .window
        .emit("host:plugins:changed", json!({ "kind": reason }));
}

fn plugins_list(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(list_entries_for_app(ctx.app)?))
}

fn plugins_empty_array(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

fn plugins_null(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn plugins_consent(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.consent")?;
    let plugin_key = validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.consent")?)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    let content_hash = compute_dir_content_hash(&plugin_dir).unwrap_or_default();
    let manifest = find_manifest_file(&plugin_dir)
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    let fingerprint = catalog::trimmed_text(args, "consentFingerprint")
        .unwrap_or_else(|| compute_consent_fingerprint(&manifest, &content_hash));

    let mut consents = read_consents(ctx.app);
    consents.insert(
        plugin_key,
        json!({
            "enabled": true,
            "consentFingerprint": fingerprint,
            "consentedAt": catalog::now_ms(),
        }),
    );
    storage::write_profile_state_domain(ctx.app, PLUGIN_CONSENTS_DOMAIN, &Value::Object(consents), None)?;
    emit_plugins_changed(ctx, "consent");
    Ok(Value::Array(list_entries_for_app(ctx.app)?))
}

fn plugins_set_enabled(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.setEnabled")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.setEnabled")?)?;
    let enabled = args
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or("plugins.setEnabled requires boolean 'enabled'")?;

    let mut consents = read_consents(ctx.app);
    let mut rec = consents
        .get(&plugin_key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    rec.insert("enabled".to_string(), json!(enabled));
    consents.insert(plugin_key, Value::Object(rec));
    storage::write_profile_state_domain(ctx.app, PLUGIN_CONSENTS_DOMAIN, &Value::Object(consents), None)?;
    emit_plugins_changed(ctx, "enabled");
    Ok(Value::Array(list_entries_for_app(ctx.app)?))
}

fn read_frame_entry(
    ctx: &Ctx<'_>,
    plugin_key: &str,
    contrib_id: &str,
    surface: &str,
    theme: Option<&Value>,
) -> Result<Value, String> {
    let key = validate_plugin_key(plugin_key)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&key);
    let Some(manifest_path) = find_manifest_file(&plugin_dir) else {
        return Ok(Value::Null);
    };
    let manifest: Value = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let contrib_key = if surface == "editor" {
        "customEditors"
    } else {
        "panels"
    };
    let Some(entry_rel) = manifest
        .pointer(&format!("/contributes/{contrib_key}"))
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|item| item.get("id").and_then(Value::as_str) == Some(contrib_id))
        })
        .and_then(|item| item.get("entry").and_then(Value::as_str))
    else {
        return Ok(Value::Null);
    };
    let asset_path = resolve_plugin_asset_path(&plugin_dir, entry_rel)?;
    let raw_html = fs::read_to_string(&asset_path)
        .map_err(|e| format!("read plugin entry {}: {e}", asset_path.display()))?;
    let wrapped = wrap_plugin_html_with_csp(&raw_html, theme);
    let session_token = format!("{}-{}", catalog::random_id()?, catalog::random_id()?);
    if let Ok(mut guard) = state().lock() {
        guard.sessions.insert(
            session_token.clone(),
            FrameSession {
                plugin_key: key.clone(),
                surface: surface.to_string(),
                contribution_id: contrib_id.to_string(),
            },
        );
    }
    Ok(json!({
        "html": wrapped,
        "sessionToken": session_token,
        "guest": {
            "partition": format!("orca-plugin:{key}"),
            "url": format!("orca-plugin://{key}/{entry_rel}"),
        },
    }))
}

fn plugins_read_panel_entry(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.readPanelEntry")?;
    let plugin_key = catalog::required_text(args, "pluginKey", "plugins.readPanelEntry")?;
    let panel_id = catalog::required_text(args, "panelId", "plugins.readPanelEntry")?;
    read_frame_entry(ctx, &plugin_key, &panel_id, "panel", args.get("theme"))
}

fn plugins_read_custom_editor_entry(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.readCustomEditorEntry")?;
    let plugin_key =
        catalog::required_text(args, "pluginKey", "plugins.readCustomEditorEntry")?;
    let editor_id = catalog::required_text(args, "editorId", "plugins.readCustomEditorEntry")?;
    read_frame_entry(ctx, &plugin_key, &editor_id, "editor", args.get("theme"))
}

fn plugins_read_new_file_template(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.readNewFileTemplate")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.readNewFileTemplate")?)?;
    let new_file_id =
        catalog::required_text(args, "newFileId", "plugins.readNewFileTemplate")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    let Some(manifest_path) = find_manifest_file(&plugin_dir) else {
        return Ok(Value::Null);
    };
    let manifest: Value = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let Some(item) = manifest
        .pointer("/contributes/newFiles")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|i| i.get("id").and_then(Value::as_str) == Some(new_file_id.as_str()))
        })
    else {
        return Ok(Value::Null);
    };
    if let Some(rel) = item.get("template").and_then(Value::as_str) {
        let p = resolve_plugin_asset_path(&plugin_dir, rel)?;
        let content = fs::read_to_string(&p).map_err(|e| format!("read template: {e}"))?;
        return Ok(Value::String(content));
    }
    Ok(Value::String(String::new()))
}

fn plugins_invoke_command(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.invokeCommand")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.invokeCommand")?)?;
    let command_id = catalog::required_text(args, "commandId", "plugins.invokeCommand")?;
    Err(format!(
        "Plugin worker command '{plugin_key}:{command_id}' requires the Node/JS worker runtime (ADR-0006)."
    ))
}

fn plugins_panel_action(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.panelAction")?;
    let token = catalog::required_text(args, "sessionToken", "plugins.panelAction")?;
    let action = catalog::required_text(args, "action", "plugins.panelAction")?;
    let session = {
        let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
        guard.sessions.get(&token).cloned()
    };
    let Some(sess) = session else {
        return Ok(json!({
            "ok": false,
            "code": "not_permitted",
            "error": "Unknown or expired plugin panel session token.",
        }));
    };
    Ok(json!({
        "ok": false,
        "code": "unavailable",
        "error": format!(
            "Action '{action}' on {}/{} ({}) requires the plugin worker runtime.",
            sess.plugin_key, sess.contribution_id, sess.surface
        ),
    }))
}

fn plugins_panel_state(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.panelState")?;
    let token = catalog::required_text(args, "sessionToken", "plugins.panelState")?;
    let op = catalog::required_text(args, "op", "plugins.panelState")?;
    let workspace = args.get("workspace").and_then(Value::as_str);

    let plugin_key = {
        let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
        let Some(sess) = guard.sessions.get(&token) else {
            return Ok(json!({ "ok": false, "error": "Invalid panel sessionToken" }));
        };
        sess.plugin_key.clone()
    };

    let mut guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
    let p_key = format!("plugin:{plugin_key}");
    let w_key = workspace.map(|w| format!("ws:{plugin_key}:{w}"));
    if op == "write" {
        if let Some(entries) = args.get("entries").and_then(Value::as_object) {
            for (k, v) in entries {
                guard
                    .panel_state
                    .insert(format!("{p_key}:{k}"), v.clone());
            }
        }
        return Ok(json!({ "ok": true }));
    }
    let _ = w_key;
    Ok(json!({
        "ok": true,
        "state": { "plugin": {}, "workspace": {} },
    }))
}

fn plugins_panel_image(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.panelImage")?;
    let token = catalog::required_text(args, "sessionToken", "plugins.panelImage")?;
    let rel_path = catalog::required_text(args, "path", "plugins.panelImage")?;
    let plugin_key = {
        let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
        guard.sessions.get(&token).map(|s| s.plugin_key.clone())
    };
    let Some(key) = plugin_key else {
        return Ok(Value::Null);
    };
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&key);
    let Ok(asset_path) = resolve_plugin_asset_path(&plugin_dir, &rel_path) else {
        return Ok(Value::Null);
    };
    let Ok(bytes) = fs::read(&asset_path) else {
        return Ok(Value::Null);
    };
    let byte_vals: Vec<Value> = bytes.into_iter().map(Value::from).collect();
    Ok(json!({
        "contentType": content_type_for_path(&asset_path),
        "bytes": byte_vals,
    }))
}

fn plugins_get_settings(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.getSettings")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.getSettings")?)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    let Some(manifest_path) = find_manifest_file(&plugin_dir) else {
        return Ok(Value::Null);
    };
    let manifest: Value = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let Some(settings_arr) = manifest
        .pointer("/contributes/settings")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        return Ok(Value::Null);
    };
    let all_saved = read_json_object_domain(ctx.app, PLUGIN_SETTINGS_DOMAIN);
    let saved_for_plugin = all_saved
        .get(&plugin_key)
        .and_then(Value::as_object);
    let mut values = Map::new();
    for item in settings_arr {
        let Some(k) = item.get("key").and_then(Value::as_str) else {
            continue;
        };
        if let Some(val) = saved_for_plugin.and_then(|m| m.get(k)) {
            values.insert(k.to_string(), val.clone());
        } else if let Some(def) = item.get("default") {
            values.insert(k.to_string(), def.clone());
        }
    }
    Ok(json!({
        "settings": settings_arr,
        "values": values,
    }))
}

fn plugins_set_setting(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.setSetting")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.setSetting")?)?;
    let key = catalog::required_text(args, "key", "plugins.setSetting")?;
    let value = args.get("value").cloned().unwrap_or(Value::Null);

    let mut all_saved = read_json_object_domain(ctx.app, PLUGIN_SETTINGS_DOMAIN);
    let mut plugin_map = all_saved
        .get(&plugin_key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if value.is_null() {
        plugin_map.remove(&key);
    } else {
        plugin_map.insert(key, value);
    }
    all_saved.insert(plugin_key, Value::Object(plugin_map));
    storage::write_profile_state_domain(ctx.app, PLUGIN_SETTINGS_DOMAIN, &Value::Object(all_saved), None)?;
    Ok(json!({ "ok": true }))
}

fn validate_git_remote_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() || url.starts_with('-') || url.chars().any(char::is_whitespace) {
        return Err("Invalid git URL".to_string());
    }
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("ssh://") || url.starts_with("git@")) {
        return Err("Unsupported git URL scheme".to_string());
    }
    Ok(url.to_string())
}

fn plugins_resolve_git_source(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.resolveGitSource")?;
    let url = validate_git_remote_url(&catalog::required_text(args, "url", "plugins.resolveGitSource")?)?;
    let git_ref = args
        .get("ref")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .unwrap_or("HEAD")
        .to_string();

    let output = Command::new("git")
        .args(["ls-remote", &url, &git_ref])
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(first_line) = stdout.lines().next() {
                if let Some((commit, _)) = first_line.split_once('\t') {
                    return Ok(json!({
                        "ok": true,
                        "url": url,
                        "kind": if git_ref == "HEAD" { "default-branch" } else { "branch" },
                        "ref": git_ref,
                        "commit": commit.trim(),
                    }));
                }
            }
            Ok(json!({ "ok": false, "reason": "ref-not-found", "ref": git_ref }))
        }
        Ok(out) => Ok(json!({
            "ok": false,
            "reason": "unreachable",
            "error": String::from_utf8_lossy(&out.stderr).trim().to_string(),
        })),
        Err(e) => Ok(json!({
            "ok": false,
            "reason": "unreachable",
            "error": e.to_string(),
        })),
    }
}

fn copy_dir_skipping_symlinks(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create dir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))?.flatten() {
        let p = entry.path();
        let meta = fs::symlink_metadata(&p).map_err(|e| format!("stat {}: {e}", p.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if p.file_name().and_then(|s| s.to_str()) == Some(".git") {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_skipping_symlinks(&p, &target)?;
        } else if meta.is_file() {
            fs::copy(&p, &target).map_err(|e| format!("copy {}: {e}", p.display()))?;
        }
    }
    Ok(())
}

fn plugins_install(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.install")?;
    let kind = catalog::required_text(args, "kind", "plugins.install")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let root = plugins_root(&user_data);
    fs::create_dir_all(&root).map_err(|e| format!("create plugins dir: {e}"))?;

    if kind == "local-path" {
        let src_str = catalog::required_text(args, "path", "plugins.install")?;
        let src = PathBuf::from(&src_str);
        let Some(manifest_path) = find_manifest_file(&src) else {
            return Ok(json!({ "ok": false, "error": "Source directory has no orca-plugin.json" }));
        };
        let manifest: Value = serde_json::from_str(
            &fs::read_to_string(&manifest_path).map_err(|e| format!("read manifest: {e}"))?,
        )
        .map_err(|e| format!("invalid manifest JSON: {e}"))?;
        let id = manifest
            .get("id")
            .and_then(Value::as_str)
            .ok_or("Plugin manifest missing 'id'")?;
        let publisher = manifest
            .pointer("/author/name")
            .or_else(|| manifest.get("publisher"))
            .and_then(Value::as_str)
            .unwrap_or("local");
        let plugin_key = validate_plugin_key(&format!("{publisher}.{id}"))?;
        let dest = root.join(&plugin_key);
        if dest.exists() {
            let _ = fs::remove_dir_all(&dest);
        }
        copy_dir_skipping_symlinks(&src, &dest)?;
        let content_hash = compute_dir_content_hash(&dest)?;
        let consent_fp = compute_consent_fingerprint(&manifest, &content_hash);
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0");
        emit_plugins_changed(ctx, "install");
        return Ok(json!({
            "ok": true,
            "pluginKey": plugin_key,
            "version": version,
            "contentHash": content_hash,
            "consentFingerprint": consent_fp,
            "resolvedCommit": Value::Null,
            "needsReview": true,
        }));
    }

    Ok(json!({
        "ok": false,
        "error": format!("Plugin install kind '{kind}' is unavailable offline in this host."),
    }))
}

fn plugins_list_marketplaces(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(catalog::read_rows(ctx.app, PLUGIN_MARKETPLACES_DOMAIN)?))
}

fn plugins_add_marketplace(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.addMarketplace")?;
    let mut rows = catalog::read_rows(ctx.app, PLUGIN_MARKETPLACES_DOMAIN)?;
    let entry = json!({
        "id": catalog::random_id()?,
        "source": args,
        "addedAt": catalog::now_ms(),
        "marketplace": Value::Null,
        "stale": true,
        "official": false,
    });
    rows.push(entry.clone());
    storage::write_profile_state_domain(ctx.app, PLUGIN_MARKETPLACES_DOMAIN, &Value::Array(rows), None)?;
    Ok(entry)
}

fn plugins_remove_marketplace(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.removeMarketplace")?;
    let source_id = catalog::required_text(args, "sourceId", "plugins.removeMarketplace")?;
    let mut rows = catalog::read_rows(ctx.app, PLUGIN_MARKETPLACES_DOMAIN)?;
    rows.retain(|r| r.get("id").and_then(Value::as_str) != Some(source_id.as_str()));
    storage::write_profile_state_domain(ctx.app, PLUGIN_MARKETPLACES_DOMAIN, &Value::Array(rows.clone()), None)?;
    Ok(Value::Array(rows))
}

fn plugins_marketplace_install_unavailable(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "error": "Marketplace remote installation is not connected in the Tauri host yet.",
    }))
}

fn plugins_get_installed_manifest(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.getInstalledManifest")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.getInstalledManifest")?)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    let Some(manifest_path) = find_manifest_file(&plugin_dir) else {
        return Ok(Value::Null);
    };
    let manifest: Value = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    Ok(manifest)
}

fn plugins_remove(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.remove")?;
    let plugin_key =
        validate_plugin_key(&catalog::required_text(args, "pluginKey", "plugins.remove")?)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let plugin_dir = plugins_root(&user_data).join(&plugin_key);
    if plugin_dir.exists() {
        fs::remove_dir_all(&plugin_dir)
            .map_err(|e| format!("remove plugin {}: {e}", plugin_dir.display()))?;
    }
    let mut consents = read_consents(ctx.app);
    consents.remove(&plugin_key);
    storage::write_profile_state_domain(ctx.app, PLUGIN_CONSENTS_DOMAIN, &Value::Object(consents), None)?;
    emit_plugins_changed(ctx, "remove");
    Ok(Value::Array(list_entries_for_app(ctx.app)?))
}

fn plugins_get_logs(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "plugins.getLogs")?;
    let plugin_key = catalog::required_text(args, "pluginKey", "plugins.getLogs")?;
    let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
    Ok(Value::Array(
        guard.logs.get(&plugin_key).cloned().unwrap_or_default(),
    ))
}

fn plugins_refresh(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    emit_plugins_changed(ctx, "refresh");
    Ok(Value::Array(list_entries_for_app(ctx.app)?))
}

fn plugins_take_required_failures(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "pluginKeys": [], "notify": false }))
}

fn plugins_answer_view_request(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn plugins_get_auto_update_state(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
    Ok(guard
        .auto_update
        .clone()
        .unwrap_or_else(|| json!({ "updated": {}, "needsReview": {} })))
}

fn plugins_empty_object(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({}))
}

fn plugins_status_bar_state(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "plugin state lock poisoned")?;
    Ok(Value::Object(guard.status_bar.clone()))
}

fn plugins_editor_save_hook(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "kind": "continue", "text": Value::Null }))
}

pub const ROUTES: Routes = &[
    ("plugins.list", plugins_list),
    ("plugins.listLanguagePacks", plugins_empty_array),
    ("plugins.listThemes", plugins_empty_array),
    ("plugins.listTerminalThemes", plugins_empty_array),
    ("plugins.listIconThemes", plugins_empty_array),
    ("plugins.loadIconTheme", plugins_null),
    ("plugins.listSyntaxes", plugins_empty_array),
    ("plugins.loadSyntax", plugins_null),
    ("plugins.consent", plugins_consent),
    ("plugins.setEnabled", plugins_set_enabled),
    ("plugins.readPanelEntry", plugins_read_panel_entry),
    ("plugins.readCustomEditorEntry", plugins_read_custom_editor_entry),
    ("plugins.readNewFileTemplate", plugins_read_new_file_template),
    ("plugins.invokeCommand", plugins_invoke_command),
    ("plugins.panelAction", plugins_panel_action),
    ("plugins.panelState", plugins_panel_state),
    ("plugins.getSettings", plugins_get_settings),
    ("plugins.setSetting", plugins_set_setting),
    ("plugins.panelImage", plugins_panel_image),
    ("plugins.resolveGitSource", plugins_resolve_git_source),
    ("plugins.install", plugins_install),
    ("plugins.listMarketplaces", plugins_list_marketplaces),
    ("plugins.addMarketplace", plugins_add_marketplace),
    ("plugins.removeMarketplace", plugins_remove_marketplace),
    ("plugins.refreshMarketplaces", plugins_list_marketplaces),
    ("plugins.listMarketplacePlugins", plugins_empty_array),
    ("plugins.suggestForFileType", plugins_null),
    ("plugins.previewMarketplacePlugin", plugins_null),
    ("plugins.installMarketplacePlugin", plugins_marketplace_install_unavailable),
    ("plugins.previewMarketplaceUpdate", plugins_null),
    ("plugins.rollbackMarketplacePlugin", plugins_marketplace_install_unavailable),
    ("plugins.getRollbackVersion", plugins_null),
    ("plugins.getInstalledManifest", plugins_get_installed_manifest),
    ("plugins.remove", plugins_remove),
    ("plugins.getLogs", plugins_get_logs),
    ("plugins.refresh", plugins_refresh),
    ("plugins.takeRequiredPluginFailures", plugins_take_required_failures),
    ("plugins.answerViewRequest", plugins_answer_view_request),
    ("plugins.getAutoUpdateState", plugins_get_auto_update_state),
    ("plugins.takeUpdateReviewNotices", plugins_empty_array),
    ("plugins.getInstallCounts", plugins_empty_object),
    ("plugins.statusBarState", plugins_status_bar_state),
    ("plugins.editorSaveHook", plugins_editor_save_hook),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_plugin_keys_and_blocks_asset_path_traversal() {
        assert!(validate_plugin_key("acme.sample-plugin").is_ok());
        assert!(validate_plugin_key("..").is_err());
        assert!(validate_plugin_key("../escape").is_err());
        assert!(validate_plugin_key("acme/sub").is_err());
        assert!(validate_plugin_key("").is_err());

        let base = std::env::temp_dir().join(format!("orca-plugin-sec-{}", std::process::id()));
        let plugin_dir = base.join("acme.sample");
        let outside_file = base.join("secret.txt");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(plugin_dir.join("panels")).unwrap();
        fs::write(plugin_dir.join("panels/view.html"), "<p>hi</p>").unwrap();
        fs::write(&outside_file, "secret").unwrap();

        assert!(resolve_plugin_asset_path(&plugin_dir, "panels/view.html").is_ok());
        assert!(resolve_plugin_asset_path(&plugin_dir, "../secret.txt").is_err());
        assert!(resolve_plugin_asset_path(&plugin_dir, "/etc/passwd").is_err());
        assert!(resolve_plugin_asset_path(&plugin_dir, "panels\0bad.html").is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_file, plugin_dir.join("panels/leak.html")).unwrap();
            assert!(resolve_plugin_asset_path(&plugin_dir, "panels/leak.html").is_err());
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn discovers_plugins_computes_hash_and_wraps_csp() {
        let base = std::env::temp_dir().join(format!("orca-plugin-disc-{}", std::process::id()));
        let plugin_dir = base.join("acme.demo");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&plugin_dir).unwrap();
        fs::write(
            plugin_dir.join("orca-plugin.json"),
            r#"{"id":"demo","name":"Demo","version":"1.2.3","author":{"name":"acme"},"contributes":{"panels":[{"id":"main","title":"Main","entry":"panel.html"}]}}"#,
        )
        .unwrap();
        fs::write(plugin_dir.join("panel.html"), "<head></head><body>ok</body>").unwrap();

        let entries = discover_plugins_in_dir(&base, &Map::new());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["pluginKey"], "acme.demo");
        assert_eq!(entries[0]["status"], "pending");
        assert_eq!(entries[0]["panels"][0]["tabKey"], "plugin:acme.demo:main");
        assert_eq!(
            entries[0]["source"]["contentHash"]
                .as_str()
                .unwrap()
                .len(),
            64
        );

        let wrapped = wrap_plugin_html_with_csp("<head></head><body>ok</body>", None);
        assert!(wrapped.contains("Content-Security-Policy"));
        assert!(wrapped.contains("default-src 'none'"));

        let _ = fs::remove_dir_all(&base);
    }
}
