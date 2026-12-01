mod storage;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostInfo {
    host: &'static str,
    version: &'static str,
    platform: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsSummary {
    #[serde(default)]
    total_agents_spawned: u64,
    // Why: the JSON on disk has always used `PRs`, while serde's camelCase is `Prs`.
    #[serde(default, rename = "totalPRsCreated")]
    total_prs_created: u64,
    #[serde(default)]
    total_agent_time_ms: u64,
    #[serde(default)]
    first_event_at: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsFile {
    #[serde(default)]
    aggregates: Option<StatsSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlatformInfo {
    platform: &'static str,
    os_release: String,
    arch: &'static str,
    shell: String,
    display_server: Option<&'static str>,
    window_material: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EchoRequest {
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EchoResponse {
    message: String,
    length: usize,
}

fn os_name() -> &'static str {
    // Why: Node reports `darwin`; renderer code branches on that exact string for macOS behavior.
    match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    }
}

#[tauri::command]
fn host_info() -> HostInfo {
    HostInfo {
        host: "tauri",
        version: env!("CARGO_PKG_VERSION"),
        platform: os_name(),
    }
}


fn resolve_platform() -> PlatformInfo {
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

#[tauri::command]
fn platform_get() -> PlatformInfo {
    resolve_platform()
}

#[tauri::command]
fn stats_get_summary(app: tauri::AppHandle) -> Result<StatsSummary, String> {
    let path = stats_file_path(&app)?;
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(empty_stats_summary());
        }
        Err(error) => return Err(format!("read stats {}: {error}", path.display())),
    };
    let file: StatsFile = serde_json::from_str(&contents)
        .map_err(|error| format!("parse stats {}: {error}", path.display()))?;
    Ok(file.aggregates.unwrap_or_else(empty_stats_summary))
}

fn stats_file_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(storage::user_data_dir(app)?.join("orca-stats.json"))
}

fn empty_stats_summary() -> StatsSummary {
    StatsSummary {
        total_agents_spawned: 0,
        total_prs_created: 0,
        total_agent_time_ms: 0,
        first_event_at: None,
    }
}

fn to_host_value<T: Serialize>(value: T) -> Result<serde_json::Value, String> {
    serde_json::to_value(value).map_err(|error| format!("serialize host response: {error}"))
}

/// Single entry point for the renderer host-API bridge. Unknown methods must fail loudly:
/// a silent default would turn a missing desktop feature into invented data.
#[tauri::command]
fn host_call(
    app: tauri::AppHandle,
    window: tauri::Window,
    method: String,
    params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    match method.as_str() {
        "platform.get" => to_host_value(platform_get()),
        "stats.getSummary" => to_host_value(stats_get_summary(app)?),
        "settings.get" => storage::read_profile_state_domain(&app, "settings"),
        "ui.get" => storage::read_profile_state_domain(&app, "ui"),
        "onboarding.get" => storage::read_onboarding_state(&app),
        "orcaProfiles.list" => storage::read_orca_profiles(&app),
        "orcaProfiles.authStatus" => storage::read_orca_profile_auth_status(&app),
        "keybindings.get" => to_host_value(storage::read_keybindings()),
        "keybindings.setDocument" => {
            let document = params
                .as_ref()
                .and_then(|params| params.get("document"))
                .ok_or_else(|| "keybindings.setDocument requires a document".to_string())?;
            storage::write_keybindings(document)?;
            // Electron broadcasts `keybindings:changed` to every window on write; a second window
            // would otherwise keep the shortcuts it loaded at startup.
            let read = storage::read_keybindings();
            let _ = window.emit("host:keybindings:changed", &read);
            to_host_value(read)
        }
        other => Err(format!("unknown host method: {other}")),
    }
}

#[tauri::command]
fn host_echo(window: tauri::Window, request: EchoRequest) -> Result<EchoResponse, String> {
    if request.message.len() > 8_192 {
        return Err("message too long".to_string());
    }
    let _ = window.emit("host:echo", &request.message);
    Ok(EchoResponse {
        length: request.message.len(),
        message: request.message,
    })
}

#[tauri::command]
fn host_smoke_report(status: String, detail: String) {
    println!("SMOKE {status} {detail}");
    std::process::exit(if status == "OK" { 0 } else { 1 });
}

/// `PlatformApi.get` is synchronous in the preload contract and Tauri has no sync IPC, so the
/// value is injected as an init script that runs before any renderer module.
fn init_script(app: &tauri::AppHandle) -> String {
    let platform = json_for_script(&resolve_platform());
    // `settings.getSync` seeds the popout store before first paint; Tauri has no sync IPC, so the
    // host reads the same row once at window creation and injects it like the platform value.
    let settings = match storage::read_profile_state_domain(app, "settings") {
        Ok(settings) => json_for_script(&settings),
        Err(error) => {
            eprintln!("INIT_SCRIPT settings unavailable: {error}");
            "null".to_string()
        }
    };
    format!(
        "Object.defineProperty(window, '__ORCA_TAURI_PLATFORM__', {{ configurable: false, enumerable: false, value: {platform} }});\
         Object.defineProperty(window, '__ORCA_TAURI_SETTINGS__', {{ configurable: false, enumerable: false, value: {settings} }});"
    )
}

// `</script>` inside an init script would end the tag; escaping `<` keeps the JSON inert.
fn json_for_script<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".to_string())
        .replace('<', "\\u003c")
}

/// Proves the real desktop entry (`index.html` → `src/renderer/src/main.tsx`) boots under Tauri
/// and that its own bootstrap installed the host bridge, without depending on the app shell.
const APP_SMOKE_SCRIPT: &str = r#"
(function () {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const fail = (error) => invoke('host_smoke_report', { status: 'FAIL', detail: String(error) });
  const startedAt = Date.now();
  const inspect = () => {
    const api = window.api;
    if (!api || typeof api.platform?.get !== 'function') {
      return Date.now() - startedAt > 30000
        ? 'window.api still missing after 30s; body=' + document.body.innerHTML.slice(0, 400)
        : null;
    }
    if (typeof api.stats?.getSummary !== 'function') {
      return 'window.api.stats.getSummary missing on the Orca entry';
    }
    api.stats.getSummary().then(
      (stats) =>
        invoke('host_smoke_report', {
          status: 'OK',
          detail: JSON.stringify({
            url: location.href,
            platform: api.platform.get(),
            stats,
            title: document.title,
            rootChildren: document.getElementById('root')?.children.length ?? -1
          })
        }),
      (error) => fail('stats.getSummary: ' + String(error))
    );
    return 'settled';
  };
  const tick = () => {
    const outcome = inspect();
    if (outcome === 'settled') {
      return;
    }
    if (outcome) {
      fail(outcome);
      return;
    }
    setTimeout(tick, 250);
  };
  tick();
})();
"#;

fn smoke_mode() -> Option<String> {
    std::env::var("ORCA_TAURI_SMOKE").ok()
}

fn run_smoke(window: tauri::WebviewWindow, script: &'static str) {
    let url = window.url().map(|u| u.to_string()).unwrap_or_default();
    println!("SMOKE_PAGE_LOADED url={url}");
    if let Err(error) = window.eval(script) {
        println!("SMOKE FAIL eval: {error}");
        std::process::exit(1);
    }
    std::thread::sleep(std::time::Duration::from_secs(45));
    println!("SMOKE FAIL timeout url={url}");
    std::process::exit(1);
}

fn create_main_window(app: &tauri::AppHandle) -> Result<tauri::WebviewWindow, String> {
    let page = match smoke_mode().as_deref() {
        Some("app") => "index.html",
        Some(_) => "tauri-smoke.html",
        None => "index.html",
    };
    WebviewWindowBuilder::new(app, "main", WebviewUrl::App(page.into()))
        .title("Orca")
        .inner_size(1440.0, 900.0)
        .min_inner_size(900.0, 600.0)
        .visible(false)
        .initialization_script(init_script(app))
        .build()
        .map_err(|error| format!("build main window: {error}"))
}

fn main() {
    let smoke = smoke_mode();
    let app = tauri::Builder::default()
        .on_page_load(move |webview, payload| {
            println!("PAGE_LOAD {:?} url={}", payload.event(), payload.url());
            if let Some(mode) = smoke.as_deref() {
                if payload.event() == tauri::webview::PageLoadEvent::Finished {
                // Only the real desktop entry needs an injected probe: bridge-smoke.html reports
                // through `window.api` itself, so injecting here too would race and obscure which
                // layer actually asserted.
                if mode == "app" {
                    if let Some(window) = webview.app_handle().get_webview_window(webview.label()) {
                        std::thread::spawn(move || run_smoke(window, APP_SMOKE_SCRIPT));
                    }
                }
            }
            }
        })
        .setup(|app| {
            create_main_window(app.handle())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            host_info,
            platform_get,
            stats_get_summary,
            host_call,
            host_echo,
            host_smoke_report
        ])
        .build(tauri::generate_context!())
        .expect("failed to build orca tauri host");

    app.run(|_app_handle, _event| {});
}
