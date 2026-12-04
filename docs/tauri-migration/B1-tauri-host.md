# B1 — Dựng Tauri host tối thiểu (ĐANG LÀM — ~65%, macOS packaged OK)

Mục tiêu: tạo host Tauri + Rust (`native/orca-tauri/`) chạy ổn định renderer hiện tại trên macOS, Windows, Linux với lifecycle đầy đủ, logging/crash capture, capability deny-by-default và không có Electron fallback.

## Danh sách task chi tiết

### B1.1 — Khung crate Tauri & cửa vào `host_call` (DONE)

- [x] Tạo `native/orca-tauri/` (đặt trong `native/` vì `check-root-directory-entries` chặn thư mục mới ở root): `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `build.rs`, `icons/`.
- [x] Cấu hình Vite build renderer cho Tauri: `config/vite.tauri.config.ts` → `out/tauri` (entry desktop thật `src/renderer/index.html`).
- [x] Một cửa vào IPC duy nhất `host_call { method, params }` + auto-dispatch sinh từ `build.rs` quét `src/domains/*.rs`; method lạ trả lỗi `unknown host method: <name>` (fail-fast, không trả default).
- [x] Init script nhét giá trị sync (`window.__ORCA_TAURI_PLATFORM__`, `window.__ORCA_TAURI_SETTINGS__`) trước khi renderer chạy.
- [x] Kênh event renderer ← host qua `plugin:event|listen` / `unlisten` (`src/renderer/src/tauri-host/host-events.ts`).
- [x] Capability deny-by-default tại `native/orca-tauri/capabilities/main-window.json` (chỉ cấp `core:event:allow-listen`, `core:event:allow-unlisten`).

### B1.2 — Dev mode cục bộ & hot reload cho renderer (ĐANG LÀM)

- [x] Gán port dev server riêng cho Orca Tauri (`5291`, override qua `ORCA_TAURI_DEV_PORT`) trong `config/vite.tauri.config.ts` và `native/orca-tauri/tauri.conf.json`.
- [x] Hỗ trợ lệnh `dev:tauri` khởi chạy đồng thời Vite HMR và `cargo run` host (`native/orca-tauri/scripts/dev.mjs`, set `ORCA_TAURI_DEV_PARENT_SHUTDOWN=1`).
- [x] Cập nhật `native/orca-tauri/scripts/smoke.mjs` hỗ trợ `.exe` trên Windows, cờ `--app` và luôn đặt `ORCA_BACKGROUND_LAUNCH=1`.

### B1.3 — App lifecycle, logging, panic/crash capture & graceful shutdown (ĐANG LÀM)

- [x] Thiết lập structured logging JSONL (`native/orca-tauri/src/host_log.rs`): rotate 5 MB, `redact_secrets` lọc `ghp_`/`github_pat_`/`glpat-`/`sk-`/`xoxb_`/`xoxp_`, key JSON `deviceToken`/`apiKey`/`password`/`accessToken`/`refreshToken`, `Bearer <token>`.
- [x] Bắt panic Rust (`std::panic::set_hook`) ghi vào `<userData>/logs/tauri-panic.log` + stderr; phân giải `userData` đồng nhất Electron trên macOS, Windows và Linux trong `storage.rs`.
- [x] Xử lý single-instance lock (PID lockfile `orca-tauri.lock`, reclaim PID chết) và flush/cleanup PTY khi shutdown: `RunEvent::Exit` → `domains::pty::shutdown_host_connections(kill_sessions)` xoá buffer/state rồi `daemon_client::disconnect_paired_client()`. Mặc định giữ session trong daemon để relaunch reattach warm; dev parent (`ORCA_TAURI_DEV_PARENT_SHUTDOWN=1`) mới kill session.
- [x] Đảm bảo `ORCA_BACKGROUND_LAUNCH=1` luôn giữ window ẩn (`visible: false`, không lấy focus).

### B1.4 — Kiểm chứng Windows & Linux build/runtime (TODO)

- [ ] Build & chạy smoke test trên **Windows** (WebView2 runtime, đường dẫn `%APPDATA%\orca`, `sqlite` path encoding, console subsystem không hiện cửa sổ cmd).
- [ ] Build & chạy smoke test trên **Linux** (WebKitGTK 4.1, Wayland/X11, `$XDG_CONFIG_HOME/orca`, `libayatana-appindicator` nếu dùng tray).
- [ ] Ghi danh sách blocker nền tảng (nếu có) và quyết định Tauri plugins cần thêm (mỗi plugin phải ghi rõ lý do + quyền capability cấp thêm).

## Bằng chứng đã có (macOS)

- **Host & bridge smoke (`ORCA_TAURI_SMOKE=1`):** `host_info`, `host_echo`, event round-trip `host:echo`, `host_call` cho các namespace đã migrate, và verify reject `HostMethodNotMigratedError`.
- **App desktop thật (`ORCA_TAURI_SMOKE=app`, packaged/release):**
  ```bash
  pnpm exec vite build --config config/vite.tauri.config.ts
  TAURI_CONFIG='{"build":{"devUrl":null}}' cargo build --release --manifest-path native/orca-tauri/Cargo.toml
  ORCA_TAURI_SMOKE=app node native/orca-tauri/scripts/smoke.mjs --release
  ```
  → `PAGE_LOAD Finished url=tauri://localhost` / `SMOKE OK` với `rootChildren: 1`, `window.api` do Tauri bridge cài đặt.
- **Rust unit tests (2026-12-04):** `cargo test --manifest-path native/orca-tauri/Cargo.toml` → 133/133 pass.

## Lưu ý kỹ thuật

- `tauri.conf.json` phải giữ `app.windows: []` vì `create_main_window()` tạo window trong Rust; khai báo ở cả hai nơi gây panic `webview with label main already exists`.
- `TAURI_CONFIG='{"build":{"devUrl":null}}'` chỉ có tác dụng ở lần `cargo build` kế tiếp; luôn chạy `vite build` trước `cargo build` khi đổi renderer.

## Hoàn tất khi

- [x] Packaged smoke mở renderer desktop thật, command/event hoạt động (macOS).
- [x] Capability deny-by-default; không expose API native tổng quát; không có Electron fallback.
- [x] Dev mode HMR hoạt động ở port riêng (`pnpm dev:tauri`).
- [x] Có logging, panic capture, graceful shutdown và single-instance.
- [ ] Build + smoke test pass trên cả 3 OS: macOS, Windows, Linux.
