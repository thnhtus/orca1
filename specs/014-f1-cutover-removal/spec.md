# Feature Specification: F1 — Cutover và xóa Electron hoàn toàn

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: TODO (0%) — bị chặn bởi hard gate: B1, B2, C1, C2, D1–D4 hoàn tất; E1, E2, E3 DONE với 0 P0 blocker.

**Input**: Work item F1 trong `docs/tauri-migration/F1-cutover-removal.md`.

## Ngữ cảnh

Đây là work item cuối: chuyển phát hành mặc định sang Tauri, theo dõi ổn định, rồi **xóa hoàn toàn** Electron khỏi mã nguồn, cấu hình, dependency và CI (theo ADR 0001).

Electron surface hiện tại cần xóa: `src/main` 12.415 file TS (735 import `electron`, 1.035 IPC handler), `src/preload` 244 file (gồm 100 namespace + 8 preload phụ), `electron.vite.config.ts`, các script Electron trong `config/scripts/{desktop-build,desktop-distribution,electron-installation}/`, các workflow `*-mac-build.yml`/`dev-channel-win-*.yml`/`e2e.yml` bản Electron, và dependency `electron`, `electron-vite`, `electron-builder`, `electron-updater`, `@electron/osx-sign`, `@electron/rebuild`, `@electron-toolkit/tsconfig`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Bản Tauri phát hành theo từng kênh trước khi bỏ Electron (Priority: P1)

Nhóm vận hành phát hành Tauri trên kênh nội bộ (`hourly`/`daily`/`dev`) trước, theo dõi ổn định, rồi mở `stable` theo tỷ lệ 10% → 50% → 100%.

**Why this priority**: Bỏ Electron ngay mọi kênh là rủi ro cực lớn; rollout theo tỷ lệ cho phép phát hiện lỗi sớm và dừng được.

**Independent Test**: Kiểm tra manifest/telemetry từng kênh; xác nhận tỷ lệ rollout tăng theo kế hoạch và `HostMethodNotMigratedError` = 0.

**Acceptance Scenarios**:

1. **Given** bản Tauri đã trên kênh nội bộ, **When** theo dõi cửa sổ ổn định, **Then** crash rate và lỗi migration trong ngưỡng, `HostMethodNotMigratedError` = 0.
2. **Given** tỷ lệ `stable` đạt 100%, **When** kết thúc F1.1, **Then** auto-update `Electron → Tauri` đã chạy thực tế cho người dùng thật (có số liệu).

---

### User Story 2 - Repo không còn dependency hay cấu hình Electron (Priority: P1)

Kỹ sư clone repo, tìm "electron" trong `package.json`, `pnpm-lock.yaml`, `src/`, `config/`, `.github/` và không thấy gì (ngoài tài liệu lịch sử có chủ đích).

**Why this priority**: Còn dependency Electron nghĩa là mục tiêu "loại bỏ hoàn toàn Electron" chưa đạt và CI vẫn phải cài runtime nặng.

**Independent Test**: `rg -i "from ['\"]electron['\"]|electron-vite|electron-builder|electron-updater" src config package.json .github` → 0 kết quả (trừ `docs/tauri-migration/`).

**Acceptance Scenarios**:

1. **Given** F1.2 hoàn tất, **When** grep dependency, **Then** 0 package `electron*`, `node-pty`, `ssh2` trong `package.json`/`pnpm-lock.yaml`.
2. **Given** F1.3 hoàn tất, **When** grep `src/`, **Then** 0 `import ... from 'electron'`, 0 `src/preload/`.

---

### User Story 3 - Contract type `PreloadApi` được giữ cho renderer (Priority: P2)

Sau khi xóa `src/preload`, renderer vẫn có type contract đầy đủ (đã di chuyển sang `src/shared/` hoặc `src/renderer/src/host-api/`), nên build TypeScript không gãy.

**Why this priority**: Xóa preload mà không di chuyển type sẽ phá vỡ hàng nghìn call site ngay lập tức.

**Independent Test**: Xóa `src/preload/api-types.ts` (theo kế hoạch), build renderer + web + mobile thành công.

**Acceptance Scenarios**:

1. **Given** `PreloadApi` đã chuyển chỗ, **When** `tc:web` + build chạy, **Then** 0 lỗi type.
2. **Given** renderer dùng adapter web, **When** build web/mobile, **Then** vẫn pass (không phụ thuộc `src/preload`).

---

### User Story 4 - CI và tài liệu nói về quy trình Tauri, không còn Electron (Priority: P2)

Kỹ sư mới đọc `AGENTS.md`/`README.md`/`CONTRIBUTING.md`, chạy `pnpm dev` và được hướng dẫn quy trình Tauri.

**Why this priority**: Tài liệu lỗi thời làm người mới chạy đúng lệnh Electron và gặp lỗi mơ hồ.

**Independent Test**: Làm theo README từ repo sạch, chạy dev/build/test thành công mà không cài Electron.

**Acceptance Scenarios**:

1. **Given** clone repo sạch, **When** làm theo `README.md`, **Then** `pnpm dev`/`pnpm build:desktop`/`pnpm test:e2e` chạy Tauri thành công.
2. **Given** `AGENTS.md` cập nhật, **When** đọc, **Then** không còn hướng dẫn dùng Electron.

### Edge Cases

- Native addon còn consumer ngoài Electron (ví dụ `native/*` dùng cho CLI) → giữ, chỉ xóa cái không còn dùng.
- Test harness cũ tham chiếu `src/preload` → phải cập nhật trong cùng PR xóa, nếu không CI gãy.
- `.github/workflows` còn workflow Electron nhưng vô hại → vẫn phải xóa/ thay để đạt "0 tham chiếu".
- `check:runtime-electron-ratchet` phải được thay bằng ratchet mới hoặc xóa cùng lúc (không để script trỏ vào thứ đã xóa).
- Bản Electron cuối cùng vẫn nên có tag/branch lưu trữ để hỗ trợ khôi phục (chính sách downgrade).
- `docs/tauri-migration/` được phép giữ nhắc "electron" như tài liệu lịch sử — phải loại khỏi phạm vi grep.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Phát hành Tauri MUST đi qua kênh nội bộ trước, rồi `stable` theo tỷ lệ tăng dần.
- **FR-002**: Theo dõi MUST gồm crash rate, lỗi migration, lỗi kết nối PTY/Git/SSH, và tỷ lệ `HostMethodNotMigratedError` (phải = 0).
- **FR-003**: `package.json`/`pnpm-lock.yaml` MUST không còn `electron`, `electron-vite`, `electron-builder`, `electron-updater`, `@electron/osx-sign`, `@electron/rebuild`, `@electron-toolkit/tsconfig`, `node-pty`, `ssh2` (nếu không còn dùng).
- **FR-004**: MUST xóa `electron.vite.config.ts`, `config/scripts/electron-installation/`, script chỉ-Electron trong `config/scripts/desktop-build/` và `desktop-distribution/`, cùng script `build:electron-vite`/`ensure:electron-runtime`.
- **FR-005**: Script chính `dev`, `build:desktop`, `test:e2e` MUST trỏ thẳng Tauri.
- **FR-006**: MUST xóa toàn bộ `src/preload/` (gồm `index.ts`, `api/*`, 8 preload phụ) và di chuyển `PreloadApi` type sang `src/shared/` hoặc `src/renderer/src/host-api/`.
- **FR-007**: MUST xóa mọi nhánh `isElectron`/adapter tương thích Electron trong `src/renderer/` và `src/shared/`.
- **FR-008**: MUST xóa mã `src/main/` chỉ phục vụ Electron host (735 file import electron + 1.035 IPC handler) và native addon không còn consumer.
- **FR-009**: MUST xóa/thay workflow Electron (`adhoc-mac-build.yml`, `daily-mac-build.yml`, `hourly-mac-build.yml`, `release-mac-build.yml`, `dev-channel-win-*.yml`, `e2e.yml` bản Electron, `check:runtime-electron-ratchet`).
- **FR-010**: MUST cập nhật `AGENTS.md`, `README.md`, `.github/CONTRIBUTING.md` và docs sang quy trình Tauri.
- **FR-011**: MUST chạy quét tồn dư Electron toàn repo → 0 kết quả (ngoài `docs/tauri-migration/`).
- **FR-012**: MUST chạy full build + unit test + E2E smoke trên bản clone sạch ở 3 OS.
- **FR-013**: Kết quả F1.5 (commit SHA + log lệnh kiểm chứng) MUST được ghi vào `docs/tauri-migration/README.md`.

### Key Entities

- **RolloutStage**: channel, percentage, start date, metrics window, verdict.
- **RemovalUnit**: path/pattern, kind (dependency/config/source/workflow/doc), owner, PR link.
- **VerificationRun**: OS, commands run, result, commit SHA, evidence path.
- **RatchetRule**: rule name, scope, replacement (or removal note).

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 0 package `electron*`, 0 `src/preload/`, 0 `electron.vite.config.ts`, 0 `import 'electron'` trong source/config/scripts/CI (ngoài docs lịch sử).
- **SC-002**: Bản phát hành Tauri là bản duy nhất trên mọi kênh và mọi OS; 0 fallback Electron.
- **SC-003**: Full build + unit + golden E2E smoke pass trên clone sạch ở macOS, Windows, Linux (3/3).
- **SC-004**: `HostMethodNotMigratedError` rate = 0 trong cửa sổ ổn định trước cutover 100%.
- **SC-005**: 100% tài liệu dev (`AGENTS.md`, `README.md`, `CONTRIBUTING.md`) hướng dẫn quy trình Tauri, 0 nhắc Electron như runtime.
- **SC-006**: Commit SHA + log lệnh kiểm chứng F1.5 được lưu trong `docs/tauri-migration/README.md`.

## Assumptions

- Hard gate đã đạt: B1/B2/C1/C2/D1–D4 DONE, E1/E2/E3 DONE với 0 P0 blocker.
- Electron bản cuối có tag/branch lưu trữ để hỗ trợ khôi phục theo chính sách downgrade (E2).
- `native/*` crate còn dùng cho CLI/`orcad` không bị xóa cùng Electron.
- Việc xóa `src/main` diễn ra theo từng PR nhỏ có CI xanh, không một PR khổng lồ.
