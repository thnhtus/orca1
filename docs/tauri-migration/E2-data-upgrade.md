# E2 — Nâng cấp dữ liệu từ bản Electron (ĐANG LÀM)

Mục tiêu: bảo đảm người dùng hiện tại nâng cấp từ Orca Electron sang Orca Tauri **không mất bất kỳ dữ liệu nào** (profile, DB, cài đặt, phím tắt, workspaces, session, tài khoản), luôn có backup trước khi thay đổi và có đường phục hồi rõ ràng nếu lỗi giữa chừng.

**Phụ thuộc:** D3 (storage & keychain), E1 (installer/upgrade path).

## Danh sách task chi tiết

### E2.1 — Bản đồ đầy đủ mọi vị trí dữ liệu Electron trên 3 OS (XONG — xem [E2.1-data-locations.md](E2.1-data-locations.md))

- [x] Liệt kê chính xác đường dẫn đọc/ghi trên macOS (`~/Library/Application Support/orca`), Windows (`%APPDATA%\orca`), Linux (`$XDG_CONFIG_HOME/orca`) và thư mục ngoài (`~/.orca/keybindings.json`, `~/orca/workspaces`):
  - `orca-profile-index.json` (+ `.bak`)
  - `profiles/<id>/profile-state.db` (+ `-wal`/`-shm`)
  - `profiles/<id>/orca-workspace-space-analysis.json`
  - `orca-stats.json`, `orca-github-cache.db` (sidecar cũ)
  - Credentials / session sealed bằng `electron-safe-storage-v1` (macOS Keychain / Windows DPAPI / Linux Secret Service)
  - Browser partition data (cookies, localStorage, extensions data) nếu ADR 0005 quyết định giữ
  - Scrollback logs, crash reports, AI vault DB, skills & plugins đã cài.
- [x] Khẳng định nguyên tắc **giữ nguyên thư mục dữ liệu** của Orca (không đổi sang đường dẫn mới làm người dùng mất profile).

### E2.2 — Cơ chế migration có version, backup & rollback (ĐANG LÀM — code xong, thiếu fixture E2.3)

Đã implement tại `native/orca-tauri/src/migration.rs` (`CURRENT_MIGRATION_VERSION = 1`) và chạy trong `setup()` qua `run_startup_migration`.

- [x] Thiết kế `migration-state.json` (versioned schema) chạy 1 lần lúc khởi động lần đầu của Tauri host:
  1. Tạo snapshot backup toàn bộ metadata + `profile-state.db` (`profiles/<id>/backups/pre-tauri-<timestamp>/`) **trước** khi ghi bất kỳ thay đổi nào.
  2. Chạy bước kiểm tra toàn vẹn SQLite (`PRAGMA integrity_check`).
  3. Di chuyển/dọn dữ liệu cần chuyển đổi: đã phát hiện `account-session.json.enc` định dạng `electron-safe-storage-v1` và ghi vào `sealedElectronSessions` của migration report; hộp thoại `reconnect-required` hiện dùng alert native (`migration::notify_reconnect_required`) liệt kê profile cần đăng nhập lại.
  4. Ghi marker hoàn tất atomic (`write temp + fsync + rename`).
- [x] Đường phục hồi khi migration fail giữa chừng: tự động `restore_backup` rồi trả `MigrationFailure { message, backup_path }`; `setup()` gọi `notify_migration_failure` → alert native kèm đường dẫn backup và nút **Open Backup Folder** (`os_shell::reveal_in_file_manager`), đồng thời ghi `host_log` `migration_failed`.

### E2.3 — Kiểm thử nâng cấp trên bộ fixture dữ liệu thật (ĐANG LÀM — 4/5 kịch bản có test Rust)

- [x] Tạo bộ fixture nâng cấp đại diện (test Rust trong `native/orca-tauri/src/migration.rs`):
  - Profile mới (clean install) — `clean_install_writes_marker_without_backup`
  - Nhiều profile, DB lớn — `multi_profile_upgrade_backs_up_all_profiles`, `crashed_wal_left_by_electron_keeps_every_row` (5.000 row trong `-wal` chưa checkpoint)
  - Profile bị corrupt 1 phần — `upgrades_existing_wal_profile_creates_backup_and_detects_sealed_session`, `corrupt_profile_db_triggers_rollback_and_does_not_write_marker`
  - "Crash" giữa migration — `interrupted_migration_reruns_to_completion` (snapshot cũ còn lại nhưng không bị dùng lại/ghi đè)
- [x] Viết tài liệu chính sách downgrade — [E2-downgrade-policy.md](E2-downgrade-policy.md)
- [ ] Chạy suite trên Windows & Linux thật (macOS xanh, 6/6 test pass) — phụ thuộc B1.4.

Còn thiếu so với "Hoàn tất khi": chạy suite trên Windows & Linux thật (phụ thuộc B1.4). Hộp thoại lỗi + nút mở folder backup và notice `reconnect-required` đã xong 2026-12-09 (native alert 3 OS).

## Hoàn tất khi

- [ ] 100% kịch bản nâng cấp (clean, multi-profile, large DB, partial corrupt, crash giữa migration) pass trên macOS, Windows, Linux.
- [ ] Không mất cài đặt, keybindings, workspaces, repos hay profile state.
- [ ] UX cho credential/session cần đăng nhập lại (nếu không giải mã trực tiếp được `safeStorage`) rõ ràng, không gây lỗi ẩn.
