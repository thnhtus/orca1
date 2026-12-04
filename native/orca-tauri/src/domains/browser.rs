use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_shell, storage};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

#[derive(Default)]
struct BrowserRuntimeState {
    guests: HashMap<String, Value>,
    muted_pages: HashSet<String>,
    viewport_overrides: HashMap<String, Value>,
    devtools_bounds: HashMap<String, Value>,
    reserved_discards: HashSet<String>,
    grab_ops: HashMap<String, Value>,
}

fn state() -> &'static Mutex<BrowserRuntimeState> {
    static STATE: OnceLock<Mutex<BrowserRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(BrowserRuntimeState::default()))
}

fn browser_profiles_dir(user_data: &Path) -> PathBuf {
    user_data.join("browser-profiles")
}

fn profiles_json_path(user_data: &Path) -> PathBuf {
    browser_profiles_dir(user_data).join("profiles.json")
}

fn site_display_path(user_data: &Path) -> PathBuf {
    browser_profiles_dir(user_data).join("site-display.json")
}

fn site_permissions_path(user_data: &Path) -> PathBuf {
    browser_profiles_dir(user_data).join("site-permissions.json")
}

fn identity_json_path(user_data: &Path) -> PathBuf {
    browser_profiles_dir(user_data).join("identity.json")
}

fn write_json_atomic(path: &Path, val: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(val).map_err(|e| format!("serialize json: {e}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, text).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path)
        .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), path.display()))
}

fn read_json_or_default(path: &Path, fallback: Value) -> Value {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(fallback)
}

fn sanitize_profile_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(format!("Invalid browser profile id: {trimmed}"));
    }
    Ok(trimmed.to_string())
}

pub fn validate_external_link_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err("Invalid external link URL".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:"))
    {
        return Err("External links must use https://, http://, or mailto:".to_string());
    }
    Ok(trimmed.to_string())
}

fn default_profile_entry() -> Value {
    json!({
        "id": "default",
        "scope": "default",
        "partition": "persist:orca-browser-default",
        "label": "Default",
        "source": Value::Null,
    })
}

fn load_profiles_in_dir(user_data: &Path) -> Vec<Value> {
    let list = read_json_or_default(&profiles_json_path(user_data), json!([]))
        .as_array()
        .cloned()
        .unwrap_or_default();
    if list.is_empty() {
        vec![default_profile_entry()]
    } else {
        list
    }
}

fn profile_partition_for_id(id: &str) -> String {
    if id == "default" {
        "persist:orca-browser-default".to_string()
    } else {
        format!("persist:orca-browser-{id}")
    }
}

fn profile_data_dir(user_data: &Path, id: &str) -> Result<PathBuf, String> {
    let safe_id = sanitize_profile_id(id)?;
    let root = browser_profiles_dir(user_data).join("data");
    Ok(root.join(safe_id))
}

// --- Guest lifecycle & page display ---

fn browser_get_guest_metadata(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let page_id = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let guard = state().lock().map_err(|_| "browser lock poisoned")?;
    Ok(guard.guests.get(page_id).cloned().unwrap_or(Value::Null))
}

fn browser_register_guest(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.registerGuest")?;
    let page_id = catalog::required_text(args, "browserPageId", "browser.registerGuest")?;
    let workspace_id = args
        .get("workspaceId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let worktree_id = args
        .get("worktreeId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let profile_id = args
        .get("sessionProfileId")
        .and_then(Value::as_str)
        .unwrap_or("default");
    let wc_id = args.get("webContentsId").and_then(Value::as_u64).unwrap_or(0);

    let meta = json!({
        "browserPageId": page_id,
        "workspaceId": workspace_id,
        "worktreeId": worktree_id,
        "sessionProfileId": profile_id,
        "webContentsId": wc_id,
        "title": "",
        "url": "",
        "loading": false,
        "canGoBack": false,
        "canGoForward": false,
    });
    if let Ok(mut guard) = state().lock() {
        guard.guests.insert(page_id, meta.clone());
    }
    let _ = ctx.window.emit("host:browser:guest-metadata", meta);
    Ok(Value::Bool(true))
}

fn browser_is_guest_registered(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let page_id = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let guard = state().lock().map_err(|_| "browser lock poisoned")?;
    Ok(Value::Bool(guard.guests.contains_key(page_id)))
}

fn browser_unregister_guest(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(page_id) = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut guard) = state().lock() {
            guard.guests.remove(page_id);
            guard.muted_pages.remove(page_id);
            guard.viewport_overrides.remove(page_id);
            guard.devtools_bounds.remove(page_id);
        }
    }
    Ok(Value::Null)
}

fn browser_noop_true(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(true))
}

fn browser_noop_false(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(false))
}

fn browser_noop_null(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn browser_respond_page_prompt(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!("answered"))
}

fn browser_open_streamed_external_app_link(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let raw = params
        .as_ref()
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.get("url").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_default();
    let Ok(valid) = validate_external_link_url(&raw) else {
        return Ok(Value::Bool(false));
    };
    os_shell::open_external_url(&valid)?;
    Ok(Value::Bool(true))
}

fn browser_open_dev_tools(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let page_id = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let _ = ctx.window.emit(
        "host:browser:devtools-dock-changed",
        json!({ "browserPageId": page_id, "docked": false }),
    );
    Ok(Value::Bool(false))
}

fn browser_close_dev_tools(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let page_id = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if let Ok(mut guard) = state().lock() {
        guard.devtools_bounds.remove(page_id);
    }
    let _ = ctx.window.emit(
        "host:browser:devtools-dock-changed",
        json!({ "browserPageId": page_id, "docked": false }),
    );
    Ok(Value::Null)
}

fn browser_set_dev_tools_dock_bounds(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.setDevToolsDockBounds")?;
    let page_id =
        catalog::required_text(args, "browserPageId", "browser.setDevToolsDockBounds")?;
    if let Ok(mut guard) = state().lock() {
        match args.get("bounds") {
            Some(v) if !v.is_null() => {
                guard.devtools_bounds.insert(page_id, v.clone());
            }
            _ => {
                guard.devtools_bounds.remove(&page_id);
            }
        }
    }
    Ok(Value::Null)
}

fn browser_set_viewport_override(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.setViewportOverride")?;
    let page_id =
        catalog::required_text(args, "browserPageId", "browser.setViewportOverride")?;
    if let Ok(mut guard) = state().lock() {
        match args.get("override") {
            Some(v) if !v.is_null() => {
                guard.viewport_overrides.insert(page_id, v.clone());
            }
            _ => {
                guard.viewport_overrides.remove(&page_id);
            }
        }
    }
    Ok(Value::Bool(true))
}

fn site_key_for_page(page_id: &str) -> String {
    if let Ok(guard) = state().lock() {
        if let Some(url) = guard
            .guests
            .get(page_id)
            .and_then(|g| g.get("url"))
            .and_then(Value::as_str)
        {
            if let Some(host) = url
                .split("://")
                .nth(1)
                .and_then(|r| r.split(['/', ':', '?']).next())
            {
                if !host.is_empty() {
                    return host.to_string();
                }
            }
        }
    }
    "default".to_string()
}

fn read_site_display_entry(user_data: &Path, site: &str) -> Value {
    let doc = read_json_or_default(&site_display_path(user_data), json!({}));
    let zoom = doc
        .get(site)
        .and_then(|v| v.get("zoomLevel"))
        .and_then(Value::as_f64);
    let color = doc
        .get(site)
        .and_then(|v| v.get("colorScheme"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "site": site,
        "zoomLevel": zoom.unwrap_or(0.0),
        "siteHasZoom": zoom.is_some(),
        "colorScheme": color,
    })
}

fn browser_get_page_site_display(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.getPageSiteDisplay")?;
    let page_id = catalog::required_text(args, "browserPageId", "browser.getPageSiteDisplay")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let site = site_key_for_page(&page_id);
    Ok(read_site_display_entry(&user_data, &site))
}

fn browser_zoom_page(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.zoomPage")?;
    let page_id = catalog::required_text(args, "browserPageId", "browser.zoomPage")?;
    let dir = catalog::required_text(args, "direction", "browser.zoomPage")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let site = site_key_for_page(&page_id);

    let mut doc = read_json_or_default(&site_display_path(&user_data), json!({}))
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut entry = doc
        .get(&site)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let cur = entry.get("zoomLevel").and_then(Value::as_f64).unwrap_or(0.0);
    let next = match dir.as_str() {
        "in" => (cur + 0.5).min(5.0),
        "out" => (cur - 0.5).max(-5.0),
        _ => 0.0,
    };
    if dir == "reset" || next == 0.0 {
        entry.remove("zoomLevel");
    } else {
        entry.insert("zoomLevel".to_string(), json!(next));
    }
    doc.insert(site.clone(), Value::Object(entry));
    write_json_atomic(&site_display_path(&user_data), &Value::Object(doc))?;
    Ok(read_site_display_entry(&user_data, &site))
}

fn browser_set_page_site_color_scheme(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.setPageSiteColorScheme")?;
    let page_id =
        catalog::required_text(args, "browserPageId", "browser.setPageSiteColorScheme")?;
    let scheme = args.get("colorScheme").and_then(Value::as_str);
    let user_data = storage::user_data_dir(ctx.app)?;
    let site = site_key_for_page(&page_id);

    let mut doc = read_json_or_default(&site_display_path(&user_data), json!({}))
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut entry = doc
        .get(&site)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    match scheme {
        Some("light") | Some("dark") => {
            entry.insert(
                "colorScheme".to_string(),
                Value::String(scheme.unwrap().to_string()),
            );
        }
        _ => {
            entry.remove("colorScheme");
        }
    }
    doc.insert(site.clone(), Value::Object(entry));
    write_json_atomic(&site_display_path(&user_data), &Value::Object(doc))?;
    Ok(read_site_display_entry(&user_data, &site))
}

fn browser_publish_client_page_metadata(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "ok": false, "reason": "not-connected" }))
}

fn browser_proceed_certificate(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "reason": "missing" }))
}

fn browser_copy_server_download(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Err("Remote server download copy requires an active runtime connection.".to_string())
}

// --- Session Profiles, Detection, Identity & Permissions ---

fn browser_session_list_profiles(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    Ok(Value::Array(load_profiles_in_dir(&user_data)))
}

fn browser_prepare_ssh_partition(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let target_id = params
        .as_ref()
        .and_then(|v| v.get("targetId"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    Ok(json!({
        "partition": format!("persist:orca-ssh-{}", catalog::encode_host_part(target_id)),
    }))
}

fn browser_session_create_profile(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sessionCreateProfile")?;
    let scope = catalog::required_text(args, "scope", "browser.sessionCreateProfile")?;
    let label = catalog::required_text(args, "label", "browser.sessionCreateProfile")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let mut profiles = load_profiles_in_dir(&user_data);

    let id = catalog::random_id()?;
    let data_dir = profile_data_dir(&user_data, &id)?;
    fs::create_dir_all(&data_dir)
        .map_err(|e| format!("create profile dir {}: {e}", data_dir.display()))?;

    let entry = json!({
        "id": id,
        "scope": scope,
        "partition": profile_partition_for_id(&id),
        "label": label,
        "source": Value::Null,
    });
    profiles.push(entry.clone());
    write_json_atomic(&profiles_json_path(&user_data), &Value::Array(profiles))?;
    let _ = ctx.window.emit("host:browser:session-profiles-changed", ());
    Ok(entry)
}

fn browser_session_ensure_managed_profile(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sessionEnsureManagedProfile")?;
    let owner = args
        .get("owner")
        .cloned()
        .ok_or("sessionEnsureManagedProfile requires owner")?;
    let label =
        catalog::required_text(args, "label", "browser.sessionEnsureManagedProfile")?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let mut profiles = load_profiles_in_dir(&user_data);

    if let Some(existing) = profiles.iter().find(|p| p.get("owner") == Some(&owner)) {
        return Ok(existing.clone());
    }
    let id = catalog::random_id()?;
    let data_dir = profile_data_dir(&user_data, &id)?;
    let _ = fs::create_dir_all(&data_dir);
    let entry = json!({
        "id": id,
        "scope": "isolated",
        "partition": profile_partition_for_id(&id),
        "label": label,
        "source": Value::Null,
        "owner": owner,
    });
    profiles.push(entry.clone());
    write_json_atomic(&profiles_json_path(&user_data), &Value::Array(profiles))?;
    let _ = ctx.window.emit("host:browser:session-profiles-changed", ());
    Ok(entry)
}

fn browser_session_delete_profile(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sessionDeleteProfile")?;
    let profile_id =
        sanitize_profile_id(&catalog::required_text(args, "profileId", "browser.sessionDeleteProfile")?)?;
    if profile_id == "default" {
        return Ok(Value::Bool(false));
    }
    let user_data = storage::user_data_dir(ctx.app)?;
    let mut profiles = load_profiles_in_dir(&user_data);
    let before = profiles.len();
    profiles.retain(|p| p.get("id").and_then(Value::as_str) != Some(profile_id.as_str()));
    if profiles.len() == before {
        return Ok(Value::Bool(false));
    }
    write_json_atomic(&profiles_json_path(&user_data), &Value::Array(profiles))?;
    if let Ok(data_dir) = profile_data_dir(&user_data, &profile_id) {
        if data_dir.exists() {
            let _ = fs::remove_dir_all(&data_dir);
        }
    }
    let _ = ctx.window.emit("host:browser:session-profiles-changed", ());
    Ok(Value::Bool(true))
}

fn browser_identity_get(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let user_data = storage::user_data_dir(ctx.app)?;
    let saved = read_json_or_default(&identity_json_path(&user_data), Value::Null);
    let mode = saved
        .get("mode")
        .and_then(Value::as_str)
        .filter(|m| *m == "clean" || *m == "native")
        .unwrap_or("native");
    let state_kind = if saved.is_object() { "valid" } else { "missing" };
    Ok(json!({
        "identity": {
            "state": state_kind,
            "appliedMode": mode,
            "configuredMode": mode,
            "explicitSelection": saved.is_object(),
            "migrationNoticePending": false,
            "restartRequired": false,
        },
        "migrationNotice": Value::Null,
    }))
}

fn browser_identity_set(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let raw_mode = params
        .as_ref()
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.get("mode").and_then(Value::as_str).map(str::to_string))
        })
        .unwrap_or_else(|| "native".to_string());
    let mode = if raw_mode == "clean" { "clean" } else { "native" };
    let user_data = storage::user_data_dir(ctx.app)?;
    write_json_atomic(&identity_json_path(&user_data), &json!({ "mode": mode }))?;
    Ok(json!({
        "ok": true,
        "identity": {
            "state": "valid",
            "appliedMode": mode,
            "configuredMode": mode,
            "explicitSelection": true,
            "migrationNoticePending": false,
            "restartRequired": false,
        },
    }))
}

fn browser_session_detect_browsers(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut found = Vec::new();
    let candidates: Vec<(&str, &str, PathBuf)> = {
        #[cfg(target_os = "macos")]
        {
            let base = std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|h| h.join("Library").join("Application Support"))
                .unwrap_or_default();
            vec![
                ("chrome", "Google Chrome", base.join("Google/Chrome")),
                ("arc", "Arc", base.join("Arc/User Data")),
                ("edge", "Microsoft Edge", base.join("Microsoft Edge")),
                ("chromium", "Chromium", base.join("Chromium")),
                ("vivaldi", "Vivaldi", base.join("Vivaldi")),
            ]
        }
        #[cfg(target_os = "windows")]
        {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_default();
            vec![
                ("chrome", "Google Chrome", base.join("Google\\Chrome\\User Data")),
                ("edge", "Microsoft Edge", base.join("Microsoft\\Edge\\User Data")),
                ("chromium", "Chromium", base.join("Chromium\\User Data")),
                ("vivaldi", "Vivaldi", base.join("Vivaldi\\User Data")),
            ]
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let base = std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|h| h.join(".config"))
                .unwrap_or_default();
            vec![
                ("chrome", "Google Chrome", base.join("google-chrome")),
                ("chromium", "Chromium", base.join("chromium")),
                ("edge", "Microsoft Edge", base.join("microsoft-edge")),
                ("vivaldi", "Vivaldi", base.join("vivaldi")),
            ]
        }
    };

    for (family, label, dir) in candidates {
        if !dir.is_dir() {
            continue;
        }
        let mut profiles = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if p.is_dir() && (name == "Default" || name.starts_with("Profile ")) {
                    profiles.push(json!({ "name": name, "directory": name }));
                }
            }
        }
        if !profiles.is_empty() {
            found.push(json!({
                "family": family,
                "label": label,
                "profiles": profiles,
                "selectedProfile": "Default",
            }));
        }
    }
    Ok(Value::Array(found))
}

fn browser_session_import_unavailable(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "code": "unsupported",
        "message": "Browser cookie decryption/import requires platform browser-profile keyring support.",
    }))
}

fn browser_session_route_sources(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({}))
}

fn browser_site_permissions_list(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sitePermissionsList")?;
    let profile_id =
        sanitize_profile_id(&catalog::required_text(args, "profileId", "browser.sitePermissionsList")?)?;
    let user_data = storage::user_data_dir(ctx.app)?;
    let doc = read_json_or_default(&site_permissions_path(&user_data), json!({}));
    Ok(doc
        .get(&profile_id)
        .filter(|v| v.is_array())
        .cloned()
        .unwrap_or_else(|| json!([])))
}

fn browser_site_permissions_set(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sitePermissionsSet")?;
    let profile_id =
        sanitize_profile_id(&catalog::required_text(args, "profileId", "browser.sitePermissionsSet")?)?;
    let origin = catalog::required_text(args, "origin", "browser.sitePermissionsSet")?;
    let permission = catalog::required_text(args, "permission", "browser.sitePermissionsSet")?;
    let decision = args.get("decision").cloned().unwrap_or(Value::Null);

    let user_data = storage::user_data_dir(ctx.app)?;
    let mut doc = read_json_or_default(&site_permissions_path(&user_data), json!({}))
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut entries = doc
        .get(&profile_id)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    entries.retain(|e| {
        !(e.get("origin").and_then(Value::as_str) == Some(origin.as_str())
            && e.get("permission").and_then(Value::as_str) == Some(permission.as_str()))
    });
    if !decision.is_null() {
        entries.push(json!({
            "origin": origin,
            "permission": permission,
            "decision": decision,
        }));
    }
    let result = Value::Array(entries);
    doc.insert(profile_id, result.clone());
    write_json_atomic(&site_permissions_path(&user_data), &Value::Object(doc))?;
    Ok(result)
}

fn browser_session_resolve_partition(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|v| v.get("profileId"))
        .and_then(Value::as_str)
        .unwrap_or("default");
    let user_data = storage::user_data_dir(ctx.app)?;
    let profiles = load_profiles_in_dir(&user_data);
    let partition = profiles
        .iter()
        .find(|p| p.get("id").and_then(Value::as_str) == Some(profile_id))
        .and_then(|p| p.get("partition").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(|| profile_partition_for_id(profile_id));
    Ok(Value::String(partition))
}

fn browser_session_google_clear_target(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.sessionGoogleCookieClearTarget")?;
    let profile_id =
        catalog::required_text(args, "profileId", "browser.sessionGoogleCookieClearTarget")?;
    let env_id = args.get("environmentId").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "profileId": profile_id,
        "environmentId": env_id,
        "partition": profile_partition_for_id(&profile_id),
        "routeIdentity": Value::Null,
    }))
}

fn browser_session_clear_google_cookies(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!("empty"))
}

// --- Element grab & discard protection ---

fn browser_set_grab_mode(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let active = params
        .as_ref()
        .and_then(|v| v.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok(json!({ "ok": true, "active": active }))
}

fn browser_await_grab_selection(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "reason": "Element grab requires an embedded Chromium WebContents guest (ADR-0005).",
    }))
}

fn browser_cancel_grab(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(page_id) = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut guard) = state().lock() {
            guard.grab_ops.remove(page_id);
        }
    }
    Ok(Value::Bool(true))
}

fn browser_grab_fail(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "reason": "Element grab extraction is unavailable in the Tauri webview host.",
    }))
}

fn browser_prepare_page_attach(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let url = params
        .as_ref()
        .and_then(|v| v.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("about:blank");
    Ok(Value::String(url.to_string()))
}

fn browser_reserve_guest_discard(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(page_id) = params
        .as_ref()
        .and_then(|v| v.get("browserPageId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut guard) = state().lock() {
            guard.reserved_discards.insert(page_id.to_string());
        }
    }
    Ok(Value::Bool(true))
}

fn browser_get_guest_discard_protection(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let wc_id = params
        .as_ref()
        .and_then(|v| v.get("webContentsId"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Ok(json!({
        "webContentsId": wc_id,
        "protection": "discardable",
        "reason": "clean",
    }))
}

fn browser_set_page_audio_muted(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "browser.setPageAudioMuted")?;
    let page_id = catalog::required_text(args, "browserPageId", "browser.setPageAudioMuted")?;
    let muted = args.get("muted").and_then(Value::as_bool).unwrap_or(false);
    if let Ok(mut guard) = state().lock() {
        if muted {
            guard.muted_pages.insert(page_id.clone());
        } else {
            guard.muted_pages.remove(&page_id);
        }
    }
    let _ = ctx.window.emit(
        "host:browser:audio-muted-changed",
        json!({ "browserPageId": page_id, "muted": muted }),
    );
    Ok(Value::Bool(true))
}

// --- Chrome Extensions feature-gate boundary (ADR-0005) ---

fn browser_extensions_list(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "active": false,
        "extensions": [],
    }))
}

fn browser_extensions_action_unsupported(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "error": "Chrome extensions are not supported in the Tauri host (ADR-0005).",
        "failure": { "reason": "support-disabled" },
    }))
}

fn browser_extensions_webstore_unsupported(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "status": "failed",
        "error": "Chrome Web Store installs are not supported in the Tauri host (ADR-0005).",
        "failure": { "reason": "support-disabled" },
    }))
}

fn browser_empty_array(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

pub const ROUTES: Routes = &[
    ("browser.getGuestMetadata", browser_get_guest_metadata),
    ("browser.registerGuest", browser_register_guest),
    ("browser.isGuestRegistered", browser_is_guest_registered),
    ("browser.repairGuestRegistration", browser_register_guest),
    ("browser.unregisterGuest", browser_unregister_guest),
    ("browser.reportGuestVisibility", browser_noop_null),
    ("browser.refuseGuestIdleDiscard", browser_noop_null),
    ("browser.respondWebAuthnAccount", browser_noop_false),
    ("browser.respondPagePrompt", browser_respond_page_prompt),
    ("browser.openStreamedExternalAppLink", browser_open_streamed_external_app_link),
    ("browser.openDevTools", browser_open_dev_tools),
    ("browser.closeDevTools", browser_close_dev_tools),
    ("browser.setDevToolsDockBounds", browser_set_dev_tools_dock_bounds),
    ("browser.addWordToDictionary", browser_noop_true),
    ("browser.copyImageAt", browser_noop_false),
    ("browser.insertDictationText", browser_noop_false),
    ("browser.setViewportOverride", browser_set_viewport_override),
    ("browser.getPageSiteDisplay", browser_get_page_site_display),
    ("browser.zoomPage", browser_zoom_page),
    ("browser.setPageSiteColorScheme", browser_set_page_site_color_scheme),
    ("browser.reportViewportScrollState", browser_noop_null),
    ("browser.setAnnotationViewportBridge", browser_noop_true),
    ("browser.publishClientPageMetadata", browser_publish_client_page_metadata),
    ("browser.proceedCertificate", browser_proceed_certificate),
    ("browser.cancelDownload", browser_noop_false),
    ("browser.copyServerDownload", browser_copy_server_download),
    ("browser.cancelServerDownloadCopy", browser_noop_false),
    ("browser.sessionListProfiles", browser_session_list_profiles),
    ("browser.prepareSshWorkspacePartition", browser_prepare_ssh_partition),
    ("browser.sessionCreateProfile", browser_session_create_profile),
    ("browser.sessionEnsureManagedProfile", browser_session_ensure_managed_profile),
    ("browser.identityGet", browser_identity_get),
    ("browser.identitySet", browser_identity_set),
    ("browser.sessionDeleteProfile", browser_session_delete_profile),
    ("browser.sessionImportCookies", browser_session_import_unavailable),
    ("browser.sessionDetectBrowsers", browser_session_detect_browsers),
    ("browser.sessionDetectBrowsersForClientHost", browser_noop_null),
    ("browser.sessionImportFromBrowser", browser_session_import_unavailable),
    ("browser.sessionImportFromBrowserForClientHost", browser_noop_null),
    ("browser.sessionClientRouteImportSources", browser_session_route_sources),
    ("browser.sitePermissionsList", browser_site_permissions_list),
    ("browser.sitePermissionsSet", browser_site_permissions_set),
    ("browser.notifyActiveTabChanged", browser_noop_true),
    ("browser.extensionsList", browser_extensions_list),
    ("browser.extensionsSetEnabled", browser_extensions_action_unsupported),
    ("browser.extensionsRemove", browser_extensions_action_unsupported),
    ("browser.extensionsLoadUnpacked", browser_extensions_action_unsupported),
    ("browser.extensionsReload", browser_extensions_action_unsupported),
    ("browser.extensionsOpenOptions", browser_extensions_action_unsupported),
    ("browser.extensionsReviewUpdate", browser_extensions_action_unsupported),
    ("browser.setGrabMode", browser_set_grab_mode),
    ("browser.awaitGrabSelection", browser_await_grab_selection),
    ("browser.cancelGrab", browser_cancel_grab),
    ("browser.setGrabLabelAvoidArea", browser_noop_true),
    ("browser.grabPickedElementPresent", browser_noop_null),
    ("browser.captureSelectionScreenshot", browser_grab_fail),
    ("browser.extractHoverPayload", browser_grab_fail),
    ("browser.captureCleanPage", browser_noop_null),
    ("browser.preparePageAttach", browser_prepare_page_attach),
    ("browser.reserveGuestDiscard", browser_reserve_guest_discard),
    ("browser.wakeClientPage", browser_noop_false),
    ("browser.acknowledgeGuestRemoval", browser_noop_true),
    ("browser.getGuestDiscardProtection", browser_get_guest_discard_protection),
    ("browser.extensionsToolbarState", browser_noop_null),
    ("browser.extensionsSetPinned", browser_extensions_action_unsupported),
    ("browser.extensionsActivateAction", browser_extensions_action_unsupported),
    ("browser.extensionsPageIcon", browser_noop_null),
    ("browser.replyTabActivate", browser_noop_null),
    ("browser.extensionsSidePanels", browser_empty_array),
    ("browser.extensionsSidePanelAttach", browser_noop_null),
    ("browser.extensionsSidePanelClose", browser_noop_null),
    ("browser.extensionsSidePanelShown", browser_noop_null),
    ("browser.extensionsInstallFromWebStore", browser_extensions_webstore_unsupported),
    ("browser.respondExtensionInstallPrompt", browser_noop_false),
    ("browser.extensionsContextMenuClick", browser_noop_false),
    ("browser.extensionsActionContextMenu", browser_noop_null),
    ("browser.sessionImportCookiesForClientHost", browser_noop_null),
    ("browser.sessionResolvePartition", browser_session_resolve_partition),
    ("browser.sessionGoogleCookieClearTarget", browser_session_google_clear_target),
    ("browser.sessionClearGoogleCookies", browser_session_clear_google_cookies),
    ("browser.sessionClearCookies", browser_noop_true),
    ("browser.sessionClearCookiesForClientHost", browser_noop_null),
    ("browser.sessionClearCookiesForSshHost", browser_noop_true),
    ("browser.agentInputFocusGuardReady", browser_noop_null),
    ("browser.agentCursorArrived", browser_noop_null),
    ("browser.stopRemoteHostControl", browser_noop_null),
    ("browser.disallowRemoteHostControl", browser_noop_false),
    ("browser.setPageAudioMuted", browser_set_page_audio_muted),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_external_links_and_blocks_dangerous_schemes() {
        assert_eq!(
            validate_external_link_url("https://example.com/a?b=1").unwrap(),
            "https://example.com/a?b=1"
        );
        assert!(validate_external_link_url("http://127.0.0.1:3000").is_ok());
        assert!(validate_external_link_url("mailto:dev@example.com").is_ok());

        assert!(validate_external_link_url("javascript:alert(1)").is_err());
        assert!(validate_external_link_url("file:///etc/passwd").is_err());
        assert!(validate_external_link_url("data:text/html,<script>").is_err());
        assert!(validate_external_link_url("https://bad\nurl").is_err());
    }

    #[test]
    fn manages_browser_profiles_containment_and_site_display() {
        let dir = std::env::temp_dir().join(format!("orca-browser-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let defaults = load_profiles_in_dir(&dir);
        assert_eq!(defaults.len(), 1);
        assert_eq!(defaults[0]["id"], "default");
        assert!(sanitize_profile_id("../escape").is_err());
        assert!(sanitize_profile_id("prof_1-ok").is_ok());

        let data_path = profile_data_dir(&dir, "prof_1").unwrap();
        assert!(data_path.starts_with(browser_profiles_dir(&dir).join("data")));

        write_json_atomic(
            &site_display_path(&dir),
            &json!({ "example.com": { "zoomLevel": 1.5, "colorScheme": "dark" } }),
        )
        .unwrap();
        let display = read_site_display_entry(&dir, "example.com");
        assert_eq!(display["zoomLevel"], 1.5);
        assert_eq!(display["siteHasZoom"], true);
        assert_eq!(display["colorScheme"], "dark");

        let _ = fs::remove_dir_all(&dir);
    }
}
