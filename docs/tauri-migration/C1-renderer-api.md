# C1 — Renderer API boundary (ĐANG LÀM — hạ tầng xong, 11/100 namespace đã chạm)

Mục tiêu: cung cấp lớp `window.api` tương thích [`PreloadApi`](../../src/preload/api-types.ts) cho renderer dưới Tauri mà không sửa hàng nghìn call site React, giữ fail-fast cho API chưa migrate, và xóa dần `src/preload` khi từng nhóm hoàn tất.

## Trạng thái tổng hợp (2026-12-03)

- **Đã xong hạ tầng:** bridge `src/renderer/src/tauri-host/`, auto-discovery hai đầu (`build.rs` + `import.meta.glob`), event bus (`host-events.ts`), init-script cho API sync (`platform.get`, `settings.getSync`), contract test (`host-call-contract.test.ts`).
- **Tiến độ namespace trên 100 top-level keys của `PreloadApi`:**
  - **4/100 hoàn tất 100% members:** `platform` (1/1), `stats` (1/1), `sparsePresets` (4/4 — có gap `assertWslMoveProjectWritable`), `cache` (2/2).
  - **7/100 làm một phần:** `keybindings` (4/7), `onboarding` (2/3), `settings` (3/10), `orcaProfiles` (2/21), `app` (2/31), `workspaceSpace` (1/18), `ui` (5/147).
  - **89/100 chưa bắt đầu:** reject `HostMethodNotMigratedError` (không trả default giả).
  - **Tổng đã nối:** **27 members** renderer ↔ **20 routes** Rust.

## Danh sách task chi tiết

### C1.1 — Hạ tầng bridge & auto-registration (DONE)

- [x] Tạo host API typed cho renderer (`src/renderer/src/tauri-host/`).
- [x] Tạo adapter runtime `installTauriPreloadApiIfPresent()` — no-op trên Electron/Web, chỉ cài `window.api` khi `window.__TAURI_INTERNALS__` tồn tại (gọi đầu `src/renderer/src/main.tsx`).
- [x] Kênh event renderer ← host: `hostSubscribe` / `awaitHostEventRegistration` (`host-events.ts`), map `settings.onChanged`, `ui.onStateChanged`, `sparsePresets.onChanged`.
- [x] Auto-discovery theo file để nhiều người/agent làm song song không conflict (`native/orca-tauri/build.rs` + `src/renderer/src/tauri-host/namespace-registry.ts`).
- [x] Contract test TS ↔ Rust: `src/renderer/src/tauri-host/host-call-contract.test.ts` kiểm tra mọi `hostCall('<ns>.<method>')` đều có trong `ROUTES` và mọi prefix route đều có file renderer đăng ký.

### C1.2 — Đóng các thiếu sót nhỏ trên 7 namespace đã chạm (TODO — ưu tiên ngắn hạn)

- [ ] `keybindings` (hiện 4/7): nối `onChanged` → `hostSubscribe('keybindings:changed', ...)` (Rust đã emit `host:keybindings:changed` trong `domains/keybindings.rs`, renderer chưa đăng ký). Còn `openFile`/`revealFile` phụ thuộc D1 (`shell.openPath` / `showItemInFolder`).
- [ ] `onboarding` (hiện 2/3): chuyển nốt `getChatUiLaunchTipVariant` để đóng trọn namespace `onboarding`.
- [ ] `settings` (hiện 3/10): chuyển `set`, `setActiveRuntimeEnvironmentPreference`, `updatePRBotAuthorOverride` (file/SQLite + emit `host:settings:changed`); tách riêng `listFonts` và `previewGhosttyImport`/`previewKittyImport`/`previewWarpThemeImport` (file IO / OS font enumeration).
- [ ] `ui` (hiện 5/147): tách rõ 3 phần của `PreloadApi['ui']`:
  - Profile-state / Jira filters (`getJiraQuickFilters`, `setJiraQuickFilters`, `getJiraSavedFilters`, `mutateJiraSavedFilters`) → làm trong C1/D3.
  - Window / clipboard / zoom / menu (`UiWindowApi`, 41 members) → chuyển theo D1.
  - App menu & command events (`UiCommandEventApi` còn lại + `BotLinkEventApi`, ~97 members) → chuyển theo D1 (menu/shortcut/event bus).
- [ ] `app` (hiện 2/31): chuyển nhóm identity/lifecycle/barrier (`relaunch`, `restart`, `quit`, `reload`, `getSystemLanguageDetection`, `isProfileStateSaveDelayed`, `startupDiagnostic`, ...) theo B1 + D1.
- [ ] `orcaProfiles` (hiện 2/21): chuyển CRUD local profile (`createLocal`, `switchProfile`, `transferProject`, `findProjectProfiles`) ở D3; phần cloud auth/keychain (`connectCurrent`, `refreshAuth`, `signOutCurrent`, org members) gắn với D3 + D4.
- [ ] `workspaceSpace` (hiện 1/18): còn 17 members (`analyze`, `cancel`, `onProgress`, window sync & refresh events) — chuyển cùng D1 (multi-window) + D3 (`fs` scan).

### C1.3 — Chuẩn hóa lỗi, validation & cancellation tại boundary (TODO)

- [ ] Chuẩn hóa cấu trúc lỗi Rust → TS (mã lỗi có cấu trúc `{ code, message, retryable? }` thay vì `Result<Value, String>` thuần để renderer không phải parse chuỗi lỗi).
- [ ] Bổ sung schema/input validation ở biên Rust cho mọi command nhận path, id hoặc JSON không tin cậy (tái sử dụng pattern validate path traversal như `sparse_presets.rs`).
- [ ] Chuẩn hóa cơ chế cancellation / timeout cho command chạy lâu (`AbortSignal` hoặc `requestId` + `host_cancel`) phục vụ `worktrees.listDetected`, `workspaceSpace.analyze`, `fs` search, `git`.
- [ ] Bảo vệ contract test mạnh hơn: kiểm tra signature/tên member đăng ký có nằm trong `keyof PreloadApi[ns]` (tránh typo tên member trong `namespaces/*.ts`).

### C1.4 — Preload phụ & dọn dẹp Electron preload (TODO — bám theo C2/D1–D4/F1)

- [ ] Kiểm kê và lập kế hoạch thay thế 8 preload phụ ngoài `src/preload/index.ts`:
  - `src/preload/browser-guest.ts`, `browser-extension-preload.ts`, `browser-extension-content-script-api.ts`, `browser-extension-worker-shim.ts`, `browser-offscreen-page.ts`, `browser-system-dialogs.ts` (gắn D4)
  - `src/preload/plugin-frame-guest.ts` (gắn D4)
  - `src/preload/doc-preview-link.ts` (gắn D1/D4)
- [ ] Xóa export `src/preload/api/*` và IPC handler Electron tương ứng ngay khi một domain hoàn tất cutover (chỉ xóa ở pha F1 hoặc sau khi đạt parity được xác nhận, không phá bản Electron đang phát hành).

## Hợp đồng thêm namespace (song song an toàn)

Mỗi namespace mới gồm **hai file độc lập**, không sửa file dùng chung — tránh conflict khi làm song song:

1. **Rust:** `native/orca-tauri/src/domains/<name>.rs`
   ```rust
   use super::api::{to_host_value, Ctx, Routes};

   fn example_get(_ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
       to_host_value(serde_json::json!({ "ok": true }))
   }

   pub const ROUTES: Routes = &[("example.get", example_get)];
   ```
   `build.rs` tự quét `src/domains/*.rs` (và `<dir>/mod.rs`) để sinh `dispatch()`. Giữ prefix route = tên namespace trong `PreloadApi`.
2. **Renderer:** `src/renderer/src/tauri-host/namespaces/<name>.ts`
   ```ts
   import type { NamespaceRegistration } from '../namespace-registry'

   const registration: NamespaceRegistration = {
     namespace: 'example',
     members: { get: () => hostCall('example.get') },
     smoke: async () => ({ ok: (await hostCall<{ ok: boolean }>('example.get')).ok })
   }

   export default registration
   ```
   `namespace-registry.ts` dùng `import.meta.glob` để tự nạp vào `window.api`. Hàm `smoke` (tùy chọn) chạy trong `tauri-smoke.html` và **phải read-only**.

**Quy tắc bắt buộc:**

- Logic nghiệp vụ dùng chung với Electron đặt ở `src/shared/**`; Rust chỉ giữ IO/native (file, SQLite, process, OS API, keychain) để hai host không lệch hành vi.
- Không sửa `Cargo.toml` khi chạy song song; cần crate mới thì gom 1 PR riêng để kiểm soát dependency.
- Không xóa handler Electron trong lúc Electron vẫn là runtime phát hành (tới F1).
- Method chưa migrate phải để rơi vào `HostMethodNotMigratedError` — tuyệt đối không trả giá trị mặc định giả.

## Nhật ký thiết kế & bằng chứng đã xác nhận (macOS)

- **`platform.get` / `settings.getSync`:** inject `__ORCA_TAURI_PLATFORM__` và `__ORCA_TAURI_SETTINGS__` qua init script (Tauri không có sync IPC).
- **`stats.getSummary`:** đọc trực tiếp `orca-stats.json` cùng đường dẫn Electron (`$HOME/Library/Application Support/orca`).
- **`keybindings` (`get`/`reload`/`ensureFile`/`setAction`):** Rust đọc/ghi `~/.orca/keybindings.json` (`ORCA_KEYBINDINGS_PATH` cho test) và phát `host:keybindings:changed`; logic parse/normalize/conflict nằm chung tại `src/shared/keybindings/`.
- **`orcaProfiles` (`list`/`authStatus`):** đọc `orca-profile-index.json` (fallback `.bak`, validate profile id `/^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/`). Session `electron-safe-storage-v1` chưa giải mã được → trả `reconnect-required` + `credentialError`.
- **`settings.get` / `ui.*` / `onboarding.*`:** đọc/ghi trực tiếp bảng `profile_state_documents` trong `profiles/<activeProfileId>/profile-state.db` qua `rusqlite` (bundled). `ui.setDocument` ghi nguyên tử 2 domain `ui` + `featureInteractionTelemetryBuckets` và phát `host:ui:stateChanged`; shared normalizer đặt tại `src/shared/ui-state/` và `src/shared/onboarding/`.
- **`sparsePresets` (`list`/`save`/`remove`/`onChanged`):** lưu domain `sparsePresetsByRepo` trong `profile-state.db`, giữ nguyên error contract `{ errorCode, error }`, UUIDv4 qua `getrandom`, sort `localeCompare` ở renderer, bảo vệ RMW bằng `Mutex` tiến trình. Gap: thiếu `assertWslMoveProjectWritable` (chờ D2/D3).
- **`workspaceSpace.getCachedAnalysis`:** đọc `orca-workspace-space-analysis.json` (`SNAPSHOT_VERSION = 2`), lỗi đọc/parse trả `null` như Electron. 17 member còn lại vẫn reject `HostMethodNotMigratedError`.
- **`cache` (`getGitHub`/`setGitHub`):** lưu domain `githubCache` trong `profile-state.db` (thay sidecar `orca-github-cache.db` của Electron), bỏ qua ghi nếu payload không đổi, không phát event.

### Lệnh kiểm chứng đã chạy (2026-12-03)

- `pnpm exec vitest run src/renderer/src/tauri-host/host-call-contract.test.ts --maxWorkers=2` → **2/2 pass**.
- `cargo test --manifest-path native/orca-tauri/Cargo.toml` → **8/8 pass** (unit test `cache` + `sparse_presets`).
- Smoke bridge (`ORCA_TAURI_SMOKE=1`) và smoke app thật (`ORCA_TAURI_SMOKE=app`, packaged/release trên macOS): boot `src/renderer/index.html` → `rootChildren === 1`. _(Lưu ý: asset nhúng vào binary lúc `cargo build`, phải chạy `vite build --config config/vite.tauri.config.ts` trước `cargo build`.)_

## Hoàn tất khi

- [x] Renderer không import Electron và không gọi IPC Electron trực tiếp.
- [x] Không còn preload Electron trong đường chạy Tauri.
- [x] Có contract test tự động giữa `hostCall` (TS) và `ROUTES` (Rust).
- [ ] 100/100 namespace trong `PreloadApi` được migrate hoàn tất hoặc loại bỏ có chủ đích (không còn `HostMethodNotMigratedError` trên luồng sản phẩm).
- [ ] Không còn `src/preload/` Electron và adapter tương thích sau F1.
