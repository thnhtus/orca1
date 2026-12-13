use super::api::{to_host_value, Ctx, Routes};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub platform: &'static str,
    pub os_release: String,
    pub arch: &'static str,
    pub shell: String,
    pub display_server: Option<&'static str>,
    pub window_material: &'static str,
}

fn os_name() -> &'static str {
    // Why: Node reports `darwin`; renderer code branches on that exact string for macOS behavior.
    match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    }
}

pub fn resolve_platform() -> PlatformInfo {
    PlatformInfo {
        platform: os_name(),
        os_release: String::new(),
        arch: std::env::consts::ARCH,
        shell: std::env::var("SHELL")
            .or_else(|_| std::env::var("ComSpec"))
            .unwrap_or_default(),
        display_server: if cfg!(target_os = "linux") {
            let in_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
                || std::env::var("XDG_SESSION_TYPE")
                    .is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
                || std::env::var("ELECTRON_OZONE_PLATFORM_HINT")
                    .is_ok_and(|value| value.eq_ignore_ascii_case("wayland"));
            if in_wayland {
                Some("wayland")
            } else if std::env::var_os("DISPLAY").is_some() {
                Some("x11")
            } else {
                None
            }
        } else {
            None
        },
        window_material: "off",
    }
}

fn platform_get(_ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    to_host_value(resolve_platform())
}

pub const ROUTES: Routes = &[("platform.get", platform_get)];
