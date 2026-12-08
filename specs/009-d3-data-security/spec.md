# Feature Specification: D3 — Data, storage, secrets & filesystem

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — `fs` 42/42, `session` 10/10, `aiVault` 15/15, credential namespaces DONE; còn connection-pool/busy_timeout cho `storage.rs`, giải mã `electron-safe-storage-v1`, audit redaction log, và foreign SQLite readers.

**Input**: Work item D3 trong `docs/tauri-migration/D3-data-security.md`.

## Ngữ cảnh

Đã có: SQLite WAL + `allowed_local_fs_roots`, `fs` (42/42 gồm live watch, preview range, stage/upload/download, `rg --json` search + fallback), `session` (10/10 với `patchEntries`/`applyDesktopRelays`), `settings` (10/10), `orcaProfiles` (21/21*), `aiVault` (15/15), `browserPasswords` (18/18*, secret chỉ trong OS keychain), `os_keychain.rs` (`/usr/bin/security -i` hex qua stdin trên macOS, DPAPI Windows, `secret-tool` Linux), `workspaceCleanup`/`workspacePorts`/`localhostWorktreeLabels`, `export` (htmlToPdf).

Chưa: connection pool/writer serialized + `busy_timeout` + fsync bền vững trong `storage.rs`; tích hợp `native/journal-file-lock`; giải mã `electron-safe-storage-v1` (hiện `native/orca-tauri/src/storage.rs:1213` trả `sealed(...)` "Sign in again"); audit chuyển macOS sang `security-framework` FFI; audit log/error path; port `src/main/foreign-sqlite-readers/`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Dữ liệu người dùng không mất, không corrupt khi crash (Priority: P1)

Người dùng làm việc, app crash hoặc máy mất điện; mở lại thì `profile-state.db`, `orca-profile-index.json`, workspaces và cache đều toàn vẹn.

**Why this priority**: Mất dữ liệu là lỗi không thể chấp nhận; đây là rủi ro lớn nhất khi đổi host storage.

**Independent Test**: Ghi liên tục vào `profile-state.db`, `SIGKILL` app giữa chừng, mở lại và chạy `PRAGMA integrity_check` → `ok`, dữ liệu trước crash còn nguyên.

**Acceptance Scenarios**:

1. **Given** DB ở chế độ WAL, **When** app bị kill giữa ghi, **Then** mở lại `integrity_check` trả `ok` và không mất bản ghi đã commit.
2. **Given** `orca-profile-index.json` hỏng, **When** khởi động, **Then** fallback `.bak` được dùng và người dùng không mất profile.

---

### User Story 2 - Secrets nằm trong keychain và không lộ trong log (Priority: P1)

Người dùng lưu token/password; secret nằm trong OS keychain/DPAPI, và không bao giờ xuất hiện trong log, panic message hay IPC error.

**Why this priority**: Rò secret là sự cố bảo mật nghiêm trọng, có thể phải thu hồi bản phát hành.

**Independent Test**: Lưu một token giả, kích hoạt mọi đường log/error; grep toàn bộ `<userData>/logs/` và output IPC → 0 lần xuất hiện token.

**Acceptance Scenarios**:

1. **Given** secret đã lưu, **When** đọc lại qua namespace tương ứng, **Then** nhận đúng giá trị và không log giá trị đó.
2. **Given** lỗi khi đọc keychain, **When** trả lỗi lên renderer, **Then** message không chứa secret (chỉ mã lỗi).

---

### User Story 3 - Người dùng nâng cấp từ Electron không phải đăng nhập lại nếu có thể (Priority: P2)

Người dùng đang đăng nhập trên Electron, nâng cấp lên Tauri; nếu giải mã được `electron-safe-storage-v1` thì giữ phiên, nếu không thì được hướng dẫn đăng nhập lại rõ ràng.

**Why this priority**: Buộc đăng nhập lại là trải nghiệm tệ nhưng chấp nhận được; **không** thông báo gì (silent fail) mới là lỗi nghiêm trọng.

**Independent Test**: Chuẩn bị profile có `account-session.json.enc` định dạng `electron-safe-storage-v1`; mở bằng Tauri và xác nhận hoặc giữ phiên, hoặc hiện luồng `reconnect-required` với lý do.

**Acceptance Scenarios**:

1. **Given** session `electron-safe-storage-v1` giải mã được, **When** mở app, **Then** người dùng vẫn đăng nhập và secret được re-encrypt sang định dạng Tauri.
2. **Given** không giải mã được, **When** mở app, **Then** UI hiển thị "cần đăng nhập lại" với lý do và không crash.

---

### User Story 4 - Password browser lưu an toàn và dùng được (Priority: P3)

Người dùng lưu password cho site; metadata ở `profile-state.db`, secret chỉ trong keychain; điền tự động hoạt động khi embedded browser sẵn sàng.

**Why this priority**: Lưu password sai chỗ là rủi ro; thiếu fillLogin là gap parity đã biết (thuộc phạm vi core browsing của ADR 0005, đã duyệt).

**Independent Test**: Import CSV RFC-4180, kiểm tra metadata trong DB và secret trong keychain; thử `fillLogin` trên browser (nếu đã có ADR 0005).

**Acceptance Scenarios**:

1. **Given** file CSV password, **When** import, **Then** chỉ metadata vào DB, secret vào keychain, không có secret trong DB.
2. **Given** browser child webview chưa được dựng (D4.3a chưa xong dù ADR 0005 đã duyệt), **When** gọi `fillLogin`, **Then** trả `unavailable` có cấu trúc (không giả lập thành công).

### Edge Cases

- Đường dẫn Windows (`USERPROFILE` fallback) cho `keybindings_path` — đã sửa, phải có test.
- DB read-only hoặc bị app khác khóa: không crash, báo lỗi rõ.
- Symlink dưới root được phép: `findSymlinkBelowRoot` phải phân biệt; không follow ra ngoài allowlist.
- File bị khóa bởi app khác (foreign SQLite readers): dùng read-only + immutable copy.
- Keychain bị từ chối/locked: không treo startup, hướng dẫn kết nối lại.
- macOS Keychain qua `/usr/bin/security -i` (hex qua stdin) không được đưa secret lên `argv`.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: `storage.rs` MUST dùng connection pool hoặc writer serialized với `WAL`, `busy_timeout`, và fsync bền vững tương đương `golden-posix-profile-index-fsync`.
- **FR-002**: `storage.rs` MUST tích hợp `native/journal-file-lock` để tránh đụng lock giữa tiến trình.
- **FR-003**: Mọi ghi file quan trọng MUST atomic (temp + fsync + rename).
- **FR-004**: Secrets MUST lưu trong OS keychain (macOS Keychain, Windows DPAPI, Linux Secret Service) qua `os_keychain.rs`; secret KHÔNG lưu trong DB hay file plaintext.
- **FR-005**: macOS keychain MUST truyền hex qua stdin, không lộ secret trên `argv`.
- **FR-006**: Hệ thống MUST phát hiện `electron-safe-storage-v1` và hoặc giải mã + re-encrypt, hoặc trả luồng `reconnect-required` có lý do (liên kết E2).
- **FR-007**: Log, panic message và IPC error MUST NOT chứa token/password/cookie (audit + test tự động).
- **FR-008**: `fs` MUST sandbox theo `allowed_local_fs_roots`; chống path traversal, symlink escape, UNC.
- **FR-009**: File search/large-read MUST hỗ trợ cancellation (`host_cancel`).
- **FR-010**: `session` MUST hỗ trợ `patchEntries`, `applyDesktopRelays`, scrollback persistence.
- **FR-011**: `aiVault` MUST giới hạn root và có security unit test.
- **FR-012**: `browserPasswords` MUST lưu metadata trong `profile-state.db` và secret trong keychain; import CSV RFC-4180.
- **FR-013**: Foreign SQLite readers MUST chạy read-only + immutable copy khi file bị khóa.
- **FR-014**: Toàn bộ namespace D3 MUST có round-trip test + security test path traversal pass trên 3 OS.

### Key Entities

- **StorageConnection**: db path, pool config, WAL mode, busy_timeout, fsync policy.
- **SecretRecord**: account key, protection level (`os`/`plaintext`/`sealed`/`unavailable`), storage backend.
- **SealedSession**: format (`electron-safe-storage-v1`/`orcad-host-key-v1`/`dev-plaintext-v1`), ciphertext, resolution (decrypted/reconnect-required/unreadable).
- **FsRoot**: allowed root path, symlink policy, cancellation token.
- **BrowserCredential**: profile id, origin, username, scheme guard, secret ref.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 0 mất dữ liệu và `integrity_check = ok` sau 20 lần kill giữa ghi (stress).
- **SC-002**: 0 secret xuất hiện trong `<userData>/logs/` sau 10 luồng có dùng token (grep tự động).
- **SC-003**: 100% namespace D3 pass round-trip test + 100% test path traversal pass trên macOS, Windows, Linux.
- **SC-004**: Người dùng có session `electron-safe-storage-v1` hoặc giữ được phiên, hoặc thấy thông báo reconnect rõ ràng trong 100% trường hợp (0 silent fail).
- **SC-005**: Đọc DB khi bị app khác khóa không crash trong 3/3 tình huống (read-only, locked, corrupt).

## Assumptions

- `profile-state.db` schema giữ nguyên với Electron để bảo toàn dữ liệu (theo A2/D3).
- Giải mã `electron-safe-storage-v1` phụ thuộc khả năng truy cập keychain tương đương Electron; nếu không khả thi thì reconnect-required là đường chấp nhận.
- `native/journal-file-lock` đã tồn tại và dùng được làm dependency.
- macOS chuyển sang `security-framework` FFI là cải tiến (audit), không chặn DONE nếu `/usr/bin/security -i` hoạt động an toàn.
