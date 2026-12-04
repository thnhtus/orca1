use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static SESSION_WRITE_LOCK: Mutex<()> = Mutex::new(());
static DESKTOP_RELAYS_VERSION: AtomicU64 = AtomicU64::new(0);
const TERMINAL_SCROLLBACK_BYTE_LIMIT: u64 = 16 * 1024 * 1024;

fn normalize_host_id(raw: Option<&str>) -> &str {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("local")
}

fn session_get(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host_id = normalize_host_id(
        params
            .as_ref()
            .and_then(|value| value.get("hostId"))
            .and_then(Value::as_str),
    );

    if host_id == "local" {
        return Ok(
            storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
                .unwrap_or_else(|| serde_json::json!({})),
        );
    }

    let partitions =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?;
    let entry = partitions
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|map| map.get(host_id))
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    Ok(entry)
}

fn session_list_host_ids(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut ids = vec!["local".to_string()];
    if let Some(Value::Object(map)) =
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
    {
        for key in map.keys() {
            if key != "local" {
                ids.push(key.clone());
            }
        }
    }
    to_host_value(ids)
}

fn write_partition(
    app: &tauri::AppHandle,
    host_id: &str,
    next_state: &Value,
) -> Result<(), String> {
    if host_id == "local" {
        storage::write_profile_state_domain(app, "workspaceSession", next_state, None)?;
        return Ok(());
    }
    let mut map = match storage::read_optional_profile_state_domain(app, "workspaceSessionsByHostId")?
    {
        Some(Value::Object(existing)) => existing,
        _ => serde_json::Map::new(),
    };
    map.insert(host_id.to_string(), next_state.clone());
    storage::write_profile_state_domain(app, "workspaceSessionsByHostId", &Value::Object(map), None)?;
    Ok(())
}

fn session_set(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.set requires params".to_string())?;
    let state = params
        .get("state")
        .ok_or_else(|| "session.set requires state".to_string())?;
    if !state.is_object() {
        return Err("session.set requires a state object".to_string());
    }
    let host_id = normalize_host_id(params.get("hostId").and_then(Value::as_str));
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;
    write_partition(ctx.app, host_id, state)?;
    Ok(serde_json::json!({ "status": "applied" }))
}

fn session_patch(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.patch requires params".to_string())?;
    let Some(patch) = params.get("patch").and_then(Value::as_object) else {
        return Err("session.patch requires a patch object".to_string());
    };
    let host_id = normalize_host_id(params.get("hostId").and_then(Value::as_str));
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;

    let current = if host_id == "local" {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
    } else {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
            .and_then(|value| value.get(host_id).cloned())
    };
    let mut merged = match current {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    for (key, value) in patch {
        merged.insert(key.clone(), value.clone());
    }
    write_partition(ctx.app, host_id, &Value::Object(merged))?;
    Ok(Value::Null)
}

fn is_valid_scrollback_ref(scrollback_ref: &str) -> bool {
    scrollback_ref.len() == 35
        && scrollback_ref.starts_with("v1-")
        && scrollback_ref[3..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn read_terminal_scrollback_from_roots(roots: &[&Path], scrollback_ref: &str) -> Option<String> {
    if !is_valid_scrollback_ref(scrollback_ref) {
        return None;
    }
    let file_name = format!("{scrollback_ref}.bin");
    for root in roots {
        let path = root.join("terminal-scrollback").join(&file_name);
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > TERMINAL_SCROLLBACK_BYTE_LIMIT {
            return None;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            return None;
        };
        if !bytes.is_empty() {
            return Some(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    None
}

fn session_read_terminal_scrollback(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let Some(scrollback_ref) = params
        .as_ref()
        .and_then(|value| value.get("ref"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Null);
    };
    let primary = storage::profile_storage_dir(ctx.app)?;
    let fallback = storage::user_data_dir(ctx.app)?;
    let content =
        read_terminal_scrollback_from_roots(&[primary.as_path(), fallback.as_path()], scrollback_ref);
    to_host_value(content)
}

fn session_desktop_relays_version(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    to_host_value(DESKTOP_RELAYS_VERSION.load(Ordering::SeqCst))
}

fn remove_leaf_from_layout(node: &Value, leaf_id: &str) -> (Option<Value>, bool) {
    let Some(obj) = node.as_object() else {
        return (Some(node.clone()), false);
    };
    match obj.get("type").and_then(Value::as_str) {
        Some("leaf") => {
            if obj.get("leafId").and_then(Value::as_str) == Some(leaf_id) {
                (None, true)
            } else {
                (Some(node.clone()), false)
            }
        }
        Some("split") => {
            let first = obj.get("first");
            let second = obj.get("second");
            let (next_first, removed_first) = first
                .map(|f| remove_leaf_from_layout(f, leaf_id))
                .unwrap_or((None, false));
            let (next_second, removed_second) = second
                .map(|s| remove_leaf_from_layout(s, leaf_id))
                .unwrap_or((None, false));
            let removed = removed_first || removed_second;
            match (next_first, next_second) {
                (None, other) | (other, None) => (other, removed),
                (Some(f), Some(s)) => {
                    let mut next = obj.clone();
                    next.insert("first".to_string(), f);
                    next.insert("second".to_string(), s);
                    (Some(Value::Object(next)), removed)
                }
            }
        }
        _ => (Some(node.clone()), false),
    }
}

fn first_leaf_id(node: &Value) -> Option<String> {
    let obj = node.as_object()?;
    match obj.get("type").and_then(Value::as_str) {
        Some("leaf") => obj
            .get("leafId")
            .and_then(Value::as_str)
            .map(str::to_string),
        Some("split") => obj
            .get("first")
            .and_then(first_leaf_id)
            .or_else(|| obj.get("second").and_then(first_leaf_id)),
        _ => None,
    }
}

fn close_tab_in_session(map: &mut serde_json::Map<String, Value>, worktree_id: &str, tab_id: &str) {
    let mut next_active: Option<String> = None;
    if let Some(tabs_by_wt) = map.get_mut("tabsByWorktree").and_then(Value::as_object_mut) {
        if let Some(Value::Array(tabs)) = tabs_by_wt.get_mut(worktree_id) {
            let closing_idx = tabs
                .iter()
                .position(|tab| tab.get("id").and_then(Value::as_str) == Some(tab_id));
            tabs.retain(|tab| tab.get("id").and_then(Value::as_str) != Some(tab_id));
            if let Some(idx) = closing_idx {
                next_active = tabs
                    .get(idx)
                    .or_else(|| tabs.last())
                    .and_then(|tab| tab.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
        }
    }
    if let Some(active_map) = map
        .get_mut("activeTabByWorktree")
        .and_then(Value::as_object_mut)
    {
        if active_map.get(worktree_id).and_then(Value::as_str) == Some(tab_id) {
            match next_active {
                Some(id) => active_map.insert(worktree_id.to_string(), Value::String(id)),
                None => active_map.insert(worktree_id.to_string(), Value::Null),
            };
        }
    }
    if let Some(layouts) = map
        .get_mut("terminalLayoutsByTabId")
        .and_then(Value::as_object_mut)
    {
        layouts.remove(tab_id);
    }
    if let Some(orders) = map
        .get_mut("tabBarOrderByWorktree")
        .and_then(Value::as_object_mut)
    {
        if let Some(Value::Array(items)) = orders.get_mut(worktree_id) {
            items.retain(|item| item.as_str() != Some(tab_id));
        }
    }
}

pub(crate) fn close_terminal_surface_in_state(
    state: &mut Value,
    worktree_id: &str,
    tab_id: &str,
    leaf_id: Option<&str>,
    reason: &str,
    now_ms: u64,
) -> Result<(), String> {
    let Some(map) = state.as_object_mut() else {
        return Err("workspaceSession must be a JSON object".to_string());
    };
    if let Some(target_leaf_id) = leaf_id {
        let mut close_whole_tab = false;
        let mut removed_pane = false;
        if let Some(layouts) = map
            .get_mut("terminalLayoutsByTabId")
            .and_then(Value::as_object_mut)
        {
            if let Some(layout_obj) = layouts.get_mut(tab_id).and_then(Value::as_object_mut) {
                if let Some(root) = layout_obj.get("root").cloned() {
                    let (next_root, removed) = remove_leaf_from_layout(&root, target_leaf_id);
                    removed_pane = removed;
                    match next_root {
                        None if removed => {
                            close_whole_tab = true;
                        }
                        Some(updated_root) if removed => {
                            if let Some(pty_map) = layout_obj
                                .get_mut("ptyIdsByLeafId")
                                .and_then(Value::as_object_mut)
                            {
                                pty_map.remove(target_leaf_id);
                            }
                            if layout_obj.get("focusedLeafId").and_then(Value::as_str)
                                == Some(target_leaf_id)
                            {
                                if let Some(fallback) = first_leaf_id(&updated_root) {
                                    layout_obj.insert(
                                        "focusedLeafId".to_string(),
                                        Value::String(fallback),
                                    );
                                }
                            }
                            layout_obj.insert("root".to_string(), updated_root);
                        }
                        _ => {}
                    }
                }
            }
        }
        if close_whole_tab {
            close_tab_in_session(map, worktree_id, tab_id);
        } else if !removed_pane {
            return Ok(());
        }
    } else {
        close_tab_in_session(map, worktree_id, tab_id);
    }

    let mut tombstones = match map.remove("closedTerminalTabTombstonesByTabId") {
        Some(Value::Object(existing)) => existing,
        _ => serde_json::Map::new(),
    };
    if leaf_id.is_none() || !map
        .get("terminalLayoutsByTabId")
        .and_then(Value::as_object)
        .is_some_and(|layouts| layouts.contains_key(tab_id))
    {
        tombstones.insert(
            tab_id.to_string(),
            serde_json::json!({
                "worktreeId": worktree_id,
                "reason": reason,
                "closedAt": now_ms,
            }),
        );
    }
    map.insert(
        "closedTerminalTabTombstonesByTabId".to_string(),
        Value::Object(tombstones),
    );
    Ok(())
}

fn session_close_terminal_surface(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "invalid_terminal_surface".to_string())?;
    let worktree_id = params
        .get("worktreeId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "invalid_terminal_surface".to_string())?;
    let target = params
        .get("target")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalid_terminal_surface".to_string())?;
    let kind = target
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalid_terminal_surface".to_string())?;
    let tab_id = target
        .get("tabId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "invalid_terminal_surface".to_string())?;
    let leaf_id = match kind {
        "tab" => None,
        "pane" => Some(
            target
                .get("leafId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "invalid_terminal_surface".to_string())?,
        ),
        _ => return Err("invalid_terminal_surface".to_string()),
    };
    let reason = match params.get("reason").and_then(Value::as_str) {
        Some("cleanup") => "cleanup",
        _ => "user",
    };

    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;
    let mut state = storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
        .unwrap_or_else(|| serde_json::json!({}));
    close_terminal_surface_in_state(
        &mut state,
        worktree_id,
        tab_id,
        leaf_id,
        reason,
        storage::now_millis(),
    )?;
    storage::write_profile_state_domain(ctx.app, "workspaceSession", &state, None)?;
    DESKTOP_RELAYS_VERSION.fetch_add(1, Ordering::SeqCst);
    Ok(Value::Null)
}

fn session_patch_entries(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.patchEntries requires params".to_string())?;
    let host_id = normalize_host_id(params.get("hostId").and_then(Value::as_str));
    let args = params.get("args").unwrap_or(&Value::Null);
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;

    let current = if host_id == "local" {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
    } else {
        storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
            .and_then(|value| value.get(host_id).cloned())
    };
    let mut merged = match current {
        Some(Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };

    if let Some(fields) = args.get("fields").and_then(Value::as_object) {
        for (k, v) in fields {
            merged.insert(k.clone(), v.clone());
        }
    }
    if let Some(entries) = args.get("entries").and_then(Value::as_object) {
        for (field, change) in entries {
            let mut field_map = merged
                .get(field)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(removes) = change.get("remove").and_then(Value::as_array) {
                for key in removes.iter().filter_map(Value::as_str) {
                    field_map.remove(key);
                }
            }
            if let Some(sets) = change.get("set").and_then(Value::as_object) {
                for (k, v) in sets {
                    field_map.insert(k.clone(), v.clone());
                }
            }
            merged.insert(field.clone(), Value::Object(field_map));
        }
    }

    write_partition(ctx.app, host_id, &Value::Object(merged))?;
    DESKTOP_RELAYS_VERSION.fetch_add(1, Ordering::SeqCst);
    Ok(serde_json::json!({ "status": "applied" }))
}

fn session_apply_desktop_relays(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "session.applyDesktopRelays requires params".to_string())?;
    let hosts = params
        .get("hosts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let _guard = SESSION_WRITE_LOCK
        .lock()
        .map_err(|_| "session write lock poisoned".to_string())?;

    let mut applied = Vec::new();
    let mut unchanged = Vec::new();
    for entry in hosts {
        let Some(raw_host_id) = entry.get("hostId").and_then(Value::as_str) else {
            continue;
        };
        let host_id = normalize_host_id(Some(raw_host_id));
        let Some(relays) = entry.get("relayIdsByTabId").and_then(Value::as_object) else {
            unchanged.push(Value::String(host_id.to_string()));
            continue;
        };
        let current = if host_id == "local" {
            storage::read_optional_profile_state_domain(ctx.app, "workspaceSession")?
        } else {
            storage::read_optional_profile_state_domain(ctx.app, "workspaceSessionsByHostId")?
                .and_then(|value| value.get(host_id).cloned())
        };
        let mut merged = match current {
            Some(Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        };
        let mut remote_ids = merged
            .get("remoteSessionIdsByTabId")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut changed = false;
        if let Some(removed) = entry.get("removedTabIds").and_then(Value::as_array) {
            for tab_id in removed.iter().filter_map(Value::as_str) {
                if remote_ids.remove(tab_id).is_some() {
                    changed = true;
                }
            }
        }
        for (tab_id, relay_id) in relays {
            if remote_ids.get(tab_id) != Some(relay_id) {
                remote_ids.insert(tab_id.clone(), relay_id.clone());
                changed = true;
            }
        }
        if changed {
            merged.insert(
                "remoteSessionIdsByTabId".to_string(),
                Value::Object(remote_ids),
            );
            write_partition(ctx.app, host_id, &Value::Object(merged))?;
            applied.push(Value::String(host_id.to_string()));
        } else {
            unchanged.push(Value::String(host_id.to_string()));
        }
    }
    DESKTOP_RELAYS_VERSION.fetch_add(1, Ordering::SeqCst);
    Ok(serde_json::json!({
        "applied": applied,
        "unchanged": unchanged,
        "skipped": [],
        "refused": [],
    }))
}

pub const ROUTES: Routes = &[
    ("session.get", session_get),
    ("session.listHostIds", session_list_host_ids),
    ("session.set", session_set),
    ("session.patch", session_patch),
    ("session.patchEntries", session_patch_entries),
    (
        "session.desktopRelaysVersion",
        session_desktop_relays_version,
    ),
    ("session.applyDesktopRelays", session_apply_desktop_relays),
    (
        "session.closeTerminalSurface",
        session_close_terminal_surface,
    ),
    (
        "session.readTerminalScrollback",
        session_read_terminal_scrollback,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_pane_and_promotes_sibling_or_closes_tab() {
        let mut session = serde_json::json!({
            "activeTabByWorktree": { "wt1": "tab1" },
            "tabsByWorktree": {
                "wt1": [{ "id": "tab1", "title": "Terminal" }]
            },
            "terminalLayoutsByTabId": {
                "tab1": {
                    "focusedLeafId": "leaf1",
                    "ptyIdsByLeafId": { "leaf1": "pty-1", "leaf2": "pty-2" },
                    "root": {
                        "type": "split",
                        "direction": "horizontal",
                        "ratio": 0.5,
                        "first": { "type": "leaf", "leafId": "leaf1" },
                        "second": { "type": "leaf", "leafId": "leaf2" }
                    }
                }
            }
        });

        close_terminal_surface_in_state(&mut session, "wt1", "tab1", Some("leaf1"), "user", 100)
            .unwrap();
        assert_eq!(session["terminalLayoutsByTabId"]["tab1"]["focusedLeafId"], "leaf2");
        assert_eq!(
            session["terminalLayoutsByTabId"]["tab1"]["root"]["leafId"],
            "leaf2"
        );
        assert!(session["closedTerminalTabTombstonesByTabId"]["tab1"].is_null());

        close_terminal_surface_in_state(&mut session, "wt1", "tab1", Some("leaf2"), "user", 200)
            .unwrap();
        assert!(session["tabsByWorktree"]["wt1"].as_array().unwrap().is_empty());
        assert!(session["terminalLayoutsByTabId"]["tab1"].is_null());
        assert_eq!(
            session["closedTerminalTabTombstonesByTabId"]["tab1"]["reason"],
            "user"
        );
    }

    #[test]
    fn reads_valid_scrollback_ref_and_rejects_traversal() {
        let base = std::env::temp_dir().join("orca-session-scrollback-test");
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("terminal-scrollback");
        std::fs::create_dir_all(&dir).unwrap();
        let valid_ref = "v1-0123456789abcdef0123456789abcdef";
        std::fs::write(dir.join(format!("{valid_ref}.bin")), "hello scrollback").unwrap();

        assert_eq!(
            read_terminal_scrollback_from_roots(&[base.as_path()], valid_ref).as_deref(),
            Some("hello scrollback")
        );
        assert_eq!(
            read_terminal_scrollback_from_roots(&[base.as_path()], "../escape"),
            None
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
