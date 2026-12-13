# Feature Specification: ADR ratification (0004, 0005, 0006)

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: **DONE** (2026-12-08) — cả 3 ADR đã chuyển **Accepted** bởi thnhtus; các gate treo ở D2/D4/C1.4 đã được gỡ.

**Input**: `docs/tauri-migration/ADR-0004-pty-daemon.md`, `ADR-0005-embedded-browser.md`, `ADR-0006-plugin-host.md`.

### Kết quả duyệt (2026-12-08)

| ADR                                                   | Quyết định   | Người duyệt | Điều kiện kèm theo                                                                                                                                    |
| ----------------------------------------------------- | ------------ | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| [0004 PTY daemon](ADR-0004-pty-daemon.md)             | **Accepted** | thnhtus     | Giai đoạn 1 duyệt ngay; Giai đoạn 2 (`orca-pty-daemon` Rust) là điều kiện cứng trước F1, chưa tự động duyệt                                           |
| [0005 Embedded Browser](ADR-0005-embedded-browser.md) | **Accepted** | thnhtus     | v1: core browsing + localhost trong scope; Chrome Extensions **ngoài** scope v1 (feature-gated); CDP/DevTools dùng Chrome/Chromium ngoài, không nhúng |
| [0006 Plugin Host](ADR-0006-plugin-host.md)           | **Accepted** | thnhtus     | `orca-plugin://` + deny-by-default + origin check; threat model 4 mục; gate merge = test `../` + symlink                                              |

## Ngữ cảnh

Ba quyết định kiến trúc chưa được chốt, mỗi cái chặn một nhánh công việc:

- **ADR 0004 — PTY daemon.** Kiến trúc 2 giai đoạn: không nhúng PTY vào process UI; Giai đoạn 1 dùng Rust client nối Terminal Daemon `PROTOCOL_VERSION = 63`; Giai đoạn 2 thay bằng `orca-pty-daemon` Rust độc lập **trước F1**. Chặn: D2.2 (port daemon Rust) và một phần D2.3/D2.6.
- **ADR 0005 — Embedded Browser.** Đề xuất 2 tầng (Tauri v2 multi-webview cho core browsing/localhost + CDP/Chromium ngoài tùy chọn), tách Chrome Extensions ra ngoài phạm vi parity v1. Chặn: phần còn lại của `browser` (CDP/DevTools docking/cookie decryption) và việc xóa 6 preload `src/preload/browser-*.ts`.
- **ADR 0006 — Plugin Host.** Đề xuất cô lập plugin frame bằng custom scheme `orca-plugin://<plugin-id>/...` deny-by-default trong capability + `MessageChannel`/origin check. Chặn: JS worker execution của `plugins` và việc xóa `src/preload/plugin-frame-guest.ts`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Tech lead chốt ADR 0004 để mở khoá port PTY daemon (Priority: P1)

Tech lead đọc ADR 0004, xác nhận kiến trúc 2 giai đoạn và rủi ro (protocol version, lifecycle, orphan cleanup), rồi chuyển trạng thái sang Accepted.

**Why this priority**: Nếu không chốt, `orca-pty-daemon` không thể bắt đầu; F1 không thể đạt "không còn `node-pty`".

**Independent Test**: ADR 0004 có trạng thái Accepted + ngày + người duyệt; D2.2 có thể bắt đầu.

**Acceptance Scenarios**:

1. **Given** ADR 0004 ở "Đề xuất", **When** tech lead review và duyệt, **Then** trạng thái là Accepted kèm ngày/người duyệt và ghi chú rủi ro còn mở.
2. **Given** ADR 0004 Accepted, **When** bắt đầu D2.2, **Then** có thể port `orca-pty-daemon` theo đúng giai đoạn 2.

---

### User Story 2 - Chốt phạm vi browser để biết MVP parity (Priority: P1)

Product + tech lead quyết định: Chrome Extensions có nằm trong parity v1 không; CDP/DevTools docking có bắt buộc không. Từ đó E3/F1 biết phải kiểm gì.

**Why this priority**: Không chốt phạm vi thì `browser` (74+ member) không thể DONE và parity matrix (A1) không xác định.

**Independent Test**: ADR 0005 Accepted với mục "phạm vi v1" rõ ràng (bao gồm/loại trừ), dẫn chiếu trong parity matrix.

**Acceptance Scenarios**:

1. **Given** ADR 0005 ở "Đề xuất", **When** duyệt, **Then** ghi rõ: core browsing + localhost trong scope; extensions ngoài scope v1; CDP/DevTools quyết định cụ thể.
2. **Given** ADR 0005 Accepted, **When** cập nhật parity matrix, **Then** các mục ngoài scope được đánh dấu "cho phép bỏ ở v1" có lý do.

---

### User Story 3 - Chốt mô hình cô lập plugin trước khi viết worker (Priority: P1)

Security + tech lead xác nhận containment `orca-plugin://` + deny-by-default capability đủ an toàn để triển khai JS worker execution.

**Why this priority**: Sai mô hình cô lập là lỗ hổng cho phép plugin đọc dữ liệu người dùng; không thể sửa sau khi phát hành.

**Independent Test**: ADR 0006 Accepted với threat model + containment test plan; `plugins` worker execution có thể bắt đầu.

**Acceptance Scenarios**:

1. **Given** ADR 0006 ở "Đề xuất", **When** duyệt, **Then** có threat model (origin escape, path traversal, CSP) và kế hoạch test.
2. **Given** ADR 0006 Accepted, **When** implement worker, **Then** test containment `../`/symlink phải pass trước khi merge.

### Edge Cases

- Một ADR có thể bị **từ chối** — khi đó phải có ADR thay thế, không được để work item treo vô thời hạn.
- ADR 0004 có 2 giai đoạn; duyệt giai đoạn 1 không tự động duyệt giai đoạn 2 (có thể duyệt riêng hoặc kèm deadline).
- ADR 0005 tách Chrome Extensions ra ngoài v1 — nếu người dùng coi extensions là bắt buộc, phạm vi phải mở lại và timeline đổi.
- Ba ADR độc lập: duyệt cái này không chặn cái kia; nhưng ADR 0006 và 0005 đều liên quan tới preload → nên chốt cùng đợt để dọn F1 một lần.
- Nếu ADR bị sửa nội dung sau khi duyệt, phải có revision + ngày, không sửa lặng lẽ.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Mỗi ADR MUST có trạng thái rõ ràng: Proposed / Accepted / Rejected / Superseded, kèm ngày và người quyết định.
- **FR-002**: ADR 0004 MUST chốt kiến trúc 2 giai đoạn PTY và điều kiện duyệt giai đoạn 2 (deadline trước F1).
- **FR-003**: ADR 0005 MUST chốt phạm vi v1 của Embedded Browser (core + localhost trong scope; Chrome Extensions mô tả rõ là trong/ngoài scope; CDP/DevTools quyết định cụ thể).
- **FR-004**: ADR 0006 MUST chốt mô hình cô lập plugin (`orca-plugin://` + deny-by-default + origin check) kèm threat model.
- **FR-005**: Mỗi ADR MUST có mục "hệ quả" (consequences) nêu rõ việc gì bị chặn/mở khoá và preload nào sẽ bị xóa ở F1.
- **FR-006**: Mỗi ADR MUST có mục "phương án loại" (alternatives considered) và lý do loại.
- **FR-007**: ADR Accepted MUST được dẫn chiếu từ `docs/tauri-migration/README.md` và từ các work item liên quan (D2, D4, C1.4).
- **FR-008**: Nếu ADR bị Rejected, MUST có ADR thay thế hoặc quyết định phạm vi mới trong cùng đợt.
- **FR-009**: Mọi thay đổi nội dung ADR sau khi duyệt MUST tạo revision có ngày.
- **FR-010**: Duyệt ADR MUST cập nhật spec tương ứng (008-d2, 010-d4, 005-c1) để work item không còn ghi "chờ duyệt".

### Key Entities

- **ADR**: id, title, status, decidedBy, decidedAt, context, decision, consequences, alternatives, revisions.
- **ScopeDecision**: capability, inScope (v1), rationale, parity impact.
- **ThreatModelItem**: threat, mitigation, test plan.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 3/3 ADR có trạng thái cuối cùng (Accepted/Rejected/Superseded) kèm ngày và người quyết định.
- **SC-002**: 0 work item còn ghi "chờ duyệt ADR" sau khi ratification hoàn tất (kiểm bằng grep docs).
- **SC-003**: ADR 0005 nêu rõ Chrome Extensions và CDP/DevTools trong/ngoài scope, và parity matrix (A1) phản ánh đúng.
- **SC-004**: ADR 0006 có threat model + test containment được dùng làm gate cho plugin worker merge (ít nhất 1 test `../` và 1 test symlink).
- **SC-005**: ADR 0004 nêu deadline cho giai đoạn 2 trước F1, hoặc lý do rõ ràng nếu không.

## Assumptions

- Người có thẩm quyền duyệt là tech lead (ADR 0004/0006) và tech lead + product (ADR 0005).
- Nội dung ADR hiện tại đủ để duyệt; nếu cần sửa, làm revision trước khi mark Accepted.
- Duyệt ADR không cần chạy code; đây là quyết định kiến trúc, bằng chứng là tài liệu.
- Việc triển khai sau duyệt nằm ở D2/D4/C1.4, không thuộc spec này.
