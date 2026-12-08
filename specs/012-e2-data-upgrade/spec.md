# Feature Specification: E2 — Upgrade data from Electron builds

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — `migration.rs` đã implement (marker v1, backup, heal index, checkpoint + integrity_check, rollback, phát hiện sealed session). Còn: bản đồ dữ liệu đầy đủ 3 OS (E2.1), fixture nâng cấp thật (E2.3), UX reconnect, hộp thoại lỗi + mở folder backup.

**Input**: Work item E2 trong `docs/tauri-migration/E2-data-upgrade.md`.

## Ngữ cảnh

Đã có trong `native/orca-tauri/src/migration.rs` (`CURRENT_MIGRATION_VERSION = 1`, chạy trong `setup()` qua `run_startup_migration`):

1. `migration-state.json` versioned marker, atomic write (temp + fsync + rename).
2. Backup toàn bộ metadata + `profile-state.db` vào `profiles/<id>/backups/pre-tauri-<timestamp>/` **trước** khi ghi bất cứ gì.
3. `heal_corrupt_profile_index` (fallback `.bak`).
4. `verify_and_checkpoint_db` (`PRAGMA wal_checkpoint(TRUNCATE)` + `integrity_check`), `restore_backup` khi fail.
5. `is_electron_sealed_session` phát hiện `format == "electron-safe-storage-v1"` → ghi vào `sealedElectronSessions`.

Đã có test trong `migration.rs` (bao gồm fixture `{"format":"electron-safe-storage-v1","ciphertext":"abc"}`).

Chưa: bản đồ dữ liệu đầy đủ (E2.1), fixture nâng cấp đại diện (E2.3), UX reconnect, hộp thoại lỗi/nút mở folder backup.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng nâng cấp và giữ nguyên mọi thứ (Priority: P1)

Người dùng đang dùng Orca Electron có 3 profile, 40 repo, keybindings tuỳ chỉnh, sparse presets, AI vault; cài bản Tauri và thấy tất cả vẫn còn.

**Why this priority**: Mất dữ liệu khi nâng cấp là lỗi không thể sửa sau khi phát hành, ảnh hưởng toàn bộ người dùng hiện hữu.

**Independent Test**: Dựng fixture dữ liệu Electron đầy đủ, chạy bản Tauri, so sánh từng mục (profiles, repos, keybindings, sparsePresets, aiVault) → 100% khớp.

**Acceptance Scenarios**:

1. **Given** profile Electron có keybindings tuỳ chỉnh, **When** mở bản Tauri, **Then** keybindings giữ nguyên và áp dụng.
2. **Given** 40 repo/worktree đã cấu hình, **When** mở bản Tauri, **Then** danh sách repo/worktree đầy đủ, không mất entry.
3. **Given** AI vault có session, **When** mở bản Tauri, **Then** session liệt kê được và resume được.

---

### User Story 2 - Migration fail thì có backup và đường lùi (Priority: P1)

Nếu migration lỗi giữa chừng (DB hỏng, mất điện), app không mở ở trạng thái nửa vời; người dùng có backup và thấy thông báo rõ.

**Why this priority**: Migration nửa vời tệ hơn không migrate; người dùng cần đường phục hồi tin cậy.

**Independent Test**: Cố tình làm `integrity_check` fail, chạy migration; xác nhận backup được restore và app báo lỗi kèm đường dẫn backup.

**Acceptance Scenarios**:

1. **Given** DB bị corrupt, **When** chạy migration, **Then** backup được restore và app trả lỗi kèm đường dẫn backup.
2. **Given** app bị `SIGKILL` giữa migration, **When** khởi động lại, **Then** migration chạy lại an toàn từ marker hoặc restore backup; không có trạng thái nửa vời.

---

### User Story 3 - Người dùng phải đăng nhập lại thì được báo rõ (Priority: P2)

Nếu session `electron-safe-storage-v1` không giải mã được, người dùng thấy thông báo "cần đăng nhập lại" kèm lý do, không phải app im lặng coi như đã đăng xuất.

**Why this priority**: Silent sign-out làm người dùng tưởng mất tài khoản/dữ liệu.

**Independent Test**: Fixture có `account-session.json.enc` sealed; mở app; xác nhận UI hiện reconnect prompt (hoặc giữ phiên nếu giải mã được).

**Acceptance Scenarios**:

1. **Given** session sealed không giải mã được, **When** mở app, **Then** UI hiện "cần đăng nhập lại" với lý do, không crash, không silent.
2. **Given** migration report có `sealedElectronSessions`, **When** mở app, **Then** báo cáo được hiển thị cho người dùng (hoặc ghi log mức người dùng thấy).

---

### User Story 4 - Có bộ fixture đại diện để test nâng cấp (Priority: P2)

QA có bộ fixture chuẩn (clean, multi-profile, DB lớn, corrupt một phần, crash giữa migration) để chạy lặp lại trên 3 OS.

**Why this priority**: Không có fixture thì mỗi lần sửa migration phải tự dựng lại, và lỗi chỉ lộ ra ở production.

**Independent Test**: Chạy suite fixture trên macOS, Windows, Linux; 5/5 kịch bản pass.

**Acceptance Scenarios**:

1. **Given** fixture "corrupt index", **When** chạy migration, **Then** fallback `.bak` dùng đúng và app mở được.
2. **Given** fixture "DB lớn + WAL chưa checkpoint", **When** chạy, **Then** checkpoint + integrity_check pass và dữ liệu đầy đủ.
3. **Given** fixture "crash giữa migration", **When** chạy lại, **Then** kết thúc thành công, không mất dữ liệu.

### Edge Cases

- Windows: `%APPDATA%\orca` và `USERPROFILE` fallback; đường dẫn Unicode.
- Linux: `$XDG_CONFIG_HOME/orca` và thư mục ngoài (`~/.orca/keybindings.json`, `~/orca/workspaces`).
- macOS: `~/Library/Application Support/orca`.
- Marker `migration-state.json` tồn tại nhưng version cũ hơn → phải nâng version, không bỏ qua.
- Backup folder đã tồn tại (chạy lại) → không được ghi đè backup cũ.
- Không đổi thư mục dữ liệu (nguyên tắc bắt buộc) — nếu đổi, người dùng mất profile.
- Người dùng cố downgrade về Electron sau khi đã migrate → cần chính sách + tài liệu rõ.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Hệ thống MUST giữ nguyên thư mục dữ liệu Orca trên cả 3 OS (macOS `~/Library/Application Support/orca`, Windows `%APPDATA%\orca`, Linux `$XDG_CONFIG_HOME/orca`).
- **FR-002**: Hệ thống MUST có bản đồ đầy đủ mọi vị trí dữ liệu Electron đọc/ghi, gồm cả thư mục ngoài (`~/.orca/keybindings.json`, `~/orca/workspaces`).
- **FR-003**: Migration MUST chạy 1 lần lúc boot lần đầu với marker versioned (`migration-state.json`).
- **FR-004**: Migration MUST tạo backup full (metadata + DB) TRƯỚC khi ghi bất kỳ thay đổi, vào `profiles/<id>/backups/pre-tauri-<timestamp>/`.
- **FR-005**: Migration MUST chạy `PRAGMA wal_checkpoint(TRUNCATE)` + `integrity_check` và rollback (`restore_backup`) khi fail.
- **FR-006**: Migration MUST atomic ghi marker (temp + fsync + rename).
- **FR-007**: Hệ thống MUST phát hiện session `electron-safe-storage-v1`/`orcad-host-key-v1` và đưa vào báo cáo (`sealedElectronSessions`).
- **FR-008**: UI MUST hiển thị luồng `reconnect-required` rõ ràng khi không giải mã được session.
- **FR-009**: UI MUST hiển thị lỗi migration kèm đường dẫn backup và nút mở folder backup.
- **FR-010**: Hệ thống MUST có bộ fixture: clean install, multi-profile nhiều version, DB lớn, corrupt một phần, crash giữa migration.
- **FR-011**: Suite fixture MUST chạy được trên macOS, Windows, Linux.
- **FR-012**: Phải có tài liệu chính sách downgrade về Electron và cách khôi phục từ backup.
- **FR-013**: Migration MUST bảo toàn: profiles, `profile-state.db`, keybindings, sparsePresets, workspaces, repos, AI vault, session (hoặc reconnect rõ ràng).

### Key Entities

- **MigrationMarker**: version, completedAt, steps, backups, sealedElectronSessions.
- **BackupSnapshot**: profile id, timestamp, path, contents (metadata + db), integrity result.
- **DataLocation**: OS, path template, kind (db/json/keybindings/workspaces/browser-partition/scrollback/crash-reports), read/write.
- **UpgradeFixture**: name, contents, expected post-migration state, failure injection.
- **ReconnectNotice**: account, reason, remediation (sign in again / restore backup).

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 5/5 kịch bản nâng cấp (clean, multi-profile, DB lớn, corrupt một phần, crash giữa) pass trên 3 OS.
- **SC-002**: 0 mất cài đặt/keybindings/workspaces/repos/profile-state sau nâng cấp (so sánh trước/sau).
- **SC-003**: 100% trường hợp session không giải mã được đều hiển thị reconnect rõ ràng (0 silent sign-out).
- **SC-004**: Migration chạy lại sau crash luôn kết thúc thành công trong 3/3 lần thử.
- **SC-005**: 0 thay đổi đường dẫn dữ liệu so với Electron (kiểm bằng so sánh path).

## Assumptions

- `migration.rs` hiện tại là nền tảng đúng; E2 chỉ mở rộng và kiểm chứng, không viết lại từ đầu.
- Giải mã `electron-safe-storage-v1` có thể không khả thi trên một số nền tảng; `reconnect-required` là đường chấp nhận được (liên kết D3.2).
- Fixture có thể chứa dữ liệu giả (không chứa secret thật); kích thước DB lớn được tổng hợp sinh ra.
- Test cài đặt từ bản Electron cuối thuộc E1.4, không lặp lại ở E2.
