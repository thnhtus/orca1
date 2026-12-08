# Feature Specification: C1 — Renderer API boundary

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — hạ tầng DONE; 100/100 namespace đã nối (88 DONE + 12 WIRED(STUB)); còn C1.3 (validation rộng) và C1.4 (8 preload phụ).

**Input**: Work item C1 trong `docs/tauri-migration/C1-renderer-api.md`.

## Ngữ cảnh

Bridge `src/renderer/src/tauri-host/` cài `window.api` chỉ khi `window.__TAURI_INTERNALS__` tồn tại (`installTauriPreloadApiIfPresent()`, gọi đầu `src/renderer/src/main.tsx`). Auto-discovery hai đầu: `native/orca-tauri/build.rs` + `src/renderer/src/tauri-host/namespace-registry.ts` (`import.meta.glob`). Fail-fast: method chưa migrate reject với `HostMethodNotMigratedError` — không trả mặc định giả. Contract test TS↔Rust: `src/renderer/src/tauri-host/host-call-contract.test.ts`.

Đã có lỗi có cấu trúc (`native/orca-tauri/src/host_error.rs`: `HostError {code, message, retryable}`, mã `not_found`/`invalid_input`/`permission_denied`/`timeout`/`cancelled`/`not_implemented`/`transport`/`unknown`) và cancellation (`native/orca-tauri/src/cancellation.rs`, route `host_cancel`, áp cho `fs.search` + toàn bộ `git`).

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng thấy app chạy y như Electron, không có lỗi "chưa migrate" (Priority: P1)

Người dùng dùng workspace bình thường trên bản Tauri; không gặp màn hình lỗi hay nút không phản hồi do method chưa có.

**Why this priority**: Là trải nghiệm cơ bản; một method thiếu có thể chặn cả một flow người dùng.

**Independent Test**: Chạy app Tauri, đi qua các flow chính (mở workspace, terminal, file, settings); 0 lỗi `HostMethodNotMigratedError` trong console.

**Acceptance Scenarios**:

1. **Given** renderer gọi một member đã đăng ký, **When** thực thi, **Then** nhận kết quả đúng kiểu `PreloadApi`.
2. **Given** một member chưa migrate, **When** gọi, **Then** reject `HostMethodNotMigratedError` và UI hiển thị lỗi rõ ràng thay vì im lặng.

---

### User Story 2 - Hai người làm song song hai namespace không conflict (Priority: P2)

Hai kỹ sư (hoặc hai agent) thêm hai namespace mới cùng lúc và merge mà không sửa chung file.

**Why this priority**: Là điều kiện để chạy migration song song; không có nó thì mọi thay đổi tuần tự.

**Independent Test**: Hai nhánh, mỗi nhánh thêm `domains/<x>.rs` + `namespaces/<x>.ts`; merge cả hai, contract test pass, không conflict file dùng chung.

**Acceptance Scenarios**:

1. **Given** hai namespace mới độc lập, **When** merge, **Then** không có conflict trong `namespace-registry.ts` hay `build.rs`.
2. **Given** một namespace mới, **When** đăng ký sai prefix (không khớp `PreloadApi` key), **Then** contract test fail.

---

### User Story 3 - Lỗi có mã ổn định để UI xử lý đúng (Priority: P2)

Khi một lệnh thất bại (file không tồn tại, timeout, huỷ), UI phân biệt được loại lỗi và phản ứng phù hợp (retry, thông báo, hay bỏ qua).

**Why this priority**: Nếu mọi lỗi thành chuỗi tự do, UI buộc phải parse string — dễ vỡ khi message đổi.

**Independent Test**: Ép từng loại lỗi (not_found, timeout, cancelled, permission_denied) và xác nhận renderer thấy `code` đúng và `retryable` chỉ true với `timeout`/`transport`.

**Acceptance Scenarios**:

1. **Given** lệnh bị abort qua `AbortSignal`, **When** `host_cancel` chạy, **Then** renderer nhận `HostCallError('cancelled')` và child process đã bị kill.
2. **Given** lỗi path traversal, **When** command từ chối, **Then** `code` là `invalid_input`/`permission_denied`, không leak đường dẫn nội bộ.

---

### User Story 4 - Contract test bắt lệch giữa TS và Rust trước khi merge (Priority: P1)

Reviewer tin rằng nếu một route Rust bị đổi tên mà quên renderer, CI sẽ fail.

**Why this priority**: Đây là lưới an toàn duy nhất cho 1.307 member; thiếu nó thì lệch chỉ lộ ra khi chạy app.

**Independent Test**: Đổi tên một route Rust có chủ đích, chạy contract test, xác nhận fail với thông điệp chỉ rõ method.

**Acceptance Scenarios**:

1. **Given** route Rust không còn khớp `hostCall` TS, **When** chạy contract test, **Then** fail và nêu tên method.
2. **Given** mọi namespace trong `namespaces/*.ts` là key hợp lệ của `PreloadApi`, **When** chạy test, **Then** pass.

### Edge Cases

- Môi trường web/Electron: `installTauriPreloadApiIfPresent()` phải no-op, không ghi đè `window.api` đang dùng.
- `telemetry*`, `opencodeGoCredentials`, `avatarGeneration`, `claudeUsage`/`codexUsage`/`openCodeUsage`/`museUsage`, `wslMove`, `plainSsh`, `legacyRelayBridge` dùng type-alias trong `api-types.ts` → không đếm được tự động, phải kiểm thủ công.
- Handler Electron không được xóa trước F1.
- `host_call` phải async + `spawn_blocking` cho lệnh nặng để không chặn dispatcher.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Mỗi namespace MUST gồm hai file độc lập: `native/orca-tauri/src/domains/<name>.rs` và `src/renderer/src/tauri-host/namespaces/<name>.ts`, không sửa file dùng chung.
- **FR-002**: `build.rs` MUST tự quét `src/domains/*.rs` (và `<dir>/mod.rs`) sinh `dispatch()`; `namespace-registry.ts` MUST tự nạp qua `import.meta.glob`.
- **FR-003**: Prefix route MUST bằng tên namespace trong `PreloadApi`.
- **FR-004**: Method chưa migrate MUST rơi vào `HostMethodNotMigratedError`; KHÔNG trả mặc định giả.
- **FR-005**: Contract test MUST kiểm mọi `hostCall('<ns>.<method>')` có trong `ROUTES` và mọi namespace đăng ký là key hợp lệ của `PreloadApi`.
- **FR-006**: Lỗi MUST được chuẩn hoá thành `HostCallError` với `code` và `retryable`; chỉ `timeout`/`transport` retryable.
- **FR-007**: Mọi command nhận path/id/JSON không tin cậy MUST validate ở boundary Rust (tái dùng pattern `sparse_presets.rs`).
- **FR-008**: Command chạy lâu MUST nhận `requestId` và hỗ trợ `host_cancel` qua `CancelToken`.
- **FR-009**: Helper subprocess MUST thấy cancel qua thread-local token và kill child khi abort.
- **FR-010**: Renderer KHÔNG được import `electron`; `window.api` chỉ do bridge Tauri hoặc adapter web cài.
- **FR-011**: 100/100 namespace MUST migrate hoàn tất hoặc loại bỏ có chủ đích trước F1.
- **FR-012**: 8 preload phụ MUST có kế hoạch thay thế (liên kết A1.2/D4).

### Key Entities

- **NamespaceRegistration**: namespace, members map, smoke fn (read-only).
- **HostCallError**: code, message, retryable.
- **CancelToken**: requestId, thread-local token, child process handle.
- **ContractCheck**: TS hostCall list, Rust ROUTES list, diff.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 0 `HostMethodNotMigratedError` xuất hiện trong 5 flow người dùng chính trên luồng sản phẩm.
- **SC-002**: 2 nhánh thêm namespace song song merge không conflict file dùng chung (0 conflict).
- **SC-003**: Contract test fail trong dưới 5 giây khi có lệch route, với thông điệp nêu đúng method.
- **SC-004**: 4/4 loại lỗi mẫu (not_found, timeout, cancelled, permission_denied) được UI xử lý khác nhau và đúng.
- **SC-005**: 0 import `electron` trong `src/renderer/src/tauri-host/`.

## Assumptions

- `PreloadApi` trong `src/preload/api-types.ts` vẫn là contract chuẩn tới F1.
- `build.rs` chạy lại mỗi khi `src/domains/` thay đổi (cargo rebuild).
- Adapter web (`src/renderer/src/web/web-preload-api.ts`) tiếp tục là đường chạy cho web/mobile, không bị ảnh hưởng.
