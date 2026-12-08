# Feature Specification: C2 — IPC migration by domain

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — 1.307/1.307 members có route (88 DONE + 12 WIRED(STUB)); còn chuyển 12 stub sang logic thật và hoàn tất mapping/parity per-domain.

**Input**: Work item C2 trong `docs/tauri-migration/C2-ipc-domains.md`.

## Ngữ cảnh

100 namespace `PreloadApi` / 977 unique IPC channel được chia thành 10 domain thực thi. Mỗi domain phải: inventory channel → tách logic chung sang `src/shared/**` → implement Rust + TS bridge + test → smoke/E2E thật → ghi danh sách handler Electron có thể xóa ở F1.

10 domain: (1) App identity/lifecycle/settings; (2) Window/UI commands/menu/tray; (3) Profile/storage/secrets/cache; (4) Filesystem/workspaces/docs; (5) Projects/repos/Git; (6) Terminal/PTY/shell/Windows-WSL; (7) SSH/remote runtime/mobile; (8) Browser & extensions; (9) Integrations/agents/accounts; (10) Diagnostics/telemetry/updater/plugins.

Hiện trạng từng nhóm (theo `docs/tauri-migration/namespace-inventory.md`): domain 1, 3, 4, 5 gần như DONE; domain 2 còn tray/popout; domain 6, 7, 9, 10 còn nhóm `WIRED (STUB)`; domain 8 DONE* với gap CDP/DevTools/cookie — phạm vi đã chốt bởi ADR 0005 (CDP/DevTools dùng Chromium ngoài, ngoài scope v1).

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng dùng từng domain mà không gặp chức năng giả (Priority: P1)

Mỗi domain có ít nhất một luồng người dùng thật chạy end-to-end trên Tauri: mở file, commit git, mở terminal, connect SSH, mở browser, chạy agent...

**Why this priority**: Route "có tồn tại" không bằng "hoạt động". Stub trả dữ liệu giả tệ hơn lỗi rõ ràng vì người dùng mất niềm tin.

**Independent Test**: Thực hiện 1 luồng chính mỗi domain trên app Tauri và xác nhận kết quả khớp kỳ vọng (không phải giá trị hardcode).

**Acceptance Scenarios**:

1. **Given** domain Filesystem, **When** mở/sửa/lưu file, **Then** nội dung lưu đúng và event `onFsChanged` phát khi có thay đổi ngoài.
2. **Given** domain Projects/Git, **When** commit thay đổi, **Then** commit tạo thật trong repo và UI cập nhật.
3. **Given** domain Integrations, **When** gọi một mutation `gh` (ví dụ `prChecks`), **Then** nhận dữ liệu thật hoặc lỗi có cấu trúc — không trả rỗng giả.

---

### User Story 2 - Mỗi domain có bảng mapping để F1 xóa handler Electron an toàn (Priority: P2)

Khi tới F1, kỹ sư biết chính xác file `src/main/ipc/**` và `src/preload/api/**` nào thuộc domain đã xong và có thể xóa.

**Why this priority**: Xóa sai = phá bản Electron đang phát hành; xóa thiếu = không đạt mục tiêu bỏ Electron.

**Independent Test**: Chọn một domain, đối chiếu bảng: mọi handler Electron liên quan được liệt kê kèm đường dẫn.

**Acceptance Scenarios**:

1. **Given** domain đã DONE, **When** đọc bảng mapping, **Then** thấy danh sách handler Electron cần xóa kèm dòng tham chiếu.

---

### User Story 3 - Người dùng mobile/remote được hưởng cùng capability (Priority: P3)

Các domain liên quan remote (SSH, runtime, mobile pairing) hoạt động với cùng hành vi như Electron, có ngoại lệ nền tảng ghi rõ.

**Why this priority**: Remote là tính năng cốt lõi của sản phẩm; bỏ qua sẽ làm parity không đạt.

**Independent Test**: Kết nối một remote host qua SSH, mở terminal từ xa; kiểm tra `mobile` pairing QR state.

**Acceptance Scenarios**:

1. **Given** đã cấu hình SSH target, **When** connect, **Then** terminal mở trên host từ xa và port-forward hoạt động.
2. **Given** mobile chưa bật server, **When** xin pairing QR, **Then** nhận lý do có cấu trúc (`mobile_server_not_started`), không crash.

### Edge Cases

- Namespace `legacyRelayBridge?` được phép giữ shim `not-bridged` có chủ đích — phải ghi lý do và đánh dấu trong parity.
- `rateLimits` đã có 8 provider thật + reset-credit ledger mới (commit `ce5b8fe29a`), nhưng vẫn được liệt kê là stub ở tài liệu cũ → phải cập nhật trạng thái.
- `macosTccPrompts`/`computerUsePermissions` mới DONE trên macOS; Windows/Linux trả `unknown`/`unsupported` — ghi ngoại lệ.
- `browser`/`plugins` đã có ADR 0005/0006 duyệt → phần ngoài scope v1 (Chrome Extensions, CDP/DevTools nhúng) được gate có cấu trúc; phần core vẫn phải DONE để tính parity.
- Namespace có gap `DONE*` (sparsePresets, orcaProfiles, browserPasswords, developerPermissions, gh/gl/linear/jira, skills, ssh, runtimeEnvironments, plugins, browser) phải được liệt kê từng gap, không gộp.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Mỗi domain MUST có bảng mapping: channel → Rust route/event → consumer renderer → test → handler Electron có thể xóa.
- **FR-002**: Mỗi domain MUST tách logic thuần sang `src/shared/**` để Electron và Tauri dùng chung khi cả hai còn tồn tại.
- **FR-003**: Mỗi domain MUST có unit/contract test chạy trong `check:changed`.
- **FR-004**: Mỗi domain MUST có ít nhất một kiểm chứng thật (smoke/E2E) trên macOS, và trên Windows/Linux khi B1.4/B2 sẵn sàng.
- **FR-005**: 12 namespace `WIRED (STUB)` MUST được chuyển sang logic thật hoặc đánh dấu bỏ có chủ đích kèm lý do parity.
- **FR-006**: Namespace `DONE*` MUST liệt kê từng gap còn lại và chủ sở hữu (work item đích).
- **FR-007**: Capability Tauri MUST cấp theo least-privilege từng window label.
- **FR-008**: KHÔNG channel nào trong `inventory/summary.json` được phép thiếu owner hoặc đích xử lý.
- **FR-009**: Danh sách handler Electron cần xóa MUST sẵn sàng cho F1, nhưng KHÔNG xóa trước F1.
- **FR-010**: Domain phụ thuộc ADR (browser, plugins) MUST giữ gate tính năng cho tới khi ADR được duyệt.
- **FR-011**: Domain remote (SSH/runtime/mobile) MUST trả lỗi có cấu trúc thay vì giá trị deferred rỗng khi chưa kết nối.

### Key Entities

- **Domain**: id (1–10), tên, namespaces, trạng thái, gap list.
- **ChannelMapping**: channel, kind (invoke/send/event), Rust route/event, consumer, test, electron handler path.
- **StubEntry**: namespace, member, lý do stub, kế hoạch thay thế, parity impact.
- **GapEntry**: namespace, member, gap mô tả, work item đích.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 10/10 domain có bảng mapping đầy đủ và ít nhất 1 kiểm chứng thật pass.
- **SC-002**: 0 namespace `WIRED (STUB)` còn lại mà không có quyết định (chuyển thật hoặc bỏ).
- **SC-003**: 1 luồng người dùng chính mỗi domain chạy thành công trên Tauri, không trả giá trị hardcode (kiểm bằng dữ liệu thật).
- **SC-004**: 0 channel trong inventory thiếu owner.
- **SC-005**: 100% gap của namespace `DONE*` được gán work item đích và không có gap nào mồ côi.

## Assumptions

- `docs/tauri-migration/inventory/summary.json` là nguồn đếm channel; nếu lệch mã thì mã thắng.
- Số liệu namespace/member cập nhật theo `namespace-inventory.md` (85 DONE/15 STUB) vs README (88/12) đang lệch — spec yêu cầu chốt lại một nguồn.
- Browser/plugins chỉ DONE theo phạm vi v1 đã chốt trong ADR 0005/0006 (Chrome Extensions và CDP/DevTools nhúng ngoài scope).
- Domain 8 (Browsers) và 10 (plugins) giữ gate tính năng; E3 không tính chúng là blocker parity cho tới khi ADR duyệt.
