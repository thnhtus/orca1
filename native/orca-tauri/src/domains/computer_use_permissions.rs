use super::api::{Ctx, Routes};
use serde_json::{json, Value};

fn node_platform() -> &'static str {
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

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

fn permission_status(granted: bool, supported: bool) -> &'static str {
    if !supported {
        "unsupported"
    } else if granted {
        "granted"
    } else {
        "not-granted"
    }
}

fn build_status() -> Value {
    #[cfg(target_os = "macos")]
    let (accessibility, screenshots, supported) =
        unsafe { (AXIsProcessTrusted(), CGPreflightScreenCaptureAccess(), true) };
    #[cfg(not(target_os = "macos"))]
    let (accessibility, screenshots, supported) = (false, false, false);

    let unavailable = if supported {
        Value::Null
    } else {
        Value::String("unsupported".to_string())
    };
    json!({
        "platform": node_platform(),
        "helperAppPath": null,
        "helperUnavailableReason": unavailable,
        "permissions": [
            { "id": "accessibility", "status": permission_status(accessibility, supported) },
            { "id": "screenshots", "status": permission_status(screenshots, supported) },
        ],
    })
}

fn cu_perms_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(build_status())
}

fn cu_perms_open_setup(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let id = params
        .as_ref()
        .and_then(|v| v.get("id"))
        .and_then(Value::as_str);
    #[cfg(target_os = "macos")]
    let opened = {
        if id == Some("screenshots") {
            // Prompt macOS TCC dialog once; user still confirms in System Settings.
            unsafe {
                let _ = CGRequestScreenCaptureAccess();
            }
        }
        let url = match id {
            Some("screenshots") => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            _ => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        };
        std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .is_ok_and(|s| s.success())
    };
    #[cfg(not(target_os = "macos"))]
    let opened = false;

    let status_obj = build_status();
    Ok(json!({
        "platform": node_platform(),
        "helperAppPath": null,
        "permissionId": id,
        "openedSettings": opened,
        "launchedHelper": false,
        "permissions": status_obj["permissions"],
    }))
}

fn cu_perms_reset(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut base = build_status();
    if let Some(obj) = base.as_object_mut() {
        obj.insert("bundleId".into(), Value::String("com.stablyai.orca".into()));
    }
    Ok(base)
}

pub const ROUTES: Routes = &[
    ("computerUsePermissions.getStatus", cu_perms_get_status),
    ("computerUsePermissions.openSetup", cu_perms_open_setup),
    ("computerUsePermissions.reset", cu_perms_reset),
];
