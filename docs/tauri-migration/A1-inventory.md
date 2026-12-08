# A1 — Inventory Electron surface (ĐANG LÀM)

Mục tiêu: có danh mục chính xác, khử trùng lặp của mọi thứ Electron đang cung cấp, gắn với consumer, mức độ rủi ro và đích thay thế trên Tauri + Rust.

## Snapshot tĩnh đã có (2026-11-27, đối chiếu lại `PreloadApi` 2026-12-03)

Các số dưới đây tạo từ static scan trong `inventory/` + kiểm đếm `src/preload/api-types.ts`.

- `inventory/surface-inventory.json` & `inventory/summary.json`:
  - `src/main`: 12.415 file TS; **735** file import `electron`; **1.035** chỗ đăng ký IPC (**977** unique named channels, **47** biểu thức dynamic).
  - `src/preload`: 244 file TS; **100** top-level keys trong [`src/preload/api-types.ts`](../../src/preload/api-types.ts) (~1.300+ members, đã lập bảng đầy đủ tại [namespace-inventory.md](namespace-inventory.md)) + **8 preload phụ** (`browser-guest.ts`, `browser-extension-preload.ts`, `browser-extension-content-script-api.ts`, `browser-extension-worker-shim.ts`, `browser-offscreen-page.ts`, `browser-system-dialogs.ts`, `doc-preview-link.ts`, `plugin-frame-guest.ts`).
  - `src/renderer`: 11.825 file TS/TSX, **0** import Electron.
- **Native crates hiện có trong `native/` (18 crate/tool ngoài `orca-tauri`):** `computer-use-{macos,linux,windows}`, `journal-file-lock`, `keyboard-layout-macos`, `macos-menu-dead-key`, `macos-shipit-scheduling`, `notification-status-macos`, `process-footprint-macos`, `provider-exec`, `socket-owner-macos`, `wayland-clipboard`, `windows-agent-hook`, `windows-cli-launcher`, `windows-notifications`, `windows-registry`, `windows-security`.
- **Electron API được tham chiếu nhiều nhất (lexical refs/files):** `ipcMain` (1.565/235), `session` (1.158/220), `app` (940/226), `BrowserWindow` (497/175), `dialog` (146/51), `clipboard` (136/22), `shell` (124/49), `protocol` (99/60), `powerMonitor` (60/17), `autoUpdater` (44/13).

## Danh sách task chi tiết

### A1.1 — Hoàn thiện inventory IPC & 47 channel dynamic (TODO)

- [x] Chạy static scan IPC (`inventory/ipc-main-channels.json`, `inventory/summary.json`) và đối chiếu 100 top-level namespaces trong [namespace-inventory.md](namespace-inventory.md).
- [ ] Giải quyết 47 chỗ đăng ký IPC động (`still_dynamic` trong `inventory/summary.json`) thành danh sách channel cụ thể để không sót handler khi tới F1.
- [ ] Gắn từng channel với consumer renderer (`window.api.*` call sites) và phân loại: `invoke` (request/response), `send` (one-way), `event` (main → renderer).

### A1.2 — Inventory 8 preload phụ & WebContents/guest surfaces (TODO)

- [ ] Liệt kê mọi API expose từ 6 preload browser (`src/preload/browser-*.ts`), `src/preload/plugin-frame-guest.ts` và `src/preload/doc-preview-link.ts`.
- [ ] Xác định rõ bề mặt nào bắt buộc giữ trên Tauri và bề mặt nào bỏ/thiết kế lại (đầu vào trực tiếp cho ADR `browser` và `plugins` ở D4).

### A1.3 — Inventory Electron API trong `src/main` & native addons (TODO)

- [ ] Phân loại call sites của `BrowserWindow`, `WebContentsView`, `session`, `protocol`, `dialog`, `shell`, `clipboard`, `Menu`, `Tray`, `globalShortcut`, `Notification`, `powerMonitor`, `screen`, `safeStorage`, `autoUpdater`, `utilityProcess`, `MessagePortMain` → gán vào D1, D2, D3, D4 hoặc E1.
- [ ] Đánh giá 18 crate trong `native/`: crate nào gắn trực tiếp làm Cargo dependency của `native/orca-tauri` (tránh viết lại), crate nào là binary chạy kèm.
- [ ] Chốt phương án cho các native/Node deps nặng: `node-pty`, `ssh2`, `better-sqlite3` / SQLite readers (`src/main/foreign-sqlite-readers`), `electron-updater`.

### A1.4 — Inventory build, packaging, signing & test harness (TODO)

- [ ] Liệt kê toàn bộ script/workflow đang phụ thuộc Electron: `electron.vite.config.ts`, `config/scripts/desktop-build/`, `config/scripts/desktop-distribution/`, `config/scripts/electron-installation/`, các workflow `*-mac-build.yml`, `dev-channel-win-*.yml`, `release-*.yml`, `e2e.yml`.
- [x] Liệt kê các tính năng **bắt buộc parity** cho E3/F1 — xem [parity-matrix.md](parity-matrix.md) cột `Required v1` + `Platform exceptions`.

## Hoàn tất khi

- [ ] 0 channel dynamic chưa rõ tên; 100/100 namespace + 8 preload phụ có đích rõ (Tauri command, Tauri plugin, shared TS, sidecar có hạn, hoặc bỏ).
- [x] Có danh sách **Mandatory Parity Matrix** dùng làm gate cho E3 và F1 — [parity-matrix.md](parity-matrix.md) (27 capability, 2026-12-08).
- [ ] Mỗi đợt D1–D4 có đầu vào rõ về crate `native/` tái sử dụng được.
