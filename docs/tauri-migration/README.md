# Electron → Tauri + Rust: migration work plan

**Đích:** loại bỏ hoàn toàn Electron. Không giữ Electron runtime, fallback hay preload tương thích trong sản phẩm cuối. Kế hoạch và các work item dưới đây là tài liệu điều phối; hoàn thành từng đợt phải được xác nhận bằng kiểm chứng thực tế.

## Hiện trạng thực tế (cập nhật 2026-12-03)

- **Electron surface:** `src/main` (~163 thư mục con, 735 file import Electron), `src/preload` (244 file TS + 8 preload phụ cho browser/plugin/doc-preview), `src/renderer` (0 import Electron — toàn bộ đi qua `window.api: PreloadApi`).
- **Inventory tĩnh ([inventory/summary.json](inventory/summary.json)):** 1.035 chỗ đăng ký `ipcMain.handle`/`ipcMain.on`, 977 channel unique (47 dynamic). Contract `PreloadApi` ([`src/preload/api-types.ts`](../../src/preload/api-types.ts)) có **100 top-level keys** (~1.300+ members).
- **Tauri host:** đặt tại `native/orca-tauri/` (cùng 18 native crate/tool khác trong `native/`, không đặt `src-tauri/` ở root vì `check-root-directory-entries`).
- **Build hiện tại:** Electron build dùng `electron.vite.config.ts`, `electron-builder`, `electron-updater`; Tauri build có `config/vite.tauri.config.ts` → `out/tauri`, scripts `dev:tauri:web` / `build:tauri` / `test:tauri` / `lint:tauri` / `smoke:tauri` trong `package.json` và workflow `.github/workflows/tauri-check.yml`.

## Nguyên tắc và điều kiện chung

1. Chia theo miền sản phẩm, contract và dependency; không tạo một IPC bridge khổng lồ.
2. Giữ renderer/UI trước; chuyển host capability và backend theo từng work item. Logic nghiệp vụ dùng chung đặt ở `src/shared/**`; chỉ viết Rust cho native access, security, performance, IO và process lifecycle.
3. Không cho phép hoàn thành một work item nếu còn consumer Electron chưa được chuyển hoặc xóa.
4. Kiểm tra macOS, Windows, Linux theo ma trận hỗ trợ hiện hành; ghi rõ ngoại lệ nền tảng.
5. Bảo toàn DB, config, secrets và workspace khi nâng cấp. Mọi thao tác dữ liệu phải có đường phục hồi.
6. Không cutover nếu tính năng bắt buộc thiếu parity, packaging/update chưa đạt, hoặc chưa có xác nhận nâng cấp dữ liệu.

## Bản đồ các đợt và thứ tự phụ thuộc

```text
A1 (Inventory) + A2 (ADR — DONE)
   └─▶ B1 (Tauri host) ──▶ B2 (Build & CI đa nền tảng)
          └─▶ C1 (Renderer API boundary) ──▶ C2 (Chuyển IPC theo domain)
                 ├─▶ D1 (OS shell, window, menu, tray, clipboard, permissions)
                 ├─▶ D2 (Process, terminal, PTY, shell, WSL, provider-exec)
                 ├─▶ D3 (DB, profile-state, secrets/keychain, filesystem)
                 └─▶ D4 (Git, SSH, remote/orcad, browser, integrations, plugins)
                        └─▶ E1 (Packaging/signing/updater) + E2 (Data upgrade) + E3 (QA/Security/Perf)
                               └─▶ F1 (Cutover & xóa hoàn toàn Electron)
```

## Bảng trạng thái các work item

| Đợt | Work item                                         | Trạng thái   | Tiến độ & điểm nghẽn chính                                                                                                                                                                                   |
| --- | ------------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| A   | [A1 — Inventory](A1-inventory.md)                 | **ĐANG LÀM** | Snapshot tĩnh + bảng 100 namespace xong; còn đối chiếu semantic, preload phụ (browser/plugin), owner & parity matrix.                                                                                        |
| A   | [A2 — Kiến trúc](A2-architecture.md)              | **DONE**     | ADR 0001–0003 đã chốt.                                                                                                                                                                                       |
| B   | [B1 — Tauri host](B1-tauri-host.md)               | **ĐANG LÀM** | Host chạy + smoke OK trên macOS (packaged), đã có port dev `5291`, panic hook, userData 3 OS, window events; còn logging đầy đủ, single-instance, kiểm chứng Windows & Linux.                                |
| B   | [B2 — Build & CI](B2-build-ci.md)                 | **ĐANG LÀM** | Đã thêm scripts Tauri trong `package.json`, `rust-toolchain.toml`, `scripts/build.mjs`, và `.github/workflows/tauri-check.yml` 3 OS; chờ CI run + tách release workflows.                                    |
| C   | [C1 — Renderer API](C1-renderer-api.md)           | **ĐANG LÀM** | Hạ tầng bridge + auto-register + contract test xong; **22/100** namespace đã chạm (**7 full, 15 partial**; 105 members / 85 Rust routes).                                                                    |
| C   | [C2 — IPC domains](C2-ipc-domains.md)             | **ĐANG LÀM** | Đã chuyển file IO/SQLite, `fs` core + search (14), `session` R/W (5), window/shell/clipboard, catalog, `git` (19), `worktrees` (3) (~9% IPC); chưa xóa handler Electron.                                     |
| D   | [D1 — OS shell & window](D1-os-shell.md)          | **ĐANG LÀM** | Đã có window controls/events, OS shell (`os_shell.rs`, `keybindings` 7/7, `shell` 5/15), text clipboard (`os_clipboard.rs`) & `app` lifecycle; còn menu/tray, dialog, notifications, TCC.                    |
| D   | [D2 — Process & PTY](D2-process-terminal.md)      | **ĐANG LÀM** | Đã chốt [ADR 0004](ADR-0004-pty-daemon.md) (Rust daemon client → `orca-pty-daemon`) & tạo `daemon_client.rs` liveness probe; còn implement framed RPC client, `pty` (66), `wsl*`, `emulator`.                |
| D   | [D3 — Data & security](D3-data-security.md)       | **ĐANG LÀM** | Đã có SQLite WAL + `allowed_local_fs_roots`, `fs` sandbox + `listFiles` + `search` + `readFileChunk` (14/42), `session` R/W (5/10), `settings` (5/10); còn `fs` watch, `aiVault`, keychain.                  |
| D   | [D4 — Integrations & browser](D4-integrations.md) | **ĐANG LÀM** | Đã có catalog (`repos` 2/22, `projectGroups` 1/11, `folderWorkspaces` 1/5), `git` (19/51: status/diff/stage/commit/fetch/push/pull/refs/history/blame), `worktrees` (3/37); còn `ssh`, `browser`, `plugins`. |
| E   | [E1 — Packaging & updater](E1-packaging.md)       | **TODO**     | Installer macOS/Win/Linux, signing/notarization, Tauri updater thay `electron-updater`.                                                                                                                      |
| E   | [E2 — Data upgrade](E2-data-upgrade.md)           | **TODO**     | Upgrade path từ Electron userData/keychain/DB, backup & rollback.                                                                                                                                            |
| E   | [E3 — QA, security & perf](E3-qa-security.md)     | **TODO**     | Golden E2E journeys trên Tauri, security audit capabilities/CSP, benchmark theo [performance-findings.md](performance-findings.md).                                                                          |
| F   | [F1 — Cutover & removal](F1-cutover-removal.md)   | **TODO**     | Phát hành mặc định Tauri, xóa sạch `electron*`, `src/preload`, `electron.vite.config.ts`.                                                                                                                    |

## Tiến độ migrate namespace (C1/C2 — đối chiếu code 2026-12-03)

- **Tổng mặt bằng:** **100** top-level keys trong [`src/preload/api-types.ts`](../../src/preload/api-types.ts) · **85** Rust routes trong `native/orca-tauri/src/domains/*.rs` · **105** members đã nối trong `src/renderer/src/tauri-host/namespaces/*.ts`.
- **Hoàn tất 100% members (7/100):**
  - `platform` (1/1), `stats` (1/1), `sparsePresets` (4/4*), `cache` (2/2), `onboarding` (3/3), `e2e` (1/1), `keybindings` (7/7).
- **Đã làm một phần (15/100):**
  - `settings` (5/10), `orcaProfiles` (2/21), `app` (6/31), `workspaceSpace` (1/18), `ui` (19/147), `pet` (2/4), `appIcon` (1/3), `shell` (5/15), `session` (5/10), `fs` (14/42), `repos` (2/22), `projectGroups` (1/11), `folderWorkspaces` (1/5), `git` (19/51), `worktrees` (3/37).
- **Chưa bắt đầu (78/100):** toàn bộ reject `HostMethodNotMigratedError` (không trả default). Xem bảng đầy đủ tại [namespace-inventory.md](namespace-inventory.md).

### Ưu tiên ngắn hạn đề xuất (unblock song song)

1. **Sửa nhanh / đóng gọn C1 nhỏ:** nối `keybindings.onChanged`, `onboarding.getChatUiLaunchTipVariant`, `settings.set`, `appIcon`, `pet`, `folderWorkspaces`, `workspacePorts`, `localhostWorktreeLabels`, `projectGroups`, `repos`/`projects` read-only.
2. **Dựng lưới bảo vệ sớm (B1 + B2):** thêm `package.json` scripts (`tauri:build`, `tauri:check`, `tauri:smoke`) và CI compile/test trên macOS + Windows + Linux để chặn regression đa nền tảng ngay từ đầu.
3. **Spike sớm các blocker kiến trúc (D1–D4):** viết ADR + PoC cho **D2 (PTY/terminal)**, **D3 (keychain/safeStorage + SQLite concurrency)** và **D4 (browser guest view / webview architecture)** trước khi mở rộng migrate hàng loạt.

## Hiệu năng

Xem [performance-findings.md](performance-findings.md) để biết các hotspot nghi vấn, bằng chứng scan, giới hạn kết luận và kế hoạch profiling baseline trước/sau Tauri.

## Quy ước cập nhật tài liệu

- Chỉ cập nhật một work item thành `DONE` kèm commit SHA/evidence và lệnh kiểm tra đã chạy.
- Mọi thay đổi namespace phải giữ pass:
  - `pnpm exec vitest run src/renderer/src/tauri-host/host-call-contract.test.ts --maxWorkers=2`
  - `cargo test --manifest-path native/orca-tauri/Cargo.toml`
