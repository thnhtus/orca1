# ADR 0006 — Kiến trúc Plugin Host & Guest Isolation trên Tauri (D4.4)

**Trạng thái:** Accepted · **Ngày:** 2026-12-03 · **Duyệt:** thnhtus (2026-12-08) · **Liên quan:** [A2](A2-architecture.md), [D4](D4-integrations.md), [`src/preload/plugin-frame-guest.ts`](../../src/preload/plugin-frame-guest.ts).

## Bối cảnh

Hệ thống plugin của Orca (`src/main/plugins/`, `PreloadApi['plugins']` — **49 members**) gồm 2 bề mặt:

1. **Declarative plugins & contributions** (`generate:plugin-declarative-runtime`, `catalog`, `discovery`, `commands`, `hooks`, `consent`, `development`): dữ liệu JSON/schema, chạy hoàn toàn không cần Electron API.
2. **Plugin UI frames** (`src/preload/plugin-frame-guest.ts`): giao diện tùy biến do bên thứ ba viết, phải cô lập hoàn toàn khỏi `window.api` và `window.__TAURI_INTERNALS__` của ứng dụng chính.

## Quyết định đề xuất

### 1. Tách quản trị plugin (catalog, install, permissions, lifecycle) sang Rust (`domains/plugins.rs`)

- Discovery, xác thực manifest/schema (`validate:plugin`), lưu trạng thái kích hoạt/quyền (consent) trong `profile-state.db`, và quản lý file gói plugin nằm trong `<userData>/plugins/` với kiểm tra path containment chặt như `domains/fs.rs`.
- Giữ nguyên bộ schema & declarative runtime ở `src/shared/plugins/` để cả renderer và CLI/tooling dùng chung một nguồn sự thật.

### 2. Cô lập Plugin UI Frame bằng Custom Protocol Origin riêng + `sandbox` iframe / Child Webview

- Phục vụ tài sản tĩnh của mỗi plugin qua **custom Tauri URI scheme riêng** (ví dụ `orca-plugin://<plugin-id>/...` với đường dẫn chuẩn hóa, không có quyền truy cập `fs` ngoài thư mục plugin đó).
- **Bắt buộc deny-by-default trong Tauri capability:**
  - Origin `orca-plugin://*` **tuyệt đối không** nằm trong danh sách capability của `main-window.json` → plugin không thể gọi `host_call`, `plugin:event`, hay bất kỳ Tauri command nào trực tiếp.
  - Mọi giao tiếp plugin ↔ Orca đi qua kênh `MessageChannel` / `postMessage` có kiểm tra origin (`orca-plugin://<plugin-id>`) và qua lớp kiểm soát quyền (`consent` / allowlist RPC) ở host renderer/Rust, thay thế hoàn toàn `src/preload/plugin-frame-guest.ts`.
- Giữ nguyên danh sách chặn lưu tệp nguy hiểm (`PLUGIN_SAVE_AS_BLOCKED_EXTENSIONS`) ở tầng Rust trước khi cho phép plugin tải/xuất tệp.

## Phương án bị loại

- **Chạy code plugin trong cùng JS context của renderer chính:** vi phạm ranh giới bảo mật — bất kỳ plugin nào cũng có thể đọc toàn bộ `window.api` (filesystem, git, keychain, PTY).
- **Spawn 1 tiến trình Node riêng cho mỗi plugin UI:** tốn RAM và phức tạp hóa vòng đời quản lý tiến trình mà không tăng độ cô lập so với sandboxed origin + capability deny-by-default.

## Threat model (FR-004)

- **Plugin escape origin** (gọi Tauri command trực tiếp): deny-by-default, origin `orca-plugin://*` KHÔNG trong capability `main-window.json`; không có `host_call`/`plugin:event`. _Test:_ assert capability list không chứa `orca-plugin://`; gọi command từ plugin → bị từ chối.
- **Path traversal giữa các plugin** (`../`): containment check chuẩn hóa đường dẫn trong `domains/plugins.rs`. _Test:_ ít nhất 1 test `../` bị chặn.
- **Symlink trỏ ngoài `<userData>/plugins/`**: canonicalize + so nằm trong root plugin. _Test:_ ít nhất 1 test symlink bị chặn.
- **CSP/script injection trong iframe**: custom protocol chỉ phục vụ tài sản tĩnh, không relay JS tùy ý. _Test:_ test CSP header + không cho phép inline script ngoài manifest.

## Lộ trình triển khai sau khi duyệt

1. **D4.4a:** Port catalog/discovery/install/uninstall/consent/settings của `plugins` sang `native/orca-tauri/src/domains/plugins.rs`.
2. **D4.4b:** Đăng ký custom protocol `orca-plugin://` với containment check + security test chống traversal giữa các plugin.
3. **D4.4c:** Chuyển cầu nối `plugin-frame-guest` sang `MessageChannel` + origin check và xóa `src/preload/plugin-frame-guest.ts` ở F1.

## Revisions

- **r1 (2026-12-08):** Duyệt Accepted + thêm threat model với test plan containment.
