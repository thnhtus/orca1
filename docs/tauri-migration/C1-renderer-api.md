# C1 — Renderer API boundary (ĐANG LÀM — pilot xong)

## Việc cần làm

- [x] Tạo host API typed cho renderer (`src/renderer/src/tauri-host/`), thay thế preload hiện tại.
- [x] Tạo adapter runtime: `installTauriPreloadApiIfPresent()` — no-op khi chạy trên Electron/Web, chỉ cài `window.api` khi `window.__TAURI_INTERNALS__` có mặt; gọi từ đầu `src/renderer/src/main.tsx`.
- [x] Kênh event renderer ← host: `hostSubscribe`/`awaitHostEventRegistration` (`host-events.ts`), đã map `settings.onChanged` → `host:settings:changed` và `ui.onStateChanged` → `host:ui:stateChanged`.
- [ ] Di chuyển từng preload namespace sang host (mỗi PR giữ consumer render không đổi). Đã migrate (11/99): `platform.get`, `stats.getSummary`, `settings.get`/`getSync`, `ui.get`/`setDocument`/`getFeatureInteractionTelemetryBuckets`/`recordFeatureInteraction`, `onboarding.get`/`setDocument`, `keybindings` (get/reload/ensureFile/setAction — trọn namespace), `orcaProfiles.list`/`authStatus`, `app.getIdentity`/`getMacosUpgradeSupport`, `sparsePresets` (list/save/remove + `onChanged` — trọn namespace), `workspaceSpace.getCachedAnalysis`, `cache` (getGitHub/setGitHub — trọn namespace). Đăng ký theo file: `src/renderer/src/tauri-host/namespaces/*.ts` + `native/orca-tauri/src/domains/*.rs` tự được nhận; namespace chưa migrate reject `HostMethodNotMigratedError`.
- [ ] Di chuyển các namespace còn lại (88): toàn bộ `pty`, `fs`, `git`, `gh`/`gl`/`linear`/`jira`, `browser`, `shell`, `ssh`, `runtime*`, `workspaces`/`worktrees`, `updater`, `plugins`, `mobile`, v.v.
- [ ] Xóa preload export Electron ngay khi nhóm tương ứng không còn consumer.
- [ ] Validate input ở boundary; chuẩn hóa lỗi và retry/cancellation.
- [x] Test contract TS/Rust cho các API đã chuyển: `src/renderer/src/tauri-host/host-call-contract.test.ts` đối chiếu mọi `hostCall('<ns>.<method>')` với `pub const ROUTES` của Rust và bắt buộc mỗi prefix route có file namespace renderer.

## Thiết kế (định hướng, không stub)

## Hợp đồng thêm namespace (song song an toàn)

Mỗi namespace là **hai file mới**, không sửa file dùng chung — nhờ vậy nhiều agent làm song song không conflict:

1. Rust: `native/orca-tauri/src/domains/<name>.rs`
   ```rust
   use super::api::{to_host_value, Ctx, Routes};

   fn example_get(_ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
       to_host_value(serde_json::json!({ "ok": true }))
   }

   pub const ROUTES: Routes = &[("example.get", example_get)];
   ```
   `build.rs` quét thư mục `src/domains/*.rs` (và `<dir>/mod.rs`) và tự sinh `dispatch()` — không khai báo module ở đâu khác. Tên method trong `ROUTES` phải khớp `hostCall('<method>')` phía renderer. Tên trùng nhau giữa các file sẽ làm route đầu tiên thắng; giữ prefix = tên namespace.
2. Renderer: `src/renderer/src/tauri-host/namespaces/<name>.ts`

```ts
import type { NamespaceRegistration } from '../namespace-registry'

const registration: NamespaceRegistration = {
  namespace: 'example',
  members: { get: () => hostCall('example.get') },
  smoke: async () => ({ ok: (await hostCall<{ ok: boolean }>('example.get')).ok })
}

export default registration
```

`namespace-registry.ts` dùng `import.meta.glob` nên file tự xuất hiện trong `window.api`. `smoke` (tuỳ chọn) chạy trong `tauri-smoke.html` qua bridge-smoke và **phải read-only** (không ghi config/DB thật).

Quy tắc:

- Logic nghiệp vụ dùng chung với Electron đặt ở `src/shared/**` (như `keybindings`); Rust chỉ làm IO/native (file, sqlite, process, keychain) để hai host không lệch.
- Không sửa `Cargo.toml` khi chạy song song; cần crate mới thì báo lại để thêm một lần.
- Không xoá handler Electron ở giai đoạn C; Electron vẫn là runtime phát hành tới F1.
- Method chưa làm phải rơi vào `HostMethodNotMigratedError` (đừng trả default).

- Một cửa vào duy nhất: `host_call(method, params)` (command Rust). Namespace chưa migrate trả proxy reject `HostMethodNotMigratedError` — không bao giờ trả default, vì default sẽ giấu tính năng thiếu.
- `platform.get` / `settings.getSync` là sync trong contract preload → host inject `__ORCA_TAURI_PLATFORM__` và `__ORCA_TAURI_SETTINGS__` qua init script (lần load cửa sổ).
- `stats.getSummary` đọc đúng `orca-stats.json` (macOS: `$HOME/Library/Application Support/orca`) — trùng đường dẫn Electron dùng, tránh mất dữ liệu.
- `keybindings.*`: Rust chỉ đọc/ghi `~/.orca/keybindings.json` (`ORCA_KEYBINDINGS_PATH` để test) qua `keybindings.get` + `keybindings.setDocument`; parse/validate/conflict/snapshot/assembly nằm ở `src/shared/keybindings/` (`keybinding-document.ts`, `keybinding-write.ts`) dùng chung cho cả Electron và Tauri host — port sang Rust sẽ nhân đôi logic dễ lệch. `keybindings.setDocument` phát `host:keybindings:changed` giống broadcast của Electron để cửa sổ thứ hai không giữ phím cũ.
- `orcaProfiles.list`/`authStatus`: đọc `orca-profile-index.json` (fallback `.bak`, validate id theo `/^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/` vì id thành path segment), suy trạng thái auth theo `profile-cloud-auth-status.ts`. Giới hạn đã biết: session `electron-safe-storage-v1` (macOS keychain) chưa giải mã được bằng Rust → báo `reconnect-required` + `credentialError`, KHÔNG báo `connected` (D3 sẽ đọc keychain).
- `settings.get` và `ui.get` đọc trực tiếp bảng `profile_state_documents` trong `profiles/<activeProfileId>/profile-state.db` bằng `rusqlite` (bundled, `SQLITE_OPEN_READ_ONLY`, mở/đóng theo từng lệnh để không tranh lock với Electron). Namespace migrate một phần dùng `createMergedNamespaceProxy` — method chưa migrate vẫn reject `HostMethodNotMigratedError`.

## Bằng chứng (macOS, 2026-11-28 – 2026-11-29)

- `src/renderer/tauri-smoke.html` + `src/renderer/src/tauri-host/bridge-smoke.ts`: cài bridge trên trang thật, assert `platform.get()` (sync), `stats.getSummary()` (`host_call`), `pty.open()` reject `HostMethodNotMigratedError` → `SMOKE OK` (xem B1, mode `ORCA_TAURI_SMOKE=1`).
- `src/renderer/src/main.tsx` bootstrap thật: `installTauriPreloadApiIfPresent()` chạy, `window.api` tồn tại, `stats.getSummary` đọc đúng file thật, app render được → `SMOKE OK` (mode `ORCA_TAURI_SMOKE=app`). Lệnh + kết quả chi tiết ở [B1](B1-tauri-host.md).
- Slice `settings.get` + `ui.get` (2026-11-29): `pnpm exec vite build --config config/vite.tauri.config.ts` → `TAURI_CONFIG='{"build":{"devUrl":null}}' cargo build --release --manifest-path native/orca-tauri/Cargo.toml` → `node native/orca-tauri/scripts/smoke.mjs --release` trả `SMOKE OK` với `settingsKeys: 266`, `workspaceDir: "/Users/thanhtu1/orca/workspaces"`, `uiKeys: 120`, `activeView: "terminal"`, `settings.set` và `pty.open` reject `HostMethodNotMigratedError`.
- Event bus (2026-11-29): `hostSubscribe` + `awaitHostEventRegistration` trong `host-events.ts` chứng minh bằng round-trip event `host:echo` (payload `"event-ping"`); `settings.onChanged` và `ui.onStateChanged` đã map lên `host:settings:changed` / `host:ui:stateChanged`.

- Slice `onboarding.get` + `keybindings.get` (2026-11-30): `SMOKE OK` với `onboardingFlowVersion: 4`, `onboardingLastCompletedStep: 5`, `onboardingKeys: 12`, `keybindingsPath: "/Users/thanhtu1/.orca/keybindings.json"`, `keybindingsExists: false`, `keybindingDiagnostics: 0`; `keybindings.reload()` reject `HostMethodNotMigratedError`.
- Slice ghi `keybindings` (2026-11-30): `ensureFile()` tạo file user, `setAction({actionId: 'tab.newMarkdown', bindings: ['Mod+Shift+Alt+M']})` → `platformOverrides.darwin['tab.newMarkdown'] = ["Mod+Alt+Shift+M"]` (normalize đổi thứ tự), `setAction({bindings: null})` xoá override; `SMOKE OK` với `keybindingWriteRoundTrip: true`, `keybindingDiagnostics: 0`. Lưu ý build: asset nhúng vào binary lúc `cargo build` → phải `vite build` TRƯỚC `cargo build`.
- Slice `orcaProfiles.list` + `authStatus` (2026-11-30): `SMOKE OK` với `profileCount: 1`, `activeProfileId: "local-default"`, `multiProfileUi: false`, `authState: "reconnect-required"`, `authCredentialError: "The saved Orca account session is sealed by the Electron build. Sign in again on this host."`; `orcaProfiles.createLocal()` reject `HostMethodNotMigratedError`.

- Slice `sparsePresets` (2026-12-02): store là domain `sparsePresetsByRepo` trong `profile-state.db` (`Record<repoId, SparsePreset[]>`). Rust `native/orca-tauri/src/domains/sparse_presets.rs` giữ nguyên hợp đồng Electron: `Repo "<id>" not found` (không có repo trong domain `repos`), lỗi validate trả `{errorCode, error}` như `SPARSE_PRESET_FAILURE_COPY` chứ không throw, `createdAt` giữ khi update, id mới = UUIDv4 (`getrandom`, thêm direct dep 1 dòng trong `Cargo.toml`), phát `host:sparsePresets:changed`. Hai khác biệt có chủ đích: (a) sort theo `name` làm ở renderer (`localeCompare` = ICU, Rust không tái tạo được), (b) read-modify-write bảo vệ bằng `Mutex` tiến trình thay vì revision fence, vì `profile_state_meta.revision` là bộ đếm chung nên fence sẽ báo conflict giả khi domain khác ghi. Gap: chưa có `assertWslMoveProjectWritable` (fence WSL-move của Electron) — chờ D1/D3.

- Slice `ui` write-path + `onboarding.update` (2026-12-02): Rust `ui.setDocument` ghi hai domain `ui` + `featureInteractionTelemetryBuckets` trong một `host_call`, phát `host:ui:stateChanged`; `onboarding.setDocument` ghi domain `onboarding` qua `write_profile_state_domain` rồi trả state đã normalize. Renderer dùng `applyPersistedUIUpdate` và `recordFeatureInteractionCounts` từ `src/shared/**` (không lặp logic). `src/main/persistence/applying-settings/onboarding-normalization.ts` chuyển sang `src/shared/onboarding/onboarding-normalization.ts` để cả hai host dùng chung.
- Slice `workspaceSpace.getCachedAnalysis` (2026-12-03): Rust `native/orca-tauri/src/domains/workspace_space.rs` đọc `orca-workspace-space-analysis.json` trong thư mục profile (`profiles/<id>/`, lấy qua `storage::profile_storage_dir`), giữ nguyên `SNAPSHOT_VERSION = 2` + `isPersistableWorktreeRow`; mọi lỗi đọc/parse trả `null` như Electron (`readWorkspaceSpaceAnalysisSnapshot` nuốt lỗi để rescan thay vì mất UI). 14 member còn lại của namespace vẫn reject `HostMethodNotMigratedError`.

- Slice `cache` (2026-12-03): Electron cố ý giữ `githubCache` NGOÀI profile state (`getDurableState()` bỏ key này) và ghi vào sidecar `orca-github-cache.db` (3 phút debounce). Host Rust (`native/orca-tauri/src/domains/cache.rs`) ghi nó thành một domain `githubCache` trong `profile-state.db` vì renderer coi cache là dữ liệu vứt được: `store/github/github.ts` bọc `cache.getGitHub()` trong try/catch và `store/github/cache/cache-persistence.ts` gọi `setGitHub` không await (debounce 1s). `cache.setGitHub` chuẩn hoá về đúng hai nhánh `pr`/`issue` (thiếu → `{}`, sai kiểu → lỗi), bỏ qua ghi khi payload không đổi để mỗi vòng poll không bump revision, và không phát event (renderer không subscribe). Khác biệt có chủ đích: không port `KeyedJsonRowCache` (schema `seq`/receipt legacy) — cache không cần parity đó.

## Bằng chứng đã có

- Smoke bridge (`tauri-smoke.html`, `ORCA_TAURI_SMOKE` tuỳ chế độ): xác minh `platform.get`, `stats.getSummary`, `settings.get`/`getSync`, `ui.get`, `onboarding.get`, `keybindings.get`, `orcaProfiles.list`/`authStatus`, `workspaceSpace.getCachedAnalysis`, event `host:echo`, và reject “chưa migrate” theo `HostMethodNotMigratedError`.
- Contract test sau slice `workspaceSpace` (2026-12-03): `pnpm exec vitest run src/renderer/src/tauri-host/host-call-contract.test.ts --maxWorkers=2` → 1 file / 2 test pass; `pnpm tc:web` sạch.
- Smoke app thật (`ORCA_TAURI_SMOKE=app`, entry `index.html` → `src/renderer/src/main.tsx`, build `out/tauri`): báo `rootChildren===1` sau khi bridge cài `window.api` (packaged/release).

## Hoàn tất khi

- Renderer không import Electron và không gọi IPC Electron. ✔ (không import Electron ở `src/renderer`)
- Không còn preload Electron trong đường chạy Tauri. ✔ (bridge Tauri cài `window.api` riêng; `src/preload` vẫn tồn tại cho Electron)
- API host có schema và tests. ✔ (contract test `host-call-contract.test.ts` giữ `hostCall` ↔ `ROUTES`; smoke bridge phủ `platform`/`stats`/`settings`/`ui`/`onboarding`/`keybindings`/`orcaProfiles`/`app`)
- Không còn adapter Electron compatibility trong sản phẩm. (chưa — còn `src/preload/`; xóa dần theo namespace khi migrate xong)
