mod cancellation;
mod daemon_client;
mod deep_links;
mod domains;
mod floating_workspace;
mod host_error;
mod host_log;
mod migration;
mod os_clipboard;
mod os_dialogs;
mod os_keychain;
mod os_shell;
mod popout_windows;
mod power_monitor;
mod pty_daemon_fallback;
mod rate_limit_providers;
mod storage;
mod system_tray;
mod updater_feed;

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InjectedE2EEnv {
    headless: bool,
    user_data_dir: Option<String>,
    terminal_parking_delay_ms: Option<f64>,
    terminal_retention_limit: Option<f64>,
}

fn read_e2e_env() -> InjectedE2EEnv {
    let parse_positive_num = |key: &str| -> Option<f64> {
        std::env::var(key)
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value != 0.0)
    };
    InjectedE2EEnv {
        headless: std::env::var("ORCA_E2E_HEADLESS").is_ok_and(|value| value == "1"),
        user_data_dir: std::env::var("ORCA_E2E_USER_DATA_DIR").ok(),
        terminal_parking_delay_ms: parse_positive_num("ORCA_E2E_TERMINAL_PARKING_DELAY_MS"),
        terminal_retention_limit: parse_positive_num("ORCA_E2E_TERMINAL_RETENTION_LIMIT"),
    }
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("non-string panic payload");
        let safe_payload = host_log::redact_secrets(payload);
        let entry = format!("ORCA_TAURI_PANIC location={location} message={safe_payload}\n");
        eprint!("{entry}");
        if let Some(log_dir) = storage::fallback_logs_dir() {
            let _ = std::fs::create_dir_all(&log_dir);
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_dir.join("tauri-panic.log"))
            {
                let _ = file.write_all(entry.as_bytes());
            }
        }
        previous(info);
    }));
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
async fn host_call(
    app: tauri::AppHandle,
    window: tauri::Window,
    method: String,
    params: Option<serde_json::Value>,
    request_id: Option<String>,
) -> Result<serde_json::Value, host_error::HostError> {
    let dispatched = tauri::async_runtime::spawn_blocking({
        let method = method.clone();
        move || {
            let token = cancellation::register(request_id.as_deref());
            cancellation::with_token(token.clone(), || {
                let ctx = domains::api::Ctx {
                    app: &app,
                    window: &window,
                    cancel: token,
                };
                domains::dispatch(&ctx, &method, params)
                    .unwrap_or_else(|| Err(format!("unknown host method: {method}")))
            })
        }
    })
    .await
    .map_err(|error| {
        host_error::new(
            host_error::UNKNOWN,
            format!("host_call worker join error: {error}"),
        )
    })?;

    dispatched.map_err(|message| host_error::classify(&message))
}

/// Aborts the `host_call` with this `requestId`; a handler that polls its token stops early.
#[tauri::command]
fn host_cancel(request_id: String) -> bool {
    cancellation::cancel(&request_id)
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

/// `PlatformApi.get`, `SettingsApi.getSync`, and `E2EApi.getConfig` are synchronous in the
/// preload contract and Tauri has no sync IPC, so they are injected before any renderer module.
pub(crate) fn init_script(app: &tauri::AppHandle) -> String {
    let platform = json_for_script(&domains::platform::resolve_platform());
    let settings = match storage::read_profile_state_domain(app, "settings") {
        Ok(settings) => json_for_script(&settings),
        Err(error) => {
            eprintln!("INIT_SCRIPT settings unavailable: {error}");
            "null".to_string()
        }
    };
    let e2e = json_for_script(&read_e2e_env());
    format!(
        "Object.defineProperty(window, '__ORCA_TAURI_PLATFORM__', {{ configurable: false, enumerable: false, value: {platform} }});\
         Object.defineProperty(window, '__ORCA_TAURI_SETTINGS__', {{ configurable: false, enumerable: false, value: {settings} }});\
         Object.defineProperty(window, '__ORCA_TAURI_E2E__', {{ configurable: false, enumerable: false, value: {e2e} }});"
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

pub(crate) fn is_background_launch() -> bool {
    smoke_mode().is_some()
        || std::env::var("ORCA_BACKGROUND_LAUNCH").is_ok_and(|value| value == "1")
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
    let visible = !is_background_launch();
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(page.into()))
        .title("Orca")
        .inner_size(1440.0, 900.0)
        .min_inner_size(900.0, 600.0)
        .visible(visible)
        .initialization_script(init_script(app))
        .build()
        .map_err(|error| format!("build main window: {error}"))?;

    // Track maximize and fullscreen transitions on resize so renderer controls stay synced.
    let last_maximized = Arc::new(AtomicBool::new(window.is_maximized().unwrap_or(false)));
    let last_fullscreen = Arc::new(AtomicBool::new(window.is_fullscreen().unwrap_or(false)));
    let event_window = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(focused) => {
            let _ = event_window.emit("host:ui:windowActiveChanged", *focused);
        }
        WindowEvent::Resized(_) => {
            if let Ok(maximized) = event_window.is_maximized() {
                if last_maximized.swap(maximized, Ordering::Relaxed) != maximized {
                    let _ = event_window.emit("host:ui:maximizeChanged", maximized);
                }
            }
            if let Ok(fullscreen) = event_window.is_fullscreen() {
                if last_fullscreen.swap(fullscreen, Ordering::Relaxed) != fullscreen {
                    let _ = event_window.emit("host:ui:fullscreenChanged", fullscreen);
                }
            }
        }
        WindowEvent::CloseRequested { api, .. } if !domains::ui::take_allow_window_close() => {
            api.prevent_close();
            let _ = event_window.emit(
                "host:ui:windowCloseRequested",
                serde_json::json!({ "isQuitting": false }),
            );
        }
        _ => {}
    });

    Ok(window)
}

fn install_app_menu(app: &tauri::AppHandle) {
    use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};

    let Ok(app_menu) = (|| -> tauri::Result<_> {
        let app_sub = SubmenuBuilder::new(app, "Orca")
            .item(
                &MenuItemBuilder::with_id("orca.openSettings", "Settings...")
                    .accelerator("CmdOrCtrl+,")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.quitAndStopAllSessions", "Quit Completely")
                    .accelerator("CmdOrCtrl+Shift+Q")
                    .build(app)?,
            )
            .separator()
            .item(&PredefinedMenuItem::quit(app, None)?)
            .build()?;

        let file_sub = SubmenuBuilder::new(app, "File")
            .item(
                &MenuItemBuilder::with_id("orca.openNewWorkspace", "New Workspace")
                    .accelerator("CmdOrCtrl+N")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.openQuickOpen", "Quick Open")
                    .accelerator("CmdOrCtrl+P")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.closeActiveTab", "Close Tab")
                    .accelerator("CmdOrCtrl+W")
                    .build(app)?,
            )
            .build()?;

        let edit_sub = SubmenuBuilder::new(app, "Edit")
            .item(&PredefinedMenuItem::undo(app, None)?)
            .item(&PredefinedMenuItem::redo(app, None)?)
            .separator()
            .item(&PredefinedMenuItem::cut(app, None)?)
            .item(&PredefinedMenuItem::copy(app, None)?)
            .item(&PredefinedMenuItem::paste(app, None)?)
            .item(&PredefinedMenuItem::select_all(app, None)?)
            .build()?;

        let view_sub = SubmenuBuilder::new(app, "View")
            .item(
                &MenuItemBuilder::with_id("orca.toggleLeftSidebar", "Toggle Left Sidebar")
                    .accelerator("CmdOrCtrl+B")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.toggleRightSidebar", "Toggle Right Sidebar")
                    .accelerator("CmdOrCtrl+Shift+B")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id(
                    "orca.toggleFloatingTerminal",
                    "Toggle Floating Terminal",
                )
                .build(app)?,
            )
            .separator()
            .item(
                &MenuItemBuilder::with_id("orca.openWorkspaceBoard", "Workspace Board")
                    .build(app)?,
            )
            .item(&MenuItemBuilder::with_id("orca.openTasks", "Tasks").build(app)?)
            .item(
                &MenuItemBuilder::with_id("orca.toggleAgentDashboard", "Agent Dashboard")
                    .build(app)?,
            )
            .separator()
            .item(
                &MenuItemBuilder::with_id("orca.terminalZoomIn", "Zoom In")
                    .accelerator("CmdOrCtrl+=")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.terminalZoomOut", "Zoom Out")
                    .accelerator("CmdOrCtrl+-")
                    .build(app)?,
            )
            .item(
                &MenuItemBuilder::with_id("orca.terminalZoomReset", "Reset Zoom")
                    .accelerator("CmdOrCtrl+0")
                    .build(app)?,
            )
            .build()?;

        let window_sub = SubmenuBuilder::new(app, "Window")
            .item(&PredefinedMenuItem::minimize(app, None)?)
            .item(&PredefinedMenuItem::fullscreen(app, None)?)
            .item(&PredefinedMenuItem::close_window(app, None)?)
            .build()?;

        MenuBuilder::new(app)
            .items(&[&app_sub, &file_sub, &edit_sub, &view_sub, &window_sub])
            .build()
    })() else {
        return;
    };

    let _ = app.set_menu(app_menu);
    app.on_menu_event(|app_handle, event| {
        let Some(window) = app_handle.get_webview_window("main") else {
            return;
        };
        match event.id().as_ref() {
            "orca.openSettings" => {
                domains::ui::enqueue_pending_open_settings();
                let _ = window.emit("host:ui:openSettings", serde_json::Value::Null);
            }
            "orca.quitAndStopAllSessions" => {
                domains::ui::enqueue_pending_quit_and_stop_all_sessions();
                let _ = window.emit("host:ui:quitAndStopAllSessions", serde_json::Value::Null);
            }
            "orca.openNewWorkspace" => {
                let _ = window.emit("host:ui:openNewWorkspace", serde_json::Value::Null);
            }
            "orca.openQuickOpen" => {
                let _ = window.emit("host:ui:openQuickOpen", serde_json::Value::Null);
            }
            "orca.closeActiveTab" => {
                let _ = window.emit(
                    "host:ui:closeActiveTab",
                    serde_json::json!({ "sourceId": "app-menu" }),
                );
            }
            "orca.toggleLeftSidebar" => {
                let _ = window.emit("host:ui:toggleLeftSidebar", serde_json::Value::Null);
            }
            "orca.toggleRightSidebar" => {
                let _ = window.emit("host:ui:toggleRightSidebar", serde_json::Value::Null);
            }
            "orca.toggleFloatingTerminal" => {
                let _ = window.emit("host:ui:toggleFloatingTerminal", serde_json::Value::Null);
            }
            "orca.openWorkspaceBoard" => {
                let _ = window.emit("host:ui:openWorkspaceBoard", serde_json::Value::Null);
            }
            "orca.openTasks" => {
                let _ = window.emit("host:ui:openTasks", serde_json::Value::Null);
            }
            "orca.toggleAgentDashboard" => {
                let _ = window.emit("host:ui:toggleAgentDashboard", serde_json::Value::Null);
            }
            "orca.terminalZoomIn" => {
                let _ = window.emit("host:ui:terminalZoom", "in");
            }
            "orca.terminalZoomOut" => {
                let _ = window.emit("host:ui:terminalZoom", "out");
            }
            "orca.terminalZoomReset" => {
                let _ = window.emit("host:ui:terminalZoom", "reset");
            }
            _ => {}
        }
    });
}

fn main() {
    install_panic_hook();
    let smoke = smoke_mode();
    let user_data = storage::fallback_logs_dir()
        .and_then(|logs| logs.parent().map(std::path::Path::to_path_buf));
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let _instance_guard = match host_log::SingleInstanceGuard::acquire_for_app() {
        Ok(guard) => guard,
        Err(err) => {
            host_log::log_event("warn", "single_instance_blocked", &err);
            eprintln!("ORCA_TAURI_SINGLE_INSTANCE {err}");
            // A second launch hands its orca:// link, plugin link or Open With paths to the
            // running host, which owns the windows, instead of dropping them.
            if let Some(dir) = user_data.as_deref() {
                if !argv.is_empty() {
                    deep_links::forward_to_running_instance(dir, &argv);
                }
            }
            return;
        }
    };
    if let Some(dir) = user_data.as_deref() {
        if let Ok(addr) = deep_links::spawn_instance_listener(deep_links::deliver) {
            let _ = deep_links::publish_instance_addr(dir, &addr);
        }
        deep_links::deliver(&argv);
    }
    host_log::log_event("info", "startup", &format!("smoke={smoke:?}"));
    let app = tauri::Builder::default()
        .register_uri_scheme_protocol("orca-plugin", domains::plugins::handle_plugin_protocol)
        .on_page_load(move |webview, payload| {
            println!("PAGE_LOAD {:?} url={}", payload.event(), payload.url());
            if let Some(mode) = smoke.as_deref() {
                if payload.event() == tauri::webview::PageLoadEvent::Finished && mode == "app" {
                    if let Some(window) = webview.app_handle().get_webview_window(webview.label()) {
                        std::thread::spawn(move || run_smoke(window, APP_SMOKE_SCRIPT));
                    }
                }
            }
        })
        .setup(|app| {
            match migration::run_startup_migration(app.handle()) {
                Ok(report) => {
                    host_log::log_event(
                        "info",
                        "migration",
                        &format!(
                            "upgraded={} already={} checked={}",
                            report.upgraded_from_electron,
                            report.already_migrated,
                            report.checked_profiles.len()
                        ),
                    );
                    migration::notify_reconnect_required(&report.sealed_electron_sessions);
                }
                Err(failure) => {
                    host_log::log_event("error", "migration_failed", &failure.message);
                    migration::notify_migration_failure(&failure);
                }
            }
            install_app_menu(app.handle());
            domains::app_icon::apply_saved_custom_icon(app.handle());
            create_main_window(app.handle())?;
            system_tray::install(app.handle());
            power_monitor::spawn(app.handle().clone());
            // Defer TCC log watching past first paint so startup is not on its critical path.
            let notice_app = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(10));
                domains::macos_tcc_prompts::start_notice_watch(notice_app);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            host_info,
            host_call,
            host_cancel,
            host_echo,
            host_smoke_report
        ])
        .build(tauri::generate_context!())
        .expect("failed to build orca tauri host");

    app.run(|_app_handle, event| match event {
        tauri::RunEvent::ExitRequested { .. } => {
            host_log::log_event("info", "lifecycle", "exit_requested");
            eprintln!("ORCA_TAURI_LIFECYCLE exit_requested");
        }
        tauri::RunEvent::Exit => {
            // Warm reattach: the daemon keeps sessions, so a relaunch finds its terminals.
            // A dev parent (dev.mjs) owns the daemon it started and takes it down with itself.
            let kill_sessions =
                std::env::var("ORCA_TAURI_DEV_PARENT_SHUTDOWN").is_ok_and(|v| v == "1");
            domains::pty::shutdown_host_connections(kill_sessions);
            storage::clear_profile_writer_locks();
            if let Some(dir) = storage::fallback_logs_dir()
                .and_then(|logs| logs.parent().map(std::path::Path::to_path_buf))
            {
                deep_links::clear_instance_addr(&dir);
            }
            host_log::log_event("info", "lifecycle", "exit_cleanup_done");
        }
        _ => {}
    });
}
