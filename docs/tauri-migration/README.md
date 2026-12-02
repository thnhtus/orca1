# Electron → Tauri + Rust: migration work plan

**Đích:** loại bỏ hoàn toàn Electron. Không giữ Electron runtime, fallback hay preload tương thích trong sản phẩm cuối. Kế hoạch và các work item dưới đây là tài liệu điều phối; hoàn thành từng đợt phải được xác nhận bằng kiểm chứng thực tế.

## Hiện trạng sơ bộ

- Electron main: `src/main` (163 thư mục con ở lần khảo sát), preload: `src/preload` (244 file TS), renderer: `src/renderer`.
- Tìm kiếm thô cho thấy hơn 1.000 chỗ đăng ký `ipcMain.handle`/`ipcMain.on`, 734 file `src/main` import Electron. Đây là số liệu grep, không phải inventory đã khử trùng lặp.
- Rust native crates đã có trong `native/`; Tauri host đặt tại `native/orca-tauri/` (không phải `src-tauri/` ở root: `check-root-directory-entries` chặn entry mới ở root). Xem [B1](B1-tauri-host.md).
- Build hiện tại phụ thuộc `electron.vite.config.ts`, script `dev`, `build:electron-vite`, `build:desktop` và pipeline release trong `package.json`.

## Nguyên tắc và điều kiện chung

1. Chia theo miền sản phẩm, contract và dependency; không tạo một IPC bridge khổng lồ.
2. Giữ renderer/UI trước; chuyển host capability và backend theo từng work item. Chỉ viết lại logic TypeScript bằng Rust khi có lý do rõ (native access, security, performance, process lifecycle).
3. Không cho phép hoàn thành một work item nếu còn consumer Electron chưa được chuyển hoặc xóa.
4. Kiểm tra macOS, Windows, Linux theo ma trận hỗ trợ hiện hành; ghi rõ ngoại lệ nền tảng.
5. Bảo toàn DB, config, secrets và workspace khi nâng cấp. Mọi thao tác dữ liệu phải có đường phục hồi.
6. Không cutover nếu tính năng bắt buộc thiếu parity, packaging/update chưa đạt, hoặc chưa có xác nhận nâng cấp dữ liệu.

## Các đợt

| Đợt | Tên                              | Work item                                                                                               |
| --- | -------------------------------- | ------------------------------------------------------------------------------------------------------- |
| A   | Inventory và kiến trúc đích      | [A1](A1-inventory.md), [A2](A2-architecture.md)                                                         |
| B   | Tauri host và build nền tảng     | [B1](B1-tauri-host.md), [B2](B2-build-ci.md)                                                            |
| C   | Renderer boundary và IPC         | [C1](C1-renderer-api.md), [C2](C2-ipc-domains.md)                                                       |
| D   | Chuyển backend/native theo miền  | [D1](D1-os-shell.md), [D2](D2-process-terminal.md), [D3](D3-data-security.md), [D4](D4-integrations.md) |
| E   | Packaging, migration dữ liệu, QA | [E1](E1-packaging.md), [E2](E2-data-upgrade.md), [E3](E3-qa-security.md)                                |
| F   | Cutover và xóa Electron          | [F1](F1-cutover-removal.md)                                                                             |

## Hiệu năng

Xem [performance-findings.md](performance-findings.md) để biết các hotspot nghi vấn, bằng chứng scan, giới hạn kết luận và kế hoạch profiling baseline trước/sau Tauri. Báo cáo này là static scan; chưa chứng minh runtime bottleneck.

## Trạng thái

| Work item       | Trạng thái                                                                                  |
| --------------- | ------------------------------------------------------------------------------------------- |
| A1 inventory    | ĐANG LÀM — snapshot tĩnh xong, chưa đối chiếu semantic                                      |
| A2 architecture | DONE (ADR 0001–0003)                                                                        |
| B1 Tauri host   | ĐANG LÀM — host chạy + smoke OK trên macOS (packaged); còn lifecycle/logging, Windows/Linux |
| C1 renderer API | ĐANG LÀM — 11/99 namespace migrate, đăng ký theo file; còn xóa preload                      |
| B2, C2, D1–D4   | TODO                                                                                        |
| E1–E3, F1       | TODO                                                                                        |

### Tiến độ migrate namespace (C1/C2)

Đã chạy dưới Tauri host (renderer thật, macOS): `platform.get`, `stats.getSummary`, `settings.get`/`getSync`, `ui.get`/`setDocument`/`getFeatureInteractionTelemetryBuckets`/`recordFeatureInteraction`, `onboarding.get`/`setDocument`, `keybindings` (get/reload/ensureFile/setAction), `orcaProfiles.list`/`authStatus`, `app.getIdentity`/`getMacosUpgradeSupport`, `sparsePresets.list`/`save`/`remove`, `workspaceSpace.getCachedAnalysis`, `cache.getGitHub`/`setGitHub`, event `settings.onChanged` + `ui.onStateChanged` + `sparsePresets.onChanged`. Mọi namespace khác reject `HostMethodNotMigratedError` — không trả default.

Ghi chú parity `sparsePresets`: bản Rust không tái hiện `assertWslMoveProjectWritable` (fence chuyển repo sang WSL nằm trong userData của Electron) — ghi nhận là gap, xử lý khi D1/D3 chuyển WSL move sang host.

Contract renderer↔Rust được giữ bằng test `src/renderer/src/tauri-host/host-call-contract.test.ts` (mọi `hostCall('<ns>.<method>')` phải có route trong `ROUTES`, và mỗi prefix route phải có file namespace đăng ký).

Đăng ký namespace theo file (song song an toàn): Rust `native/orca-tauri/src/domains/<name>.rs` export `pub const ROUTES`, renderer `src/renderer/src/tauri-host/namespaces/<name>.ts` export default `NamespaceRegistration`. `build.rs` và `import.meta.glob` tự nhận file mới — xem hợp đồng ở [C1](C1-renderer-api.md#hợp-đồng-thêm-namespace-song-song-an-toàn).

Chỉ cập nhật thành `DONE` kèm liên kết commit/evidence và lệnh kiểm tra đã chạy. Thứ tự phụ thuộc: A → B → C; D chạy theo dependency của inventory; E sau các miền bắt buộc; F cuối cùng.
