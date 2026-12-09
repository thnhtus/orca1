use super::api::{Ctx, Routes};
use serde_json::{json, Value};
#[cfg(target_os = "macos")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
const COMPUTER_USE_BUNDLE_ID: &str = "com.stablyai.orca.computer-use";
#[cfg(target_os = "macos")]
const TCC_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(target_os = "macos")]
const HELPER_APP_NAME: &str = "Orca Computer Use.app";
#[cfg(target_os = "macos")]
const HELPER_UNREACHABLE: &str = "Orca Computer Use.app was not found";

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

#[cfg(target_os = "macos")]
fn helper_app_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(override_path) = std::env::var("ORCA_COMPUTER_MACOS_HELPER_APP_PATH") {
        candidates.push(PathBuf::from(override_path));
    }
    if let Ok(exe) = std::env::current_exe() {
        // <App>.app/Contents/MacOS/orca-tauri → <App>.app/Contents/Resources
        if let Some(contents) = exe.parent().and_then(Path::parent) {
            candidates.push(contents.join("Resources").join(HELPER_APP_NAME));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(
            cwd.join("native/computer-use-macos/.build/release")
                .join(HELPER_APP_NAME),
        );
    }
    candidates
}

#[cfg(target_os = "macos")]
fn resolve_helper_app_path() -> Option<PathBuf> {
    helper_app_candidates()
        .into_iter()
        .find(|candidate| candidate.is_dir())
}

/// Runs a command with a hard timeout so a wedged TCC prompt cannot pin the host.
#[cfg(target_os = "macos")]
fn run_with_timeout(program: &str, args: &[&str]) -> Option<std::process::Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + TCC_COMMAND_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// PlistBuddy handles both binary and XML Info.plist encodings.
#[cfg(target_os = "macos")]
fn read_bundle_id(helper_app: &Path) -> Option<String> {
    let plist = helper_app.join("Contents/Info.plist");
    let plist_arg = plist.to_string_lossy().into_owned();
    let output = run_with_timeout(
        "/usr/libexec/PlistBuddy",
        &["-c", "Print :CFBundleIdentifier", &plist_arg],
    )?;
    if !output.status.success() {
        return None;
    }
    let parsed = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!parsed.is_empty()).then_some(parsed)
}

/// TCC grants survive uninstall, so reset the helper's stable bundle identity.
#[cfg(target_os = "macos")]
fn reset_tcc_permissions(bundle_id: &str) -> Vec<(&'static str, bool)> {
    ["Accessibility", "ScreenCapture"]
        .into_iter()
        .map(|service| {
            let ok = run_with_timeout("/usr/bin/tccutil", &["reset", service, bundle_id])
                .is_some_and(|output| output.status.success());
            (service, ok)
        })
        .collect()
}

/// Replacement helpers are killed so a stale grant cannot keep answering probes.
#[cfg(target_os = "macos")]
fn kill_permission_helpers() {
    for pattern in [
        "orca-computer-use-macos[[:space:]]+--permission([[:space:]]|$)",
        "orca-computer-use-macos[[:space:]]+--permissions([[:space:]]|$)",
    ] {
        let _ = run_with_timeout("/usr/bin/pkill", &["-f", pattern]);
    }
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

    let (helper_app_path, helper_unavailable_reason) = helper_metadata(supported);
    json!({
        "platform": node_platform(),
        "helperAppPath": helper_app_path,
        "helperUnavailableReason": helper_unavailable_reason,
        "permissions": [
            { "id": "accessibility", "status": permission_status(accessibility, supported) },
            { "id": "screenshots", "status": permission_status(screenshots, supported) },
        ],
    })
}

/// Off macOS the helper is not a permission backend at all; on macOS report whether it is installed.
fn helper_metadata(_supported: bool) -> (Value, Value) {
    #[cfg(target_os = "macos")]
    {
        match resolve_helper_app_path() {
            Some(path) => (Value::String(path.to_string_lossy().into_owned()), Value::Null),
            None => (Value::Null, Value::String(HELPER_UNREACHABLE.to_string())),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        (Value::Null, Value::String("unsupported".to_string()))
    }
}

fn cu_perms_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(build_status())
}

/// Relaunch so a repeated click always brings the helper back to the front.
#[cfg(target_os = "macos")]
fn launch_helper(helper_app: &Path, permission_id: Option<&str>, locale: Option<&str>) -> bool {
    kill_permission_helpers();
    let mut args: Vec<String> = vec![
        "-n".to_string(),
        helper_app.to_string_lossy().into_owned(),
        "--args".to_string(),
    ];
    match permission_id {
        Some(id) => {
            args.push("--permission".to_string());
            args.push(id.to_string());
        }
        None => args.push("--permissions".to_string()),
    }
    if let Some(locale) = locale {
        // The helper renders permission copy in the app's UI language.
        args.push("--locale".to_string());
        args.push(locale.to_string());
    }
    Command::new("/usr/bin/open")
        .args(args)
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "macos")]
fn open_system_settings_pane(id: Option<&str>) -> bool {
    let url = match id {
        Some("screenshots") => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        }
        _ => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    };
    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .is_ok_and(|status| status.success())
}

fn requested_permission_id(params: Option<&Value>) -> Result<Option<String>, String> {
    let Some(id) = params.and_then(|value| value.get("id")).and_then(Value::as_str) else {
        return Ok(None);
    };
    match id {
        "accessibility" | "screenshots" => Ok(Some(id.to_string())),
        other => Err(format!("unknown permission id: {other}")),
    }
}

fn cu_perms_open_setup(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let permission_id = requested_permission_id(params.as_ref())?;
    let locale = params
        .as_ref()
        .and_then(|value| value.get("locale"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let (helper_app_path, launched_helper, opened_settings) = {
        #[cfg(target_os = "macos")]
        {
            if permission_id.as_deref() == Some("screenshots") {
                // Prompt macOS TCC dialog once; the user still confirms in System Settings.
                unsafe {
                    let _ = CGRequestScreenCaptureAccess();
                }
            }
            match resolve_helper_app_path() {
                Some(helper_app) => {
                    let launched = launch_helper(
                        &helper_app,
                        permission_id.as_deref(),
                        locale.as_deref(),
                    );
                    let opened = if launched {
                        false
                    } else {
                        open_system_settings_pane(permission_id.as_deref())
                    };
                    (
                        Value::String(helper_app.to_string_lossy().into_owned()),
                        launched,
                        opened,
                    )
                }
                // No helper bundle: fall back to the Settings pane so setup stays actionable.
                None => (
                    Value::Null,
                    false,
                    open_system_settings_pane(permission_id.as_deref()),
                ),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&permission_id, &locale);
            (Value::Null, false, false)
        }
    };

    let status_obj = build_status();
    Ok(json!({
        "platform": node_platform(),
        "helperAppPath": helper_app_path,
        "permissionId": permission_id,
        "openedSettings": opened_settings,
        "launchedHelper": launched_helper,
        "permissions": status_obj["permissions"],
    }))
}

fn cu_perms_reset(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "macos")]
    let bundle_id = {
        // Without the bundle there is no TCC identity to reset; refuse rather than mint a stray entry.
        let Some(helper_app) = resolve_helper_app_path() else {
            return Err(HELPER_UNREACHABLE.to_string());
        };
        kill_permission_helpers();
        let bundle_id = read_bundle_id(&helper_app)
            .unwrap_or_else(|| COMPUTER_USE_BUNDLE_ID.to_string());
        let outcomes = reset_tcc_permissions(&bundle_id);
        if let Some((service, false)) = outcomes.iter().find(|(_, ok)| !ok) {
            return Err(format!("Could not reset {service} for {bundle_id}"));
        }
        Some(bundle_id)
    };
    #[cfg(not(target_os = "macos"))]
    let bundle_id: Option<String> = None;

    let mut base = build_status();
    if let Some(obj) = base.as_object_mut() {
        obj.insert(
            "bundleId".into(),
            bundle_id.map_or(Value::Null, Value::String),
        );
    }
    Ok(base)
}

pub const ROUTES: Routes = &[
    ("computerUsePermissions.getStatus", cu_perms_get_status),
    ("computerUsePermissions.openSetup", cu_perms_open_setup),
    ("computerUsePermissions.reset", cu_perms_reset),
];
