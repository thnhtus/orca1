mod domains;
mod storage;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HostInfo {
    host: &'static str,
    version: &'static str,
    platform: &'static str,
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
        platform: domains::platform::resolve_platform().platform,
    }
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
    let ctx = domains::api::Ctx {
        app: &app,
        window: &window,
    };
    domains::dispatch(&ctx, &method, params)
        .unwrap_or_else(|| Err(format!("unknown host method: {method}")))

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
    let platform = json_for_script(&domains::platform::resolve_platform());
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
            host_call,
            host_echo,
            host_smoke_report
        ])
        .build(tauri::generate_context!())
        .expect("failed to build orca tauri host");

    app.run(|_app_handle, _event| {});
}
