# Feature Specification: B1 — Tauri host

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — B1.1/B1.3 xong trên macOS; B1.2 gần xong; B1.4 (Windows + Linux) mở.

**Input**: Work item B1 trong `docs/tauri-migration/B1-tauri-host.md`.

## Ngữ cảnh

Host Tauri + Rust đặt tại `native/orca-tauri/` (không `src-tauri/` ở root vì `check-root-directory-entries`). Đã có: một cửa vào `host_call { method, params }` + auto-dispatch sinh từ `build.rs`; init script nhét giá trị sync (`__ORCA_TAURI_PLATFORM__`, `__ORCA_TAURI_SETTINGS__`); event `plugin:event|listen`/`unlisten`; capability deny-by-default; port dev `5291` (`ORCA_TAURI_DEV_PORT`); log JSONL rotate 5 MB + redact token; panic hook; PID lock; graceful shutdown flush PTY + đóng daemon client; `ORCA_BACKGROUND_LAUNCH=1` giữ window ẩn.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng macOS mở app Tauri và dùng được workspace như Electron (Priority: P1)

Người dùng mở bản Tauri, thấy window của mình, profile/workspace load đúng, terminal và file hoạt động. Không có cửa sổ phụ lạ, không mất focus khi chạy test tự động.

**Why this priority**: Là nền tảng cho mọi work item khác; nếu host không chạy được thì B2–F1 vô nghĩa.

**Independent Test**: `pnpm exec vite build --config config/vite.tauri.config.ts` → `TAURI_CONFIG='{"build":{"devUrl":null}}' cargo build --release --manifest-path native/orca-tauri/Cargo.toml` → `ORCA_TAURI_SMOKE=app node native/orca-tauri/scripts/smoke.mjs --release` trả `PAGE_LOAD Finished url=tauri://localhost` và `SMOKE OK`.

**Acceptance Scenarios**:

1. **Given** app Tauri packaged trên macOS, **When** khởi động với `ORCA_BACKGROUND_LAUNCH=1`, **Then** window ở trạng thái ẩn, không steal focus, `rootChildren: 1`.
2. **Given** renderer gọi một method đã migrate, **When** `host_call` chạy, **Then** nhận kết quả đúng và event round-trip hoạt động.
3. **Given** renderer gọi một method chưa migrate, **When** `host_call` chạy, **Then** nhận `HostMethodNotMigratedError` (không trả giá trị mặc định).

---

### User Story 2 - Người phát triển chạy dev với hot reload trên port riêng (Priority: P2)

Kỹ sư chạy `pnpm dev:tauri`, sửa React và thấy HMR ngay, không đụng port của Electron dev.

**Why this priority**: Không có vòng lặp dev nhanh thì mọi đợt D1–D4 chậm đi nhiều lần.

**Independent Test**: Chạy `pnpm dev:tauri`, sửa một component, xác nhận reload không cần restart host.

**Acceptance Scenarios**:

1. **Given** dev server đang chạy ở `5291`, **When** sửa file renderer, **Then** HMR áp dụng mà không khởi động lại `cargo run`.
2. **Given** `ORCA_TAURI_DEV_PORT` được set, **When** chạy dev, **Then** host dùng đúng port đó.

---

### User Story 3 - Người vận hành đọc log và tin app không rò secret (Priority: P3)

Khi app gặp panic hoặc lỗi, kỹ sư vận hành đọc `<userData>/logs/` và không thấy token/password; file log không phình vô hạn.

**Why this priority**: Log không redact là sự cố bảo mật; log không rotate là sự cố vận hành.

**Independent Test**: Bơm một chuỗi giả dạng `ghp_xxx`, `sk-xxx`, `Bearer abc` qua đường log; đọc file log và xác nhận đã được redact; đẩy log vượt 5 MB và xác nhận rotate.

**Acceptance Scenarios**:

1. **Given** `host_log` nhận payload chứa `ghp_`, `github_pat_`, `glpat-`, `sk-`, `xoxb_`, `xoxp_`, **When** ghi log, **Then** giá trị bị redact.
2. **Given** file log hiện tại vượt 5 MB, **When** ghi tiếp, **Then** file được rotate.

---

### User Story 4 - App Tauri chạy đúng trên Windows và Linux (Priority: P1, chưa đạt — B1.4)

Người dùng Windows 11 và Ubuntu cài bản Tauri, mở app và dùng được: WebView2 có sẵn, đường dẫn dữ liệu đúng, không hiện cửa sổ cmd, Wayland/X11 đều chạy.

**Why this priority**: Ma trận hỗ trợ là điều kiện bắt buộc của F1; một OS không chạy nghĩa là không cutover được.

**Independent Test**: Build + smoke trên `windows-2025` và `ubuntu-24.04` (qua workflow `tauri-check.yml` hoặc máy thật), ghi lại log smoke thành công.

**Acceptance Scenarios**:

1. **Given** Windows 11 có WebView2, **When** chạy app packaged, **Then** app mở, `%APPDATA%\orca` được dùng, không có cửa sổ console nhấp nháy.
2. **Given** Ubuntu 24.04 với WebKitGTK 4.1, **When** chạy app trên Wayland và X11, **Then** app mở và render đúng ở cả hai phiên.
3. **Given** Linux dùng `$XDG_CONFIG_HOME`, **When** app khởi động, **Then** đọc/ghi đúng `$XDG_CONFIG_HOME/orca`.
4. **Given** có blocker nền tảng, **When** kết thúc B1.4, **Then** blocker được ghi kèm quyết định plugin/capability cần thêm.

### Edge Cases

- `tauri.conf.json` phải giữ `app.windows: []`; khai báo window ở cả hai nơi gây panic `webview with label main already exists`.
- `TAURI_CONFIG='{"build":{"devUrl":null}}'` chỉ có hiệu lực cho lần `cargo build` kế tiếp; đổi renderer phải `vite build` trước.
- PID lock còn sót từ tiến trình chết phải được reclaim, không chặn khởi động.
- Thoát app khi còn session PTY: mặc định giữ session trong daemon để relaunch reattach warm; chỉ dev parent (`ORCA_TAURI_DEV_PARENT_SHUTDOWN=1`) mới kill.
- Linux thiếu `libayatana-appindicator` nếu bật tray — phải ghi rõ và cấp trong packaging (E1).

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Host MUST có một cửa vào IPC duy nhất `host_call { method, params }` với auto-dispatch sinh từ `src/domains/*.rs`.
- **FR-002**: Method lạ MUST trả lỗi `unknown host method: <name>` — fail-fast, không trả mặc định.
- **FR-003**: Host MUST inject `window.__ORCA_TAURI_PLATFORM__` và `window.__ORCA_TAURI_SETTINGS__` trước khi renderer chạy.
- **FR-004**: Host MUST hỗ trợ event renderer←host qua `plugin:event|listen`/`unlisten`.
- **FR-005**: Capability MUST deny-by-default (`native/orca-tauri/capabilities/main-window.json` chỉ cấp `core:event:allow-listen`/`allow-unlisten` cho window `main`).
- **FR-006**: Dev mode MUST chạy port `5291` (override `ORCA_TAURI_DEV_PORT`) và HMR renderer không restart host.
- **FR-007**: Host MUST ghi log JSONL, rotate ở 5 MB, và redact `ghp_`/`github_pat_`/`glpat-`/`sk-`/`xoxb_`/`xoxp_` cùng key `deviceToken`/`apiKey`/`password`/`accessToken`/`refreshToken` và `Bearer <token>`.
- **FR-008**: Panic MUST được bắt (`std::panic::set_hook`) và ghi `<userData>/logs/tauri-panic.log` + stderr.
- **FR-009**: Host MUST giữ single-instance qua PID lock `orca-tauri.lock` và reclaim PID đã chết.
- **FR-010**: Shutdown MUST flush/cleanup PTY session và đóng paired daemon client.
- **FR-011**: `ORCA_BACKGROUND_LAUNCH=1` MUST giữ window `visible: false` và không lấy focus.
- **FR-012**: Host MUST build và chạy smoke pass trên macOS, Windows 11 và Linux (Wayland + X11).
- **FR-013**: Windows build MUST không hiện cửa sổ console; Linux build MUST dùng WebKitGTK 4.1 và đúng `$XDG_CONFIG_HOME/orca`.
- **FR-014**: Mỗi Tauri plugin thêm vào MUST được ghi lý do + capability cấp thêm.

### Key Entities

- **HostCall**: method, params, requestId (cho cancel), kết quả `to_host_value`, lỗi `HostError {code, message, retryable}`.
- **Capability**: window label, permission list, justification.
- **LogEvent**: timestamp, level, event name, redacted fields.
- **PlatformCheck**: OS, runtime version (WebView2/WebKitGTK), data dir resolved, smoke result, blockers.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: Smoke packaged `SMOKE OK` trên macOS, Windows 11 và Ubuntu 24.04, có log làm bằng chứng cho từng OS.
- **SC-002**: 0 secret dạng token thật xuất hiện trong `<userData>/logs/` sau khi chạy 3 luồng có gọi API có token.
- **SC-003**: Thời gian từ `pnpm dev:tauri` tới HMR đầu tiên dưới 60 giây trên máy dev tiêu chuẩn, không restart host khi sửa renderer.
- **SC-004**: 0 panic ẩn: mọi panic có entry trong `tauri-panic.log` kèm stack.
- **SC-005**: 2 lần chạy app đồng thời chỉ tạo 1 instance (lần thứ hai thoát hoặc chuyển focus theo policy), không corrupt PID lock.

## Assumptions

- `native/orca-tauri/` là vị trí cố định (không chuyển sang `src-tauri/`).
- WebView2 Evergreen có sẵn hoặc được bootstrap ở E1; B1 chỉ cần chạy trong môi trường đủ điều kiện.
- `cargo test --manifest-path native/orca-tauri/Cargo.toml` là baseline hiện tại (186 pass sau work codex reset-credit).
- Smoke test headless dùng `ORCA_BACKGROUND_LAUNCH=1` và không được steal focus (theo AGENTS.md).
