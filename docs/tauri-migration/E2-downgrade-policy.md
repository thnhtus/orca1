# E2 Downgrade Policy

Electron → Tauri là one-way migration: khi Tauri app chạy thì Electron app không được chạy đồng thời (chiến lược downgrade).

## Policy

| Trạng thái                               | Hành vi                                                                                                                               |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| Tauri app chạy (lockfile có)             | Electron app detect lockfile → **abort startup** + message: "Orca Tauri đang chạy. Hãy đóng Tauri trước khi mở Electron (downgrade)." |
| Electron app chạy (lockfile Electron có) | Tauri app detect lockfile Electron → **abort startup** + message tương tự                                                             |
| Cả 2 không chạy                          | Cho phép migration + startup bình thường                                                                                              |

## Lockfile

- Electron: `~/.orca/electron-run.lock` (atomic create on main boot, remove on exit)
- Tauri: `~/.orca/tauri-run.lock` (same)

Tauri app **không** auto-delete lockfile Electron (để tránh xóa của phiên Electron thật). Nếu user muốn downgrade, phải đóng Electron trước.

## Upgrade (E2.3)

- Tauri app không có upgrade path (mặc định là target state)
- Downgrade = đóng Tauri, mở Electron (Electron không migrate ngược)

## FR-012

| Scenario                                                       | Hành vi                                                    |
| -------------------------------------------------------------- | ---------------------------------------------------------- |
| User đóng Tauri, mở Electron                                   | Electron abort + hướng dẫn (chưa hỗ trợ downgrade tự động) |
| User xóa `~/.orca/tauri-migration-marker.json` + xóa Tauri app | Electron hoạt động bình thường với data cũ                 |

## Test

- `tauri_migration_lock_test.rs`: assert 2 app không chạy cùng lúc
- `electron_e2e_downgrade_test.sh`: simulate lockfile → assert Electron abort
