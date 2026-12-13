# Feature Specification: A1 — Inventory Electron surface

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: IN PROGRESS — Mandatory Parity Matrix đã có (`docs/tauri-migration/parity-matrix.md`, 27 dòng); còn A1.1 (47 channel dynamic) và A1.3 (classify Electron API) cần evidence.

**Input**: Work item A1 trong `docs/tauri-migration/A1-inventory.md` — lập danh mục chính xác mọi thứ Electron cung cấp, gắn consumer, rủi ro và đích thay thế trên Tauri.

## Ngữ cảnh

Electron surface hiện tại (snapshot 2026-11-27): `src/main` 12.415 file TS, 735 file import `electron`, 1.035 chỗ đăng ký IPC (977 unique channel, 47 dynamic); `src/preload` 244 file TS, 100 top-level keys `PreloadApi` + 8 preload phụ; `src/renderer` 11.825 file TS/TSX, 0 import Electron.

Đây là work item **điều phối**, không ship tính năng người dùng. Đầu ra của nó là bằng chứng (danh mục + ma trận) mà E3 và F1 dùng làm cổng gác.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Kỹ sư migration biết chính xác mỗi channel IPC đi đâu (Priority: P1)

Một kỹ sư nhận task chuyển một namespace phải trả lời được, chỉ từ tài liệu: channel nào thuộc namespace đó, payload trông thế nào, renderer gọi ở đâu, và đích trên Tauri là gì — mà không phải grep lại toàn repo.

**Why this priority**: Thiếu danh mục chính xác thì mọi đợt D1–D4 đều có nguy cơ bỏ sót handler, và F1 không thể chứng minh "không còn Electron".

**Independent Test**: Chọn ngẫu nhiên 20 channel từ `inventory/summary.json`, tra trong danh mục: mỗi channel có owner namespace, kiểu (invoke/send/event), consumer renderer và đích Tauri. 20/20 trả lời được.

**Acceptance Scenarios**:

1. **Given** 47 chỗ đăng ký IPC động còn trong `still_dynamic`, **When** hoàn tất A1.1, **Then** mỗi chỗ được ghi thành channel cụ thể (hoặc có lý do bỏ), và không còn mục `<expr>` chưa gán.
2. **Given** một channel bất kỳ, **When** tra danh mục, **Then** thấy consumer `window.api.*` tương ứng và phân loại request/response, one-way, hay event.

---

### User Story 2 - Quyết định số phận 8 preload phụ trước khi thiết kế browser/plugin (Priority: P2)

Kiến trúc sư cần biết mỗi API trong 6 preload browser, `plugin-frame-guest.ts` và `doc-preview-link.ts` sẽ được giữ, thiết kế lại, hay bỏ — trước khi ADR 0005/0006 được duyệt (đã được duyệt 2026-12-08; quyết định đã cập nhật).

**Why this priority**: ADR 0005 và 0006 đã duyệt; quyết định sai phạm vi preload sẽ phải làm lại toàn bộ `browser` (74+ member) và `plugins` (49 member).

**Independent Test**: Mở `specs/001-a1-inventory/` cùng ADR 0005/0006: mọi API preload phụ có đánh dấu giữ/thiết-kế-lại/bỏ, không còn mục "chưa rõ".

**Acceptance Scenarios**:

1. **Given** 8 preload phụ, **When** hoàn tất A1.2, **Then** mỗi preload có bảng API, consumer và quyết định đích (Tauri command / plugin / webview riêng / bỏ).

---

### User Story 3 - Có Mandatory Parity Matrix làm cổng cho E3 và F1 (Priority: P3)

Trước khi cutover, nhóm QA cần một danh sách tính năng **bắt buộc** đạt parity, kèm ngoại lệ nền tảng được phép, để khẳng định "không cutover nếu thiếu parity" một cách khách quan.

**Why this priority**: Là điều kiện đầu vào của E3.5 (Go/No-Go) và F1; không có nó thì sign-off chỉ là cảm tính.

**Independent Test**: Trình bày ma trận cho một người không làm migration; họ xác định được tính năng nào bắt buộc và ngoại lệ nào được chấp nhận.

**Acceptance Scenarios**:

1. **Given** 100 namespace + toàn bộ luồng người dùng chính, **When** hoàn tất A1.4, **Then** ma trận liệt kê từng mục bắt buộc/không bắt buộc kèm ngoại lệ OS.
2. **Given** một mục `legacyRelayBridge?` (được phép bỏ), **When** đọc ma trận, **Then** thấy rõ lý do bỏ và ảnh hưởng người dùng.

---

### Edge Cases

- Channel động sinh từ biến môi trường/plugin: nếu vẫn không xác định được tên, ghi "không xác định được tĩnh" + cách xác minh runtime, không bỏ trống.
- Preload phụ chạy trong ngữ cảnh webview/guest không có `window.api`: quyết định đích khác với preload chính.
- Call site renderer bị chết (dead code) so với còn dùng: phải phân biệt, nếu không danh mục thổi phồng phạm vi.
- Crate `native/*` đã lỗi thời: đánh dấu "không tái sử dụng", không mặc định giữ.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Danh mục MUST phủ 100% số đăng ký IPC trong `inventory/summary.json`, không còn mục chưa có owner.
- **FR-002**: Danh mục MUST ghi 47 chỗ đăng ký động thành channel cụ thể, hoặc ghi rõ lý do không thể tĩnh hoá kèm cách xác minh runtime.
- **FR-003**: Mỗi channel MUST có phân loại `invoke` (request/response), `send` (one-way) hoặc `event` (main → renderer).
- **FR-004**: Mỗi channel MUST trỏ tới consumer renderer (`window.api.*` call site) hoặc được đánh dấu dead code.
- **FR-005**: Danh mục MUST bao gồm 8 preload phụ với bảng API expose và quyết định đích thay thế.
- **FR-006**: MUST phân loại call site của `BrowserWindow`, `WebContentsView`, `session`, `protocol`, `dialog`, `shell`, `clipboard`, `Menu`, `Tray`, `globalShortcut`, `Notification`, `powerMonitor`, `screen`, `safeStorage`, `autoUpdater`, `utilityProcess`, `MessagePortMain` vào D1/D2/D3/D4 hoặc E1.
- **FR-007**: MUST đánh giá 18 crate trong `native/`: crate nào làm Cargo dependency trực tiếp của `native/orca-tauri`, crate nào là binary chạy kèm, crate nào bỏ.
- **FR-008**: MUST chốt phương án thay thế cho `node-pty`, `ssh2`, `better-sqlite3`/`src/main/foreign-sqlite-readers`, `electron-updater`.
- **FR-009**: MUST liệt kê toàn bộ script/workflow phụ thuộc Electron (`electron.vite.config.ts`, `config/scripts/desktop-build/`, `config/scripts/desktop-distribution/`, `config/scripts/electron-installation/`, các workflow `*-mac-build.yml`, `dev-channel-win-*.yml`, `release-*.yml`, `e2e.yml`).
- **FR-010**: MUST tạo **Mandatory Parity Matrix**: mỗi tính năng bắt buộc parity, ngoại lệ nền tảng (macOS/Windows/Linux) và tính năng được phép bỏ.
- **FR-011**: Ma trận MUST là đầu vào bắt buộc của E3.5 và F1 (liên kết chéo hai chiều).

### Key Entities

- **IPCRegistration**: channel, method (`handle`/`on`), source file, owner namespace, dynamic-or-named, consumer call sites, classification, Tauri destination.
- **AuxiliaryPreload**: file, API surface, execution context (main/guest/worker/preview), consumer, disposition (keep/redesign/drop).
- **NativeCrate**: path, purpose, usage mode (dependency/binary/drop), consumer domain.
- **ParityEntry**: capability, user-facing flow, required (yes/no), platform exceptions, evidence link.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 0 channel trong danh mục còn ở trạng thái "chưa có owner hoặc đích xử lý".
- **SC-002**: 100% trong 100 namespace và 8 preload phụ có đích thay thế được ghi rõ.
- **SC-003**: Một kỹ sư mới tra cứu được 20/20 channel mẫu (namespace, kiểu, consumer, đích) trong dưới 2 phút mỗi channel, không cần mở mã Electron.
- **SC-004**: Mandatory Parity Matrix được E3.5 và F1 tham chiếu tới; 0 P0 blocker trong E3.5 không có dòng tương ứng trong ma trận.

## Assumptions

- Snapshot tĩnh trong `docs/tauri-migration/inventory/` vẫn là nguồn sự thật; nếu lệch với mã thì mã thắng và snapshot được cập nhật.
- Danh mục là tài liệu trong repo (`docs/tauri-migration/`), không phải dịch vụ tra cứu runtime.
- 47 channel động có thể được xử lý tĩnh bằng cách đọc thêm `src/main` — không cần chạy app.
- Việc đánh giá 18 crate `native/` chỉ ở mức quyết định dùng/bỏ, không yêu cầu viết lại crate.
- Phạm vi không bao gồm việc thực thi migration (đó là B1–F1).
