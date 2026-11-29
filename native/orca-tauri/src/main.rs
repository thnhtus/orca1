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

#[tauri::command]
fn host_info() -> HostInfo {
    HostInfo {
        host: "tauri",
        version: env!("CARGO_PKG_VERSION"),
        platform: std::env::consts::OS,
    }
}

fn resolve_platform() -> PlatformInfo {
    PlatformInfo {
        platform: std::env::consts::OS,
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
    Ok(user_data_dir(app)?.join("orca-stats.json"))
}

/// Electron resolved userData to `<appData>/orca`; the host must read the same files or the
/// migration silently loses existing stats, settings and session state.
fn user_data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("ORCA_USER_DATA_PATH") {
        return Ok(PathBuf::from(path));
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home).join("Library/Application Support/orca"));
        }
    }
    app.path()
        .app_data_dir()
        .map_err(|error| format!("resolve app data directory: {error}"))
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
    method: String,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    match method.as_str() {
        "platform.get" => to_host_value(platform_get()),
        "stats.getSummary" => to_host_value(stats_get_summary(app)?),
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
fn platform_init_script() -> String {
    let json = serde_json::to_string(&resolve_platform())
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c");
    format!(
        "Object.defineProperty(window, '__ORCA_TAURI_PLATFORM__', {{ configurable: false, enumerable: false, value: {json} }});"
    )
}

const SMOKE_SCRIPT: &str = r#"
(function () {
  const invoke = window.__TAURI_INTERNALS__.invoke;
  const call = (method, params) => invoke('host_call', { method, params });
  const fail = (error) => invoke('host_smoke_report', { status: 'FAIL', detail: String(error) });
  Promise.all([
    invoke('host_info'),
    invoke('host_echo', { request: { message: 'smoke' } }),
    call('platform.get'),
    call('stats.getSummary'),
    call('host.missingMethod').then(
      (value) => {
        throw new Error('unknown method resolved: ' + JSON.stringify(value));
      },
      (error) => String(error)
    )
  ])
    .then(([info, echo, platform, stats, unknownError]) => {
      if (info.host !== 'tauri') {
        throw new Error('host_info: ' + JSON.stringify(info));
      }
      if (echo.length !== 5) {
        throw new Error('host_echo: ' + JSON.stringify(echo));
      }
      if (platform.platform !== 'macos' || platform.windowMaterial !== 'off') {
        throw new Error('platform.get: ' + JSON.stringify(platform));
      }
      if (typeof stats.totalAgentsSpawned !== 'number') {
        throw new Error('stats.getSummary: ' + JSON.stringify(stats));
      }
      if (!unknownError.includes('unknown host method')) {
        throw new Error('unknown method error: ' + unknownError);
      }
      const injected = window.__ORCA_TAURI_PLATFORM__;
      if (!injected || injected.platform !== platform.platform) {
        throw new Error('platform init script: ' + JSON.stringify(injected));
      }
      return invoke('host_smoke_report', {
        status: 'OK',
        detail: JSON.stringify({ url: location.href, info, platform, stats })
      });
    })
    .catch(fail);
})();
"#;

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
        .initialization_script(platform_init_script())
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
                    let script: &'static str = if mode == "app" { APP_SMOKE_SCRIPT } else { SMOKE_SCRIPT };
                    if let Some(window) = webview.app_handle().get_webview_window(webview.label()) {
                        std::thread::spawn(move || run_smoke(window, script));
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
