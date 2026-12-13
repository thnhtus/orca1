# A2 — Kiến trúc đích Electron → Tauri + Rust

## Tóm tắt

Renderer hiện tại không import Electron trực tiếp; toàn bộ năng lực host được đóng gói qua `window.api`. Trong app web, `src/renderer/src/web/web-preload-api.ts` cài đặt `window.api` bằng các shim trong `src/renderer/src/web/preload-api/**`. Trong app Electron, `src/preload/**/*.ts` cài đặt cùng contract `PreloadApi` từ `src/preload/api-types.ts`.

Do đó boundary chính của Tauri không cần viết lại renderer: Tauri host phải cung cấp một `window.api` tương thích `PreloadApi` (hoặc một adapter runtime) cho renderer. Mỗi nhóm IPC sẽ được chuyển dần sang Tauri commands/events, rồi xóa preload/handler Electron tương ứng.

## Kiến trúc lớp

```text
Renderer React/TypeScript
  └─ window.api (typed host API)
       ├─ Electron preload bridge (src/preload)
       └─ Tauri host API bridge (new)
            ├─ Tauri commands (Rust handlers)
            └─ Tauri events (Rust → renderer push)
                 └─ native/ + Rust domain services
```

## Quyết định mô hình tiến trình

- Tauri host: Rust (lifecycle, windows, IPC dispatch, file/OS/terminal/automation services).
- Node sidecar: chỉ dùng tạm khi một service quá lớn hoặc phụ thuộc npm không thể viết lại ngay; mỗi sidecar phải có ADR, đường xóa và gate xóa.
- Renderer: giữ TypeScript/React; không import Electron; mọi hành vi host phải qua typed host API.

## Contract IPC

- Mỗi miền giữ namespace `domain:action`.
- Tauri command dùng `domain_action` (dưới) hoặc giữ tên IPC hiện tại qua adapter nếu chi phí rename cao; phải có map rõ.
- Payload: dùng `serde` + schema validate ở boundary; lỗi trả về mã lỗi ổn định, không leak secrets.
- Event: namespace theo miền; renderer đăng ký qua host API, không gọi trực tiếp Tauri event khi có thể.

## Quyền và security

- Capability mặc định deny; chỉ cấp plugin/command theo window.
- Renderer không được gọi shell/filesystem tổng quát; mọi file/path phải qua command chuyên dụng.
- Giữ CSP hiện hành và các security control có trong Electron; Tauri không được mở rộng quyền mới.

## Multi-window

- Giữ window labels hiện có nếu Electron đang dùng; mapping label → Tauri webview window trong host API.
- State/focus phải qua host API, không để renderer tạo window trực tiếp.

## Parity và hiệu năng

- Luồng bắt buộc: startup, terminal/PTY, worktree/repos, browser/webview, git, plugin panel, mobile/remote runtime, updater, data preservation.
- Hiệu năng: đo startup, RAM idle, jank, installer size, CPU nền trước và sau migration theo `performance-findings.md`.

## Dữ liệu

- Bảo toàn DB, config, secrets, workspace. Migration data phải có version, backup, rollback. Không đổi nơi lưu user data khi không bắt buộc.

## ADR 0001 — Không giữ Electron fallback

Chọn: sau F1, app desktop chỉ chạy bằng Tauri; Electron binary/runtime không còn trong build/release. Loại: chạy song song Electron/Tauri vì sẽ giữ hai host API, hai lifecycle, hai security model và làm phức tạp dữ liệu.

## ADR 0002 — Boundary là `window.api`

Chọn: giữ `PreloadApi` như contract renderer/host, thêm Tauri bridge thay vì gọi Tauri commands trực tiếp từ React. Loại: replace mọi `window.api.*` bằng `window.__TAURI__.invoke` ngay vì sẽ làm thay đổi hàng nghìn renderer call sites và phá web/electron/mobile boundary.

## ADR 0003 — Rust trước, Node sidecar chỉ khi cần

Chọn: mỗi domain được ưu tiên viết thẳng Rust. Node sidecar chỉ dùng khi service phụ thuộc npm/node-runtime quá lớn, và phải có deadline xóa. Loại: nhúng toàn bộ main TS vào Node sidecar như giai đoạn trung gian vĩnh viễn, vì nó trì hoãn việc xóa Electron và giữ chi phí runtime lớn.
