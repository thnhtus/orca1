# C1 — Renderer API boundary (ĐANG LÀM — hạ tầng xong, 100/100 namespace đã nối: 91 DONE + 9 WIRED (STUB) + 0 PARTIAL + 0 TODO)

Mục tiêu: cung cấp lớp `window.api` tương thích [`PreloadApi`](../../src/preload/api-types.ts) cho renderer dưới Tauri mà không sửa hàng nghìn call site React, giữ fail-fast cho API chưa migrate, và xóa dần `src/preload` khi từng nhóm hoàn tất.

## Trạng thái tổng hợp (2026-12-12)

- **Đã xong hạ tầng:** bridge `src/renderer/src/tauri-host/` (hỗ trợ cả namespace object lẫn top-level function via `NamespaceRegistration.value`), auto-discovery hai đầu (`build.rs` + `import.meta.glob`), fail-fast `HostMethodNotMigratedError` (reject, không trả default giả), contract test TS ↔ Rust (`host-call-contract.test.ts`).
- **Tiến độ namespace trên 100 top-level keys của `PreloadApi`:**
  - **91/100 DONE (đủ route & có logic thực tế; dấu `*` còn gap ở vài method phụ):**
    - `platform` (1/1), `app` (31/31), `ui` (147/147), `pty` (66/66), `fs` (42/42), `worktrees` (37/37), `git` (51/51), `ssh` (29/29\*), `runtime` (22/22), `runtimeEnvironments` (24/24\*), `plugins` (49/49\*), `browser` (74/74\*), `stats` (1/1), `sparsePresets` (4/4\*), `cache` (2/2), `keybindings` (7/7), `onboarding` (3/3), `settings` (10/10), `orcaProfiles` (21/21\*), `workspaceSpace` (18/18), `e2e` (1/1), `appIcon` (3/3), `pet` (4/4), `starNag` (12/12), `folderWorkspaces` (5/5), `projectGroups` (11/11), `workspacePorts` (4/4), `localhostWorktreeLabels` (1/1), `memory` (5/5), `telemetryTrack` (1/1), `telemetrySetOptIn` (1/1), `telemetryGetConsentState` (1/1), `telemetryAssignBrowserExtensionsBanner` (1/1), `telemetryAcknowledgeBanner` (1/1), `botChanges` (1/1), `agentAwake` (2/2), `feedback` (1/1), `export` (1/1), `linkPreview` (1/1), `codexConfigSync` (1/1), `session` (10/10), `aiVault` (15/15), `workspaceCleanup` (9/9), `opencodeGoCredentials` (3/3), `minimaxCredentials` (5/5), `zcodePlanCredentials` (3/3), `grokAccounts` (1/1), `cursorAccounts` (1/1), `notifications` (9/9), `dashboard` (11/11), `docPreview` (5/5), `preflight` (7/7), `cli` (6/6), `orcaUninstall` (3/3), `diagnostics` (6/6), `crashReports` (9/9), `projects` (7/7), `repos` (22/22), `notebook` (9/9), `googleSetup` (5/5), `shell` (15/15), `terminalPreview` (6/6), `hooks` (4/4), `agentStatus` (21/21), `automations` (5/5), `pwsh` (1/1), `gitBash` (1/1), `gh` (61/61\*), `gl` (28/28\*), `bitbucket` (3/3), `hostedReview` (4/4), `linear` (25/25\*), `jira` (28/28\*), `codexAccounts` (12/12), `claudeAccounts` (10/10), `claudeUsage` (9/9), `codexUsage` (9/9), `openCodeUsage` (9/9), `museUsage` (9/9), `skills` (28/28\*), `nativeChat` (4/4), `developerPermissions` (4/4\*), `wsl` (3/3), `browserPasswords` (18/18\*), `plainSsh?` (6/6)
  - **9/100 WIRED (STUB) (đủ route IPC nhưng chức năng lõi là stub/no-op/hardcoded):** `updater` (13/13), `speech` (24/24), `emulator` (12/12), `ephemeralVm` (19/19), `mobile` (15/15), `wslMove` (15/15), `slackHandOff` (1/1), `backgroundWorker?` (4/4), `legacyRelayBridge?` (11/11) — `rateLimits`, `computerUsePermissions`, `macosTccPrompts`, `wslDriveProject`, `wslDriveUnc`, `avatarGeneration` đã chuyển sang logic thật (xem [namespace-inventory.md](namespace-inventory.md))
  - **0/100 làm một phần (`PARTIAL`):** _(không còn)_
  - **0/100 chưa bắt đầu (`TODO`):** _(không còn — 100/100 namespace đã nối!)_
  - **Tổng đã nối:** **1.307 / 1.307 members** (**100.0%**) renderer ↔ **1.118 Rust routes** trong 96 file `native/orca-tauri/src/domains/*.rs`.
  - Ghi chú đo đếm: 5 top-level `telemetry*`, `opencodeGoCredentials`, `avatarGeneration`, `claudeUsage`/`codexUsage`/`openCodeUsage`/`museUsage`, `wslMove`, `plainSsh`, `legacyRelayBridge` dùng type-alias trong `api-types.ts` nên không xuất hiện dạng khối `Ellipsis` khi đếm tự động; số member lấy từ khai báo gốc của chúng.

## Danh sách task chi tiết

### C1.1 — Hạ tầng bridge & auto-registration (DONE)

- [x] Tạo host API typed cho renderer (`src/renderer/src/tauri-host/`).
- [x] Tạo adapter runtime `installTauriPreloadApiIfPresent()` — no-op trên Electron/Web, chỉ cài `window.api` khi `window.__TAURI_INTERNALS__` tồn tại (gọi đầu `src/renderer/src/main.tsx`).
- [x] Kênh event renderer ← host: `hostSubscribe` / `awaitHostEventRegistration` (`host-events.ts`), map `settings.onChanged`, `ui.onStateChanged`, `sparsePresets.onChanged`.
- [x] Auto-discovery theo file để nhiều người/agent làm song song không conflict (`native/orca-tauri/build.rs` + `src/renderer/src/tauri-host/namespace-registry.ts`).
- [x] Contract test TS ↔ Rust: `src/renderer/src/tauri-host/host-call-contract.test.ts` kiểm tra mọi `hostCall('<ns>.<method>')` đều có trong `ROUTES` và mọi prefix route đều có file renderer đăng ký.

### C1.2 — Đóng các thiếu sót nhỏ trên các namespace đã chạm (ĐANG LÀM)

- [x] `keybindings` (**7/7 DONE**): đã nối `hostSubscribe('keybindings:changed', ...)` chuyển đổi qua `toKeybindingSnapshot` khớp Electron + `openFile`/`revealFile`.
- [x] `onboarding` (`getChatUiLaunchTipVariant` — **3/3 DONE**): đọc domain `chatUiLaunchTipAudience` + parser dùng chung ở `src/shared/feature-education/chat-ui-launch-tip-audience.ts`.
- [x] `e2e` (`getConfig` — **1/1 DONE**): inject `__ORCA_TAURI_E2E__` qua init script + `createE2EConfig`.
- [x] `folderWorkspaces` (**5/5 DONE**), `opencodeGoCredentials` (**3/3 DONE**), `zcodePlanCredentials` (**3/3 DONE**), `minimaxCredentials` (**5/5 DONE**), 5 top-level `telemetry*` functions (**5/5 DONE**), `appIcon` (**3/3 DONE**), `agentAwake` (**2/2 DONE**), `botChanges` (**1/1 DONE**), `pwsh` (**1/1 DONE**), `gitBash` (**1/1 DONE**), `wsl` (**3/3 DONE**), `starNag` (**12/12 DONE**), `memory` (**5/5 DONE**), và `codexConfigSync` (**1/1 DONE**).
- [x] `ui` (**147/147 DONE**): toàn bộ `UiWindowApi` + `UiCommandEventApi` + `BotLinkEventApi` + `SleepingMailUiApi` (59 Rust routes + 85+ `hostSubscribe` channels, rich HTML/image/file clipboard & paste storage trong `os_clipboard.rs`, pending deep-link queues, request/reply correlation, focus state, và native App Menu trong `main.rs`).
- [x] `app` (**31/31 DONE**): identity, locales (`detectUiLanguage`), lifecycle (`quit`/`relaunch`/`restart`/`reload`), Windows elevation, beforeUnload SQLite flush + checkpoint, startup barriers, `startupDiagnostic`, macOS HIToolbox + Mission Control symbolic hotkeys, floating workspace/markdown pickers + runtime fs root allowlist, `writeTerminalRenderDesyncEvidence`.
- [x] `pet` (**4/4 DONE**: `read`, `delete`, `import`, `importPetBundle` + unit test chống path traversal).
- [x] `settings` (**10/10 DONE**): `get`, `getSync`, `set`, `setActiveRuntimeEnvironmentPreference`, `updatePRBotAuthorOverride`, `listFonts`, `previewGhosttyImport`, `previewKittyImport`, `previewWarpThemeImport`, `onChanged` + Rust parser unit tests.
- [x] `orcaProfiles` (**21/21 DONE**): `list`, `authStatus`, `createLocal`, `switchProfile`, `findProjectProfiles`, `transferProject` (`profile-state.db` giữa profile), `signInProgress`, `cancelSignIn`, `signOutCurrent`, `openCloudConsole`, `onAuthStatusChanged`, `onSignInProgressChanged`, cùng cloud/org boundaries (`createCloudLinked`, `connectCurrent`, `refreshAuth`, `selectOrg`, `orgMembers*`).
- [x] `workspaceSpace` (**18/18 DONE**): `analyze`, `getCachedAnalysis`, `cancel`, `onProgress`, window/worktree/issue sync & events.

### C1.3 — Chuẩn hóa lỗi, validation & cancellation tại boundary (ĐANG LÀM — lỗi + cancellation xong)

- [x] Chuẩn hóa cấu trúc lỗi Rust → TS: `native/orca-tauri/src/host_error.rs` (`HostError { code, message, retryable }`) phân loại tại `host_call`, và `HostCallError` ở `src/renderer/src/tauri-host/host-call.ts` chuẩn hóa mọi rejection về `code`/`retryable`. Mã: `not_found`, `invalid_input`, `permission_denied`, `timeout`, `cancelled`, `not_implemented`, `transport`, `unknown`; chỉ `timeout`/`transport` là retryable.
- [~] Bổ sung schema/input validation ở biên Rust: phần lớn domain đã có (`fs`, `git`, `plugins`, `pet`, `orca_profiles`, `doc_preview`, `sparse_presets`, `diagnostics`); 2026-12-13 đã bổ sung root guard cho các đường đọc transcript `aiVault` (`validate_read_target`, test). Rà từng domain còn lại là việc liên tục, không có endpoint cụ thể chưa guard nghiêm trọng.
- [x] Chuẩn hóa cơ chế cancellation cho command chạy lâu (`native/orca-tauri/src/cancellation.rs`): `host_call` nhận `requestId`, route mới `host_cancel`, `CancelToken` + thread-local token để helper subprocess tự thấy cancel; `fs.search` (rg + fallback) và mọi lệnh `git` đã dừng và kill child khi bị abort. Phía renderer: `hostCall(method, params, { signal })` gửi `host_cancel` khi `AbortSignal` fire và trả `HostCallError('cancelled')`.
- [x] Bảo vệ contract test kiểm tra thêm mọi `namespace` đăng ký trong `namespaces/*.ts` đều là top-level key hợp lệ của `PreloadApi` (`host-call-contract.test.ts` — 3/3 pass); còn mở rộng kiểm tra từng tên member nằm trong `keyof PreloadApi[ns]`.

### C1.4 — Preload phụ & dọn dẹp Electron preload (ĐANG LÀM — bám theo C2/D1–D4/F1)

Kế hoạch chi tiết + bảng ánh xạ: [`C1.4-preload-cleanup.md`](C1.4-preload-cleanup.md).

- [x] Kiểm kê 8 preload phụ ngoài `src/preload/index.ts` (số dòng, API Electron riêng, cơ chế bundle, phase xóa):
  - `src/preload/browser-guest.ts` (70), `browser-extension-preload.ts` (145), `browser-extension-content-script-api.ts` (62), `browser-extension-worker-shim.ts` (216), `browser-offscreen-page.ts` (25), `browser-system-dialogs.ts` (60) — gắn D4
  - `src/preload/plugin-frame-guest.ts` (96) — gắn D4.4c
  - `src/preload/doc-preview-link.ts` (48) — gắn D1
- [ ] Thay thế từng preload bằng `initialization_script` / `MessageChannel` (chờ D1–D4 đạt v1 parity).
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
- **`workspaceSpace` (`18/18`):** đã nối đủ 18/18 members (`analyze`, `getCachedAnalysis` đọc `orca-workspace-space-analysis.json` `SNAPSHOT_VERSION = 2` và trả `null` nếu lỗi đọc/parse như Electron, `cancel`, `onProgress`, cùng window/worktree/issue sync & events).
- **`cache` (`getGitHub`/`setGitHub`):** lưu domain `githubCache` trong `profile-state.db` (thay sidecar `orca-github-cache.db` của Electron), bỏ qua ghi nếu payload không đổi, không phát event.

### Lệnh kiểm chứng đã chạy (2026-12-04)

- `cargo test --manifest-path native/orca-tauri/Cargo.toml` → Rust `cargo test` **97/97 pass** (gồm 3 unit test socket Unix của `daemon_client`, `git` extended round-trip & remote URLs, `worktrees` create/nested/remove/force-delete round-trip, `fs` external import/drop/download transfer, và 88 unit test domain/storage/OS helpers) + `vitest run src/renderer/src/tauri-host/host-call-contract.test.ts --maxWorkers=2` **3/3 pass**.
- `cargo fmt --manifest-path native/orca-tauri/Cargo.toml --check`, `cargo clippy --manifest-path native/orca-tauri/Cargo.toml --all-targets -- -D warnings`, `oxlint src/renderer/src/tauri-host/namespaces/{git,worktrees,fs}.ts`, và `tc:web` → **pass**.
- `pnpm run build:tauri && pnpm run smoke:tauri` (packaged/release trên macOS): cả `tauri-smoke.html` (phủ `e2e`, `onboarding`, `pet`, `session`, `shell`, `fs`, `repos`, `projectGroups`, `folderWorkspaces`, `ui`, `app`, `cache`, `sparsePresets`, `workspaceSpace`, `keybindings`, `host:echo`) lẫn app desktop thật `index.html` (`rootChildren === 1`) đều trả `SMOKE OK`. _(Lưu ý: asset nhúng vào binary lúc `cargo build`, phải chạy `vite build` trước `cargo build` — `pnpm run build:tauri` tự làm điều này.)_

## Hoàn tất khi

- [x] Renderer không import Electron và không gọi IPC Electron trực tiếp.
- [x] Không còn preload Electron trong đường chạy Tauri.
- [x] Có contract test tự động giữa `hostCall` (TS) và `ROUTES` (Rust).
- [ ] 100/100 namespace trong `PreloadApi` được migrate hoàn tất hoặc loại bỏ có chủ đích (không còn `HostMethodNotMigratedError` trên luồng sản phẩm).
- [ ] Không còn `src/preload/` Electron và adapter tương thích sau F1.
