# Feature Specification: E3 — QA, security & performance gate

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: TODO (0%) — cổng cuối trước F1. Toàn bộ nội dung dưới đây là điều kiện bắt buộc.

**Input**: Work item E3 trong `docs/tauri-migration/E3-qa-security.md`.

## Ngữ cảnh

E3 là cổng chứng minh chất lượng, bảo mật và hiệu năng của bản Tauri trên 3 OS. Mọi kết luận phải có lệnh chạy được và số liệu đo thật — không dựa trên cảm tính.

Đã có sẵn để dùng: harness `tests/e2e/golden-journeys/` (gồm `golden-agent-tui-launch.spec.ts`, `golden-file-open-edit-save.spec.ts`, `golden-fresh-profile-terminal.spec.ts`, `golden-posix-profile-index-fsync.spec.ts`, `golden-shell-after-agent-exit.spec.ts`, `golden-shell-command.spec.ts`, `golden-source-control-commit.spec.ts`, `golden-source-control-open-diff.spec.ts`), `docs/tauri-migration/performance-findings.md` (baseline định hướng), `native/orca-tauri/capabilities/` (hiện chỉ `main-window.json` cấp 2 permission event).

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Ba luồng vàng chạy trên bản Tauri ở 3 OS (Priority: P1)

QA chạy bộ golden journeys trên app Tauri (ẩn, không steal focus) và tất cả pass trên macOS, Windows 11, Ubuntu.

**Why this priority**: Là bằng chứng duy nhất rằng sản phẩm thật sự hoạt động, không chỉ build được.

**Independent Test**: `ORCA_BACKGROUND_LAUNCH=1` + Playwright CDP chạy 8 spec golden; đọc báo cáo pass/fail + artifact.

**Acceptance Scenarios**:

1. **Given** app Tauri packaged, **When** chạy `golden-file-open-edit-save`, **Then** file được mở, sửa, lưu và nội dung trên đĩa khớp.
2. **Given** app Tauri packaged, **When** chạy `golden-agent-tui-launch`, **Then** agent khởi động trong terminal và `agentStatus` cập nhật.
3. **Given** app Tauri packaged, **When** chạy `golden-posix-profile-index-fsync`, **Then** profile index bền vững sau ghi.

---

### User Story 2 - App chịu được điều kiện xấu mà không hỏng dữ liệu (Priority: P1)

QA kill app, mở 2 instance, khoá keychain, làm DB read-only; app không crash và báo lỗi rõ.

**Why this priority**: Người dùng thật gặp các tình huống này; crash hoặc corrupt dữ liệu ở đây là lỗi production.

**Independent Test**: Chạy kịch bản chaos: 50 terminal + `SIGKILL`, 2 instance, DB read-only, keychain denied; ghi lại kết quả từng kịch bản.

**Acceptance Scenarios**:

1. **Given** app đang mở 50 terminal, **When** `SIGKILL`, **Then** 0 orphan process, 0 FD leak sau khi kiểm đếm.
2. **Given** 2 instance mở cùng lúc, **When** instance thứ hai khởi động, **Then** single-instance lock chặn, không corrupt DB.
3. **Given** DB read-only, **When** app ghi, **Then** báo lỗi rõ, không crash.
4. **Given** keychain bị từ chối, **When** app khởi động, **Then** không treo startup, hiện hướng dẫn.

---

### User Story 3 - Audit bảo mật không tìm thấy lỗ hổng Critical/High (Priority: P1)

Security reviewer kiểm capabilities/ACL, CSP/isolation, injection/traversal, dependency audit; 0 lỗ hổng Critical/High chưa xử lý.

**Why this priority**: Tauri mở bề mặt mới (webview, protocol handler, plugin scheme); cấu hình sai có thể nghiêm trọng hơn Electron.

**Independent Test**: Chạy `cargo audit`/`cargo deny` + `pnpm check:dependencies`, rà `capabilities/*.json`, thử 20 payload traversal/injection, kiểm CSP của renderer/guest/plugin.

**Acceptance Scenarios**:

1. **Given** `native/orca-tauri/capabilities/*.json`, **When** rà, **Then** mỗi file chỉ cấp quyền tối thiểu cho window label tương ứng; không có FS/Shell tổng quát.
2. **Given** trang web ngoài trong guest webview, **When** cố truy cập `window.__TAURI_INTERNALS__`/`window.api`, **Then** không truy cập được.
3. **Given** payload path traversal (`../`, symlink, UNC) và command injection (`shell.openExternal`, git, ssh, cli), **When** gửi, **Then** bị chặn và không leak thông tin.
4. **Given** `cargo audit`/`cargo deny` + `pnpm check:dependencies`, **When** chạy, **Then** 0 advisory Critical/High chưa có quyết định.

---

### User Story 4 - Hiệu năng không tệ hơn baseline có ngưỡng (Priority: P2)

So sánh Electron vs Tauri trên cùng máy/profile: startup, RAM idle & multi-terminal, idle CPU, jank, terminal throughput, cold-park reveal, installer size.

**Why this priority**: Người dùng không chấp nhận bản mới chậm hơn rõ rệt; nhưng phải đo, không đoán.

**Independent Test**: Chạy 5 lần mỗi phép đo trên cùng fixture, lấy trung vị, so ngưỡng đã chốt; ghi bảng so sánh.

**Acceptance Scenarios**:

1. **Given** cùng máy và fixture, **When** đo cold startup 5 lần, **Then** trung vị Tauri không tệ hơn ngưỡng đã chốt so với Electron.
2. **Given** đo RAM idle + 10 terminal, **When** so, **Then** chênh lệch trong ngưỡng cho phép.
3. **Given** đo installer/unpacked size, **When** so, **Then** không vượt ngưỡng đã chốt.

---

### User Story 5 - Có báo cáo Go/No-Go dựa trên dữ liệu (Priority: P1)

Trước F1, nhóm quyết định dựa trên báo cáo: 0 P0 blocker, 0 lỗ hổng Critical/High, golden pass 3 OS, benchmark đạt; nếu không, liệt kê blocker cụ thể.

**Why this priority**: Là điều kiện mở khoá F1; quyết định không có dữ liệu là rủi ro phát hành.

**Independent Test**: Đọc báo cáo; mỗi mục kết luận có link tới log/artifact tương ứng.

**Acceptance Scenarios**:

1. **Given** còn P0 blocker, **When** kết luận, **Then** báo cáo nêu No-Go kèm danh sách blocker và owner.
2. **Given** 0 P0 và đủ điều kiện khác, **When** kết luận, **Then** báo cáo nêu Go kèm bằng chứng từng điều kiện.

### Edge Cases

- CI ảo không có GPU: golden journey cần chế độ headless ổn định; nếu không chạy được, phải ghi rõ và có phương án chạy trên máy thật.
- macOS arm64 vs Windows x64 vs Linux: không được suy rộng kết quả một OS cho OS khác.
- Chrome Extensions và CDP/DevTools nhúng nằm ngoài scope v1 theo ADR 0005 (đã duyệt) → không tính là P0 blocker, nhưng phải có dòng trong parity matrix (A1) ghi rõ lý do.
- Benchmark phải cùng máy, cùng profile fixture, trung vị ≥5 lần; không so giữa 2 máy khác nhau.
- `cargo audit` có thể fail vì advisory ngoài tầm kiểm soát (dependency bên thứ ba) — cần quy trình chấp nhận có ghi chú.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Harness golden journeys MUST chạy được trên bản Tauri ở chế độ ẩn (`ORCA_BACKGROUND_LAUNCH=1`, không steal focus).
- **FR-002**: Bộ golden MUST bao phủ: boot/load profile/render workspace, settings/ui/keybindings, mở-sửa-lưu file, source control diff + commit, terminal & agent launch, profile index fsync, browser (theo ADR 0005), remote SSH/orcad, auto-update.
- **FR-003**: Golden MUST chạy trên macOS arm64, Windows 11 x64, Linux Ubuntu.
- **FR-004**: Hệ thống MUST có test PTY/process leak: 50 terminal, `SIGKILL`, sleep/wake → 0 orphan, 0 FD leak.
- **FR-005**: Hệ thống MUST có test file lock & DB resilience: 2 instance, DB read-only, DB locked → không crash.
- **FR-006**: Hệ thống MUST có test keychain denied/locked: không treo startup, hướng dẫn kết nối lại.
- **FR-007**: Audit MUST rà mọi `native/orca-tauri/capabilities/*.json` theo least-privilege per window label.
- **FR-008**: Audit MUST xác nhận CSP renderer/guest/plugin không yếu hơn Electron và trang ngoài không truy cập `__TAURI_INTERNALS__`/`window.api`.
- **FR-009**: Audit MUST kiểm path traversal, symlink escape, UNC, command injection và secret redaction trong log/crash report.
- **FR-010**: Audit MUST chạy `cargo audit`/`cargo deny` cho `native/orca-tauri/Cargo.lock` và `pnpm check:dependencies`.
- **FR-011**: Benchmark MUST đo trên cùng máy + fixture, trung vị ≥5 lần: cold startup, RAM idle & multi-terminal, idle CPU, main-thread jank, terminal throughput, cold-park reveal, installer/unpacked size.
- **FR-012**: Benchmark MUST so với ngưỡng đã chốt và lập bảng so sánh đính kèm báo cáo cutover.
- **FR-013**: Triage MUST phân loại mọi lỗi mở thành P0 Blocker / P1 Non-blocker / Follow-up.
- **FR-014**: Go/No-Go MUST yêu cầu 0 P0, 0 lỗ hổng Critical/High, golden pass 3 OS, benchmark đạt ngưỡng.
- **FR-015**: Mọi kết luận trong báo cáo MUST có link tới log/artifact tương ứng.

### Key Entities

- **GoldenJourney**: name, spec path, OS matrix, pass/fail, artifact link.
- **ChaosScenario**: name, injection (kill/lock/readonly/deny), expected behavior, result.
- **SecurityFinding**: id, category (capability/CSP/injection/dependency), severity, evidence, disposition.
- **PerfMetric**: name, baseline (Electron), candidate (Tauri), median, threshold, verdict.
- **Blocker**: id, severity, owner, description, target fix.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 8/8 golden journeys pass trên macOS, Windows 11, Ubuntu — bằng chứng log/artifact cho từng OS.
- **SC-002**: 0 orphan process, 0 FD leak sau stress test 50 terminal + `SIGKILL` + sleep/wake (3/3 lần).
- **SC-003**: 0 lỗ hổng Critical/High chưa xử lý; 0 vi phạm least-privilege trong capabilities.
- **SC-004**: 0 payload traversal/injection thành công trong bộ 20 test.
- **SC-005**: 7/7 phép đo hiệu năng đạt ngưỡng đã chốt (trung vị ≥5 lần).
- **SC-006**: Báo cáo Go/No-Go có đủ bằng chứng link cho 100% kết luận; 0 P0 blocker khi kết luận Go.

## Assumptions

- Harness golden hiện có có thể mở rộng cho Tauri mà không viết lại từ đầu.
- Máy/VM Windows và Linux đủ để chạy golden (không chỉ CI ảo).
- Ngưỡng hiệu năng được chốt ở đầu E3 (dựa `performance-findings.md`) trước khi đo, để tránh "đo rồi mới chọn ngưỡng".
- Chrome Extensions / CDP-DevTools nhúng ngoài scope v1 theo ADR 0005 → không tính P0 (phải ghi trong parity matrix A1).
- `cargo audit`/`cargo deny` chấp nhận chạy offline với advisory DB cache nếu CI cần.
