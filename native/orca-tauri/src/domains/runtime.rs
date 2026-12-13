use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use tauri::Emitter;

#[derive(Default)]
struct LocalRuntimeState {
    renderer_graph_epoch: u64,
    graph_status: Option<String>,
    live_tab_count: usize,
    live_leaf_count: usize,
    fit_overrides: HashMap<String, Value>,
    terminal_drivers: HashMap<String, Value>,
    browser_drivers: HashMap<String, Value>,
    remote_viewer_pages: HashSet<String>,
    client_hosted_rows: Vec<Value>,
    agent_status_rows: HashMap<String, Value>,
    subscriptions: HashSet<String>,
}

fn runtime_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        catalog::random_id().unwrap_or_else(|_| "orca-tauri-local-runtime".to_string())
    })
}

fn state() -> &'static Mutex<LocalRuntimeState> {
    static STATE: OnceLock<Mutex<LocalRuntimeState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(LocalRuntimeState::default()))
}

fn host_platform() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "darwin"
    }
    #[cfg(target_os = "windows")]
    {
        "win32"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "linux"
    }
}

fn build_runtime_status(st: &LocalRuntimeState) -> Value {
    json!({
        "runtimeId": runtime_id(),
        "rendererGraphEpoch": st.renderer_graph_epoch,
        "graphStatus": st.graph_status.as_deref().unwrap_or("ready"),
        "authoritativeWindowId": 1,
        "desktopWindowStatus": "available",
        "liveTabCount": st.live_tab_count,
        "liveLeafCount": st.live_leaf_count,
        "runtimeProtocolVersion": 1,
        "capabilities": [],
        "degradations": [],
        "appVersion": env!("CARGO_PKG_VERSION"),
        "hostPlatform": host_platform(),
        "deviceScope": "runtime",
    })
}

fn sync_agent_status_inner(st: &mut LocalRuntimeState, batch: &Value) -> Result<Value, String> {
    let obj = batch
        .as_object()
        .ok_or("runtime.syncAgentStatus requires an object")?;
    if obj.get("type").and_then(Value::as_str) == Some("snapshot") {
        st.agent_status_rows.clear();
    }
    if let Some(rows) = obj.get("rows").and_then(Value::as_array) {
        for row in rows {
            let key = serde_json::to_string(&json!([
                row.get("paneKey").cloned().unwrap_or(Value::Null),
                row.get("leafId").cloned().unwrap_or(Value::Null),
                row.get("rendererPtyId").cloned().unwrap_or(Value::Null),
            ]))
            .unwrap_or_default();
            if row.get("row").map(Value::is_null).unwrap_or(true) {
                st.agent_status_rows.remove(&key);
            } else {
                st.agent_status_rows.insert(key, row.clone());
            }
        }
    }
    Ok(json!({ "accepted": true }))
}

fn sync_window_graph_inner(st: &mut LocalRuntimeState, graph: &Value) -> Result<Value, String> {
    let obj = graph
        .as_object()
        .ok_or("runtime.syncWindowGraph requires a graph object")?;
    let tab_count = obj
        .get("tabs")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let leaf_count = obj
        .get("leaves")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);

    st.renderer_graph_epoch += 1;
    st.graph_status = Some("ready".to_string());
    st.live_tab_count = tab_count;
    st.live_leaf_count = leaf_count;

    Ok(build_runtime_status(st))
}

fn dispatch_local_rpc(st: &LocalRuntimeState, id: &str, method: &str, _params: Option<&Value>) -> Value {
    match method {
        "runtime.status" | "status.get" => json!({
            "id": id,
            "ok": true,
            "result": build_runtime_status(st),
            "_meta": { "runtimeId": runtime_id() },
        }),
        "runtime.ping" | "health.ping" => json!({
            "id": id,
            "ok": true,
            "result": { "ok": true },
            "_meta": { "runtimeId": runtime_id() },
        }),
        _ => json!({
            "id": id,
            "ok": false,
            "error": {
                "code": "method_not_found",
                "message": format!("Unknown local runtime RPC method: {method}"),
            },
            "_meta": { "runtimeId": runtime_id() },
        }),
    }
}

fn restore_terminal_fit_inner(st: &mut LocalRuntimeState, pty_id: &str) -> bool {
    st.fit_overrides.remove(pty_id).is_some()
}

fn runtime_sync_agent_status(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let batch = params.ok_or("runtime.syncAgentStatus requires batch payload")?;
    let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    sync_agent_status_inner(&mut guard, &batch)
}

fn runtime_sync_window_graph(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let graph = params.ok_or("runtime.syncWindowGraph requires graph payload")?;
    let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    sync_window_graph_inner(&mut guard, &graph)
}

fn runtime_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    Ok(build_runtime_status(&guard))
}

fn runtime_call(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtime.call")?;
    let method = catalog::required_text(args, "method", "runtime.call")?;
    let req_id = catalog::random_id()?;
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    Ok(dispatch_local_rpc(&guard, &req_id, &method, args.get("params")))
}

fn runtime_subscribe(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtime.subscribe")?;
    let method = catalog::required_text(args, "method", "runtime.subscribe")?;
    let sub_id = catalog::random_id()?;
    let initial = {
        let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
        guard.subscriptions.insert(sub_id.clone());
        dispatch_local_rpc(&guard, &sub_id, &method, args.get("params"))
    };
    let event_name = format!("host:runtime:sub:{sub_id}");
    let _ = ctx.window.emit(&event_name, initial);
    Ok(json!({ "subscriptionId": sub_id }))
}

fn runtime_unsubscribe(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = catalog::object_of(&params, "runtime.unsubscribe")?;
    let sub_id = catalog::required_text(args, "subscriptionId", "runtime.unsubscribe")?;
    let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    guard.subscriptions.remove(&sub_id);
    Ok(Value::Null)
}

fn runtime_get_terminal_fit_overrides(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    let rows: Vec<Value> = guard.fit_overrides.values().cloned().collect();
    Ok(Value::Array(rows))
}

fn runtime_get_terminal_drivers(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    let rows: Vec<Value> = guard
        .terminal_drivers
        .iter()
        .map(|(pty_id, driver)| json!({ "ptyId": pty_id, "driver": driver }))
        .collect();
    Ok(Value::Array(rows))
}

fn runtime_get_browser_drivers(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    let rows: Vec<Value> = guard
        .browser_drivers
        .iter()
        .map(|(page_id, driver)| json!({ "browserPageId": page_id, "driver": driver }))
        .collect();
    Ok(Value::Array(rows))
}

fn runtime_get_browser_remote_viewer_pages(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    let pages: Vec<Value> = guard
        .remote_viewer_pages
        .iter()
        .cloned()
        .map(Value::String)
        .collect();
    Ok(Value::Array(pages))
}

fn runtime_get_client_hosted_browser_rows(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
    Ok(Value::Array(guard.client_hosted_rows.clone()))
}

fn runtime_restore_terminal_fit(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let pty_id = params
        .as_ref()
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.get("ptyId").and_then(Value::as_str).map(str::to_string))
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("runtime.restoreTerminalFit requires ptyId")?;

    let restored = {
        let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
        restore_terminal_fit_inner(&mut guard, &pty_id)
    };
    if restored {
        let _ = ctx.window.emit(
            "host:runtime:terminal-fit-override-changed",
            json!({
                "ptyId": pty_id,
                "mode": "desktop-fit",
                "cols": 80,
                "rows": 24,
            }),
        );
    }
    Ok(json!({ "restored": restored }))
}

fn runtime_reclaim_browser_for_desktop(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let page_id = params
        .as_ref()
        .and_then(|v| {
            v.as_str().map(str::to_string).or_else(|| {
                v.get("browserPageId")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("runtime.reclaimBrowserForDesktop requires browserPageId")?;

    let reclaimed = {
        let mut guard = state().lock().map_err(|_| "runtime state lock poisoned")?;
        let had = guard.browser_drivers.contains_key(&page_id);
        let driver = json!({ "kind": "desktop" });
        guard.browser_drivers.insert(page_id.clone(), driver);
        had
    };
    if reclaimed {
        let _ = ctx.window.emit(
            "host:runtime:browser-driver-changed",
            json!({
                "browserPageId": page_id,
                "driver": { "kind": "desktop" },
            }),
        );
    }
    Ok(json!({ "reclaimed": reclaimed }))
}

pub const ROUTES: Routes = &[
    ("runtime.syncAgentStatus", runtime_sync_agent_status),
    ("runtime.syncWindowGraph", runtime_sync_window_graph),
    ("runtime.getStatus", runtime_get_status),
    ("runtime.call", runtime_call),
    ("runtime.subscribe", runtime_subscribe),
    ("runtime.unsubscribe", runtime_unsubscribe),
    (
        "runtime.getTerminalFitOverrides",
        runtime_get_terminal_fit_overrides,
    ),
    ("runtime.getTerminalDrivers", runtime_get_terminal_drivers),
    ("runtime.getBrowserDrivers", runtime_get_browser_drivers),
    (
        "runtime.getBrowserRemoteViewerPages",
        runtime_get_browser_remote_viewer_pages,
    ),
    (
        "runtime.getClientHostedBrowserRows",
        runtime_get_client_hosted_browser_rows,
    ),
    ("runtime.restoreTerminalFit", runtime_restore_terminal_fit),
    (
        "runtime.reclaimBrowserForDesktop",
        runtime_reclaim_browser_for_desktop,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_window_graph_increments_epoch_and_counts() {
        let mut st = LocalRuntimeState::default();
        let res = sync_window_graph_inner(
            &mut st,
            &json!({
                "rendererGeneration": "gen-1",
                "tabs": [{ "tabId": "t1" }, { "tabId": "t2" }],
                "leaves": [{ "leafId": "l1" }],
            }),
        )
        .unwrap();
        assert_eq!(res["rendererGraphEpoch"], 1);
        assert_eq!(res["graphStatus"], "ready");
        assert_eq!(res["liveTabCount"], 2);
        assert_eq!(res["liveLeafCount"], 1);
    }

    #[test]
    fn restore_terminal_fit_clears_once() {
        let mut st = LocalRuntimeState::default();
        st.fit_overrides.insert(
            "pty-1".to_string(),
            json!({ "ptyId": "pty-1", "mode": "mobile-fit", "cols": 60, "rows": 20 }),
        );
        assert!(restore_terminal_fit_inner(&mut st, "pty-1"));
        assert!(!restore_terminal_fit_inner(&mut st, "pty-1"));
    }

    #[test]
    fn local_rpc_dispatches_known_and_unknown_methods() {
        let st = LocalRuntimeState::default();
        let ok = dispatch_local_rpc(&st, "req-1", "runtime.status", None);
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["result"]["graphStatus"], "ready");

        let unknown = dispatch_local_rpc(&st, "req-2", "nope.method", None);
        assert_eq!(unknown["ok"], false);
        assert_eq!(unknown["error"]["code"], "method_not_found");
    }
}
