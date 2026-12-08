# Feature Specification: B2 — Build & CI trên Tauri

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — scripts + workflow đã có; chờ CI xanh 3 OS, tách release workflow, và xác nhận wiring `check:changed`.

**Input**: Work item B2 trong `docs/tauri-migration/B2-build-ci.md`.

## Ngữ cảnh

Đã có script `dev:tauri:web`, `build:tauri:web`, `build:tauri`, `test:tauri`, `lint:tauri`, `smoke:tauri`; `native/orca-tauri/scripts/build.mjs`; `native/orca-tauri/rust-toolchain.toml` (rustfmt + clippy); `.github/workflows/tauri-check.yml` matrix `ubuntu-24.04`/`macos-15`/`windows-2025` với `Swatinem/rust-cache@v2`, `cargo fmt`/`clippy`/`test`, contract test, `tc:web`, packaged build.

Đã xác nhận wiring tồn tại (dù README còn ghi là chưa): `config/scripts/preflight/changed-checks/check-changed-selection.mjs:94-95` có entry `{ name: 'tauri host and bridge contract', args: ['native/orca-tauri/scripts/check-tauri.mjs'], inputs: ['native/orca-tauri/', 'src/renderer/src/tauri-host/'] }`. `native/orca-tauri/scripts/check-tauri.mjs` chạy 4 bước: `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, và `vitest src/renderer/src/tauri-host/host-call-contract.test.ts --maxWorkers=2`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Kỹ sư sửa mã Rust và được kiểm tra tự động trước khi push (Priority: P1)

Kỹ sư sửa `native/orca-tauri/src/domains/rate_limits.rs`, chạy `pnpm check:changed`; gate tự chạy cargo fmt/clippy/test + contract test mà không phải nhớ lệnh.

**Why this priority**: Nếu gate không bắt thay đổi Rust, mọi PR Rust có thể làm gãy CI sau khi merge.

**Independent Test**: Sửa một file `.rs`, chạy `pnpm check:changed` và xác nhận bước "tauri host and bridge contract" xuất hiện trong danh sách chạy.

**Acceptance Scenarios**:

1. **Given** chỉ `native/orca-tauri/**` bị sửa, **When** chạy `pnpm check:changed`, **Then** `check-tauri.mjs` chạy (fmt/clippy/test/contract).
2. **Given** chỉ `src/renderer/src/tauri-host/**` bị sửa, **When** chạy gate, **Then** contract test chạy.

---

### User Story 2 - PR có CI xanh trên cả 3 OS trước khi merge (Priority: P1)

Reviewer mở PR, thấy `tauri-check.yml` xanh trên macOS, Windows 11, Linux; không phải tự chạy build từng OS.

**Why this priority**: Chính là điều kiện duy nhất chứng minh "chạy được 3 OS" mà không cần máy thật cho mọi PR.

**Independent Test**: Mở một PR chạm `native/orca-tauri/`, xem kết quả 3 job matrix đều xanh.

**Acceptance Scenarios**:

1. **Given** PR chạm host Rust, **When** CI chạy, **Then** 3 job (`ubuntu-24.04`, `macos-15`, `windows-2025`) pass.
2. **Given** có bước smoke headless, **When** CI chạy, **Then** smoke chạy ẩn và không steal focus.

---

### User Story 3 - Build CLI/orcad/web/mobile không phải cài Electron (Priority: P2)

Kỹ sư chỉ muốn build CLI hoặc web không phải tải Electron binary; thời gian CI không bị đội vì phụ thuộc chéo.

**Why this priority**: Phụ thuộc chéo làm chậm CI và ngăn việc xóa Electron ở F1.

**Independent Test**: Trên máy không có cache Electron, chạy script build `cli`/`orcad`/`web`/`mobile` và xác nhận không tải `electron`.

**Acceptance Scenarios**:

1. **Given** môi trường sạch không có Electron, **When** chạy `workspace-package-build`, `cli-build`, `orcad-distribution`, `web-build`, `mobile-web-app`, **Then** không script nào kéo `electron`/`ensure:electron-runtime`.

---

### User Story 4 - Có skeleton workflow release/E2E tương ứng Electron (Priority: P3)

Khi tới E1/E3, nhóm release có sẵn khung workflow Tauri tương ứng từng workflow Electron hiện hành.

**Why this priority**: Không có bảng đối chiếu thì dễ bỏ sót một kênh phát hành khi cutover.

**Independent Test**: Mở bảng đối chiếu, mỗi workflow Electron có dòng Tauri tương ứng (hoặc ghi lý do bỏ).

**Acceptance Scenarios**:

1. **Given** danh sách workflow Electron (`adhoc-mac-build.yml`, `daily-mac-build.yml`, `hourly-mac-build.yml`, `release-mac-build.yml`, `dev-channel-win-build.yml`, `dev-channel-win-publish.yml`, `e2e.yml`, `win-update-e2e.yml`), **When** hoàn tất B2.4, **Then** mỗi workflow có skeleton Tauri hoặc quyết định bỏ kèm lý do.

### Edge Cases

- `cargo test` trên Windows cần đường dẫn/encoding khác; CI matrix phải bắt được lỗi này, không chỉ macOS.
- Rust cache có thể che lỗi `clippy -D warnings` nếu cache không invalidate; cần xác nhận bằng một commit sửa có chủ đích.
- `pnpm check:changed` dùng cache "pass" — đừng rerun "cho chắc" (theo AGENTS.md).
- Contract test phụ thuộc `build.rs` sinh route; nếu `build.rs` không chạy lại thì contract test có thể pass giả.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: `package.json` MUST có `dev:tauri:web`, `build:tauri:web`, `build:tauri`, `test:tauri`, `lint:tauri`, `smoke:tauri`.
- **FR-002**: `pnpm check:changed` MUST chạy Rust gate + contract test khi `native/orca-tauri/**` hoặc `src/renderer/src/tauri-host/**` thay đổi.
- **FR-003**: Rust gate MUST gồm `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test`, và contract test vitest.
- **FR-004**: `Cargo.lock` và `rust-toolchain.toml` MUST được pin để build reproducible.
- **FR-005**: CI MUST chạy `tauri-check.yml` trên `ubuntu-24.04`, `macos-15`, `windows-2025` và pass cả 3.
- **FR-006**: CI MUST có bước smoke headless (ẩn, không steal focus).
- **FR-007**: Script build dùng chung MUST không kéo `electron`/`ensure:electron-runtime` cho CLI/orcad/web/mobile/desktop-Tauri.
- **FR-008**: `check:runtime-electron-ratchet` MUST được giữ; MUST mở rộng để `src/renderer/src/tauri-host/` và `src/shared/` không import `electron`.
- **FR-009**: MUST có bảng đối chiếu workflow Electron → skeleton workflow Tauri (phục vụ E1/E3).

### Key Entities

- **GateStep**: tên, lệnh, input paths, thời gian ước tính.
- **CIJob**: OS runner, steps, cache strategy, artifact.
- **WorkflowMapping**: workflow Electron, workflow Tauri tương ứng hoặc lý do bỏ, kênh phát hành.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: `pnpm test:tauri`, `pnpm lint:tauri`, `pnpm build:tauri` chạy sạch cục bộ và reproducible (2 máy khác nhau cho cùng kết quả).
- **SC-002**: `tauri-check.yml` xanh trên 3 OS cho 3 PR liên tiếp chạm host.
- **SC-003**: Build CLI/orcad/web/mobile trên máy không có Electron hoàn tất không tải Electron binary (0 lần tải).
- **SC-004**: 8/8 workflow Electron hiện hành có dòng đối chiếu Tauri.
- **SC-005**: Thời gian CI trung vị của job Tauri dưới 20 phút mỗi OS (có cache).

## Assumptions

- Runner `windows-2025`, `macos-15`, `ubuntu-24.04` có sẵn trong GitHub Actions của repo.
- `gh` CLI không có trên máy dev hiện tại; việc xác nhận CI xanh sẽ dựa trên UI Actions hoặc `gh` ở nơi có cài.
- Smoke headless chạy được trong môi trường CI ảo (không GPU) — nếu không, dùng smoke mức bridge/contract và ghi rõ giới hạn.
