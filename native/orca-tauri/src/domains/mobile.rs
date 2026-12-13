use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

fn pending_unpaired_auth_failure() -> &'static AtomicBool {
    static PENDING: AtomicBool = AtomicBool::new(false);
    &PENDING
}

fn mobile_list_network_interfaces(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut interfaces: Vec<Value> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = Command::new("/sbin/ifconfig").output() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut cur_iface = String::new();
            for line in text.lines() {
                if !line.starts_with('\t') && !line.starts_with(' ') {
                    if let Some((name, _)) = line.split_once(':') {
                        cur_iface = name.trim().to_string();
                    }
                } else if let Some(rest) = line.trim().strip_prefix("inet ") {
                    let ip = rest.split_whitespace().next().unwrap_or("");
                    if !ip.is_empty() && ip != "127.0.0.1" && !cur_iface.is_empty() {
                        interfaces.push(json!({ "name": cur_iface, "address": ip }));
                    }
                }
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(out) = Command::new("ip").args(["-4", "-o", "addr", "show"]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 4 {
                    let name = parts[1];
                    let addr = parts[3].split('/').next().unwrap_or("");
                    if !addr.is_empty() && addr != "127.0.0.1" {
                        interfaces.push(json!({ "name": name, "address": addr }));
                    }
                }
            }
        }
    }
    Ok(json!({ "interfaces": interfaces }))
}

fn mobile_get_pairing_qr(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "available": false,
        "reason": "mobile_server_not_started",
        "guidance": "Enable Mobile Companion Server in Settings to pair a phone.",
    }))
}

fn mobile_get_windows_firewall_status(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if !cfg!(windows) {
        return Ok(json!({ "supported": false }));
    }
    Ok(json!({
        "supported": true,
        "port": 0,
        "ruleAllowed": false,
        "blockingRuleDetected": false,
        "privateFirewallEnabled": true,
        "networkCategory": "unknown",
        "inspectionAvailable": false,
    }))
}

fn mobile_repair_windows_firewall(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({ "ok": false, "reason": "unsupported" }))
}

fn mobile_open_windows_network_settings(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    if !cfg!(windows) {
        return Ok(Value::Bool(false));
    }
    let ok = Command::new("cmd")
        .args(["/C", "start", "ms-settings:network-status"])
        .spawn()
        .is_ok();
    Ok(Value::Bool(ok))
}

fn mobile_get_runtime_pairing_url(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "available": false,
        "reason": "network_exposure_failed",
        "guidance": "Start the local runtime server to expose a mobile pairing endpoint.",
    }))
}

fn mobile_list_devices(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let devices = catalog::read_rows(ctx.app, "mobileDevices").unwrap_or_default();
    Ok(json!({ "devices": devices }))
}

fn mobile_revoke_device(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let device_id = params
        .as_ref()
        .and_then(|p| p.get("deviceId"))
        .and_then(Value::as_str)
        .ok_or("deviceId is required")?;
    let mut devices = catalog::read_rows(ctx.app, "mobileDevices").unwrap_or_default();
    let before = devices.len();
    devices.retain(|d| d.get("deviceId").and_then(Value::as_str) != Some(device_id));
    let revoked = devices.len() < before;
    if revoked {
        storage::write_profile_state_domain(ctx.app, "mobileDevices", &Value::Array(devices), None)?;
        let _ = ctx.window.emit("host:mobile:devicesChanged", ());
    }
    Ok(json!({ "revoked": revoked }))
}

fn mobile_list_runtime_access_grants(
    ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    let grants = catalog::read_rows(ctx.app, "runtimeAccessGrants").unwrap_or_default();
    Ok(json!({ "grants": grants }))
}

fn mobile_revoke_runtime_access(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let device_id = params
        .as_ref()
        .and_then(|p| p.get("deviceId"))
        .and_then(Value::as_str)
        .ok_or("deviceId is required")?;
    let mut grants = catalog::read_rows(ctx.app, "runtimeAccessGrants").unwrap_or_default();
    let before = grants.len();
    grants.retain(|g| g.get("deviceId").and_then(Value::as_str) != Some(device_id));
    let revoked = grants.len() < before;
    if revoked {
        storage::write_profile_state_domain(
            ctx.app,
            "runtimeAccessGrants",
            &Value::Array(grants),
            None,
        )?;
        let _ = ctx.window.emit("host:mobile:devicesChanged", ());
    }
    Ok(json!({ "revoked": revoked }))
}

fn mobile_get_relay_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "offline" }))
}

fn mobile_consume_pending_unpaired_device_auth_failure(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Bool(
        pending_unpaired_auth_failure().swap(false, Ordering::SeqCst),
    ))
}

pub const ROUTES: Routes = &[
    (
        "mobile.listNetworkInterfaces",
        mobile_list_network_interfaces,
    ),
    ("mobile.getPairingQR", mobile_get_pairing_qr),
    (
        "mobile.getWindowsFirewallStatus",
        mobile_get_windows_firewall_status,
    ),
    ("mobile.repairWindowsFirewall", mobile_repair_windows_firewall),
    (
        "mobile.openWindowsNetworkSettings",
        mobile_open_windows_network_settings,
    ),
    (
        "mobile.getRuntimePairingUrl",
        mobile_get_runtime_pairing_url,
    ),
    ("mobile.listDevices", mobile_list_devices),
    ("mobile.revokeDevice", mobile_revoke_device),
    (
        "mobile.listRuntimeAccessGrants",
        mobile_list_runtime_access_grants,
    ),
    ("mobile.revokeRuntimeAccess", mobile_revoke_runtime_access),
    ("mobile.getRelayStatus", mobile_get_relay_status),
    (
        "mobile.consumePendingUnpairedDeviceAuthFailure",
        mobile_consume_pending_unpaired_device_auth_failure,
    ),
];
