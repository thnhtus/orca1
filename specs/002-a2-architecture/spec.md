# Feature Specification: A2 — Target architecture (Tauri + Rust)

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: **DONE** (ADR 0001–0003 đã chốt) — spec này ghi lại hợp đồng kiến trúc để các work item sau không phá vỡ nó.

**Input**: Work item A2 trong `docs/tauri-migration/A2-architecture.md`.

## Ngữ cảnh

Renderer không import Electron; toàn bộ năng lực host đi qua `window.api` (`PreloadApi` trong `src/preload/api-types.ts`). Vì vậy boundary migrate là **`window.api`**, không phải renderer.

Ba ADR đã chốt:

- **ADR 0001 — Không giữ Electron fallback.** Sau F1, app desktop chỉ chạy Tauri; không còn Electron runtime trong build/release.
- **ADR 0002 — Boundary là `window.api`.** Giữ `PreloadApi` làm contract renderer↔host; thêm Tauri bridge thay vì gọi Tauri command trực tiếp từ React.
- **ADR 0003 — Rust trước, Node sidecar chỉ khi cần.** Mỗi domain ưu tiên viết thẳng Rust; sidecar phải có ADR + đường xóa.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người review biết một thay đổi có phá kiến trúc không (Priority: P1)

Một reviewer nhận PR migration phải khẳng định được, chỉ dựa vào spec + ADR: PR này có thêm phụ thuộc Electron, có thay đổi call site renderer, hay có thêm sidecar không? Nếu có, PR sai.

**Why this priority**: Kiến trúc đã chốt; nếu spec không diễn đạt được "cái gì là vi phạm", mỗi PR sẽ tự do diễn giải lại và migration trôi dạt.

**Independent Test**: Đưa 5 PR mẫu (1 hợp lệ, 1 thêm `import electron` trong `src/renderer`, 1 gọi `invoke` trực tiếp từ React, 1 thêm Node sidecar không ADR, 1 thêm command Rust đúng chuẩn). Reviewer phân loại đúng 5/5.

**Acceptance Scenarios**:

1. **Given** một PR thêm `import { ipcRenderer } from 'electron'` trong `src/renderer/src/`, **When** review theo A2, **Then** PR bị từ chối (vi phạm ADR 0002).
2. **Given** một PR thêm sidecar Node mới, **When** review, **Then** PR bị từ chối nếu không kèm ADR và deadline xóa (vi phạm ADR 0003).

---

### User Story 2 - Người viết domain mới biết mình phải đặt logic ở đâu (Priority: P2)

Một kỹ sư thêm namespace mới cần biết: logic nghiệp vụ để ở `src/shared/`, IO/native để ở Rust, và ai chịu trách nhiệm cho validation.

**Why this priority**: Đặt sai tầng làm hành vi Electron và Tauri lệch nhau, gây bug chỉ xuất hiện trên một host.

**Independent Test**: Hỏi 3 kỹ sư độc lập "validation payload đặt ở đâu?" — cả 3 trả lời nhất quán và khớp spec.

**Acceptance Scenarios**:

1. **Given** một feature cần validate email, **When** đọc A2, **Then** biết validation thuần đặt `src/shared/**` và boundary Rust vẫn phải kiểm tra lại (defense in depth).

---

### User Story 3 - Có tiêu chí rõ cho "được phép thêm Tauri plugin" (Priority: P3)

Khi cần tray/updater/notification, kỹ sư phải biết khi nào được thêm plugin Tauri và phải ghi gì kèm.

**Why this priority**: Mỗi plugin mở thêm capability và bề mặt tấn công; thêm tùy tiện làm E3.3 (security audit) không thể kết luận.

**Independent Test**: Một đề xuất thêm plugin (ví dụ `tauri-plugin-updater`) được chấp nhận chỉ khi có lý do + capability cấp thêm + đánh giá rủi ro.

**Acceptance Scenarios**:

1. **Given** đề xuất thêm plugin, **When** thiếu phần capability/rủi ro, **Then** bị yêu cầu bổ sung trước khi merge.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Renderer MUST NOT import `electron` (0 import được duy trì như hiện tại).
- **FR-002**: Mọi host capability MUST đi qua `window.api` kiểu `PreloadApi`; renderer KHÔNG gọi `window.__TAURI__.invoke` trực tiếp (ADR 0002).
- **FR-003**: Build/release sau F1 MUST NOT chứa Electron runtime, fallback hay preload tương thích (ADR 0001).
- **FR-004**: Logic nghiệp vụ thuần (validation, normalization, merge) MUST đặt ở `src/shared/**` để dùng chung.
- **FR-005**: Rust MUST chỉ giữ IO/native (file, SQLite, process, OS API, keychain) — không chứa logic trình bày.
- **FR-006**: Mỗi domain giữ namespace `domain:action`; route Tauri dùng `domain_action` hoặc giữ tên cũ qua adapter kèm map rõ.
- **FR-007**: Payload MUST được validate ở boundary Rust; lỗi trả mã ổn định và KHÔNG leak secret.
- **FR-008**: Event MUST namespace theo miền; renderer đăng ký qua host API, không tự gọi Tauri event khi có thể.
- **FR-009**: Capability MUST deny-by-default; mỗi plugin/command cấp quyền theo window label.
- **FR-010**: Node sidecar MUST có ADR riêng, lý do tồn tại và deadline xóa (ADR 0003).
- **FR-011**: Bảo toàn DB, config, secrets, workspace; mọi thao tác dữ liệu phải có đường phục hồi.
- **FR-012**: Mọi thay đổi kiến trúc MUST cập nhật ADR tương ứng trong cùng PR.

### Key Entities

- **ADR**: id, quyết định, lý do, phương án loại, ngày, trạng thái.
- **DomainBoundary**: namespace, shared logic location, Rust module, host API entry, events.
- **TauriPluginAddition**: plugin, lý do, capability cấp thêm, rủi ro, owner.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 5/5 PR mẫu được phân loại đúng hợp lệ/vi phạm, không cần hội thoại thêm.
- **SC-002**: 0 import `electron` mới trong `src/renderer/` và `src/shared/` kể từ ngày chốt (kiểm bằng ratchet hiện có, xem B2.2).
- **SC-003**: 100% đề xuất Tauri plugin mới có ghi lý do + capability + rủi ro trước khi merge.
- **SC-004**: 3/3 kỹ sư trả lời nhất quán về vị trí validation/logic thuần.

## Assumptions

- A2 là tài liệu chốt; thay đổi chỉ qua ADR mới, không sửa lặng lẽ.
- "Sidecar" chỉ tồn tại tạm thời; không có sidecar nào sống tới F1 trừ khi có ADR gia hạn.
- Kiểm tra ratchet `check:runtime-electron-ratchet` vẫn được giữ (xem B2).
