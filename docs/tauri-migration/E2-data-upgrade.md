# E2 — Nâng cấp dữ liệu từ bản Electron (TODO — 0%)

Mục tiêu: bảo đảm người dùng hiện tại nâng cấp từ Orca Electron sang Orca Tauri **không mất bất kỳ dữ liệu nào** (profile, DB, cài đặt, phím tắt, workspaces, session, tài khoản), luôn có backup trước khi thay đổi và có đường phục hồi rõ ràng nếu lỗi giữa chừng.

**Phụ thuộc:** D3 (storage & keychain), E1 (installer/upgrade path).

## Danh sách task chi tiết

### E2.1 — Bản đồ đầy đủ mọi vị trí dữ liệu Electron trên 3 OS (TODO)

- [ ] Liệt kê chính xác đường dẫn đọc/ghi trên macOS (`~/Library/Application Support/orca`), Windows (`%APPDATA%\orca`), Linux (`$XDG_CONFIG_HOME/orca`) và thư mục ngoài (`~/.orca/keybindings.json`, `~/orca/workspaces`):
  - `orca-profile-index.json` (+ `.bak`)
  - `profiles/<id>/profile-state.db` (+ `-wal`/`-shm`)
  - `profiles/<id>/orca-workspace-space-analysis.json`
  - `orca-stats.json`, `orca-github-cache.db` (sidecar cũ)
  - Credentials / session sealed bằng `electron-safe-storage-v1` (macOS Keychain / Windows DPAPI / Linux Secret Service)
  - Browser partition data (cookies, localStorage, extensions data) nếu ADR 0005 quyết định giữ
  - Scrollback logs, crash reports, AI vault DB, skills & plugins đã cài.
- [ ] Khẳng định nguyên tắc **giữ nguyên thư mục dữ liệu** của Orca (không đổi sang đường dẫn mới làm người dùng mất profile).

### E2.2 — Cơ chế migration có version, backup & rollback (ĐANG LÀM — code xong, thiếu fixture E2.3)

Đã implement tại `native/orca-tauri/src/migration.rs` (`CURRENT_MIGRATION_VERSION = 1`) và chạy trong `setup()` qua `run_startup_migration`.

- [x] Thiết kế `migration-state.json` (versioned schema) chạy 1 lần lúc khởi động lần đầu của Tauri host:
  1. Tạo snapshot backup toàn bộ metadata + `profile-state.db` (`profiles/<id>/backups/pre-tauri-<timestamp>/`) **trước** khi ghi bất kỳ thay đổi nào.
  2. Chạy bước kiểm tra toàn vẹn SQLite (`PRAGMA integrity_check`).
  3. Di chuyển/dọn dữ liệu cần chuyển đổi: đã phát hiện `account-session.json.enc` định dạng `electron-safe-storage-v1` và ghi vào `sealedElectronSessions` của migration report (UX re-connect chưa làm).
  4. Ghi marker hoàn tất atomic (`write temp + fsync + rename`).
- [x] Đường phục hồi khi migration fail giữa chừng: tự động `restore_backup` rồi trả lỗi kèm đường dẫn backup (hộp thoại lỗi/nút mở folder log-backup **chưa** làm — hiện chỉ ghi `host_log` event `migration_failed`).

### E2.3 — Kiểm thử nâng cấp trên bộ fixture dữ liệu thật (TODO)

- [ ] Tạo bộ fixture nâng cấp đại diện:
  - Profile mới (clean install)
  - Profile nâng cấp từ nhiều phiên bản Electron cũ (nhiều profile, >20 repos/worktrees, DB lớn, có keybindings custom, sparsePresets, AI vault)
  - Profile bị corrupt 1 phần (`orca-profile-index.json` lỗi → fallback `.bak`, DB có WAL chưa checkpoint)
  - Tình huống mất điện / `SIGKILL` ngay giữa quá trình migration.
- [ ] Viết tài liệu hỗ trợ người dùng nêu rõ hành vi nếu cố downgrade về bản Electron cũ (chính sách hỗ trợ và cách khôi phục từ thư mục backup).

## Hoàn tất khi

- [ ] 100% kịch bản nâng cấp (clean, multi-profile, large DB, partial corrupt, crash giữa migration) pass trên macOS, Windows, Linux.
- [ ] Không mất cài đặt, keybindings, workspaces, repos hay profile state.
- [ ] UX cho credential/session cần đăng nhập lại (nếu không giải mã trực tiếp được `safeStorage`) rõ ràng, không gây lỗi ẩn.
