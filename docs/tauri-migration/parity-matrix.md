# Mandatory Parity Matrix

Gate cho E3.5 (Go/No-Go) và F1 (cutover). Mỗi dòng là một capability **bắt buộc parity**; cột `required` = `yes` nghĩa là thiếu nó **chặn cutover**.

Nguồn: `docs/tauri-migration/README.md`, `docs/tauri-migration/namespace-inventory.md`, `docs/tauri-migration/A1-inventory.md`, [ADR 0004](ADR-0004-pty-daemon.md), [ADR 0005](ADR-0005-embedded-browser.md), [ADR 0006](ADR-0006-plugin-host.md).

## Cột

- **Required v1** — `yes` (chặn F1) / `no` (cho phép bỏ ở v1, phải ghi lý do).
- **Platform exceptions** — ngoại lệ được chấp nhận theo OS.
- **Evidence** — test/journey/benchmark chứng minh.

## Matrix

| #   | Capability                            | Flow người dùng                                                              | Required v1                       | Platform exceptions                    | Evidence                                                                           |
| --- | ------------------------------------- | ---------------------------------------------------------------------------- | --------------------------------- | -------------------------------------- | ---------------------------------------------------------------------------------- |
| 1   | Boot & profile load                   | Mở app, load profile active, render workspace                                | yes                               | —                                      | `golden-fresh-profile-terminal`, `golden-posix-profile-index-fsync`                |
| 2   | Settings / UI / keybindings           | Đổi setting, keybinding, theme                                               | yes                               | macOS native menu khác                 | `ui` 147/147, `settings` 10/10                                                     |
| 3   | File open / edit / save               | Mở file trong editor, sửa, lưu                                               | yes                               | —                                      | `golden-file-open-edit-save`                                                       |
| 4   | Source control                        | Xem diff, stage, commit                                                      | yes                               | —                                      | `golden-source-control-commit`, `golden-source-control-open-diff`                  |
| 5   | Terminal & agent launch               | Tạo terminal, chạy agent CLI, shell sau khi agent exit                       | yes                               | ConPTY chỉ Windows                     | `golden-shell-command`, `golden-agent-tui-launch`, `golden-shell-after-agent-exit` |
| 6   | Terminal crash-survival               | `SIGKILL` host UI → reattach 100% session                                    | yes                               | —                                      | Stress 50 terminal (D2.6/E3.2)                                                     |
| 7   | Remote SSH & `orcad`                  | Kết nối host remote, mở worktree                                             | yes                               | —                                      | `ssh` 29/29, `runtime` 22/22                                                       |
| 8   | Remote E2EE RPC                       | RPC mã hoá tới `orcad`                                                       | yes (baseline)                    | Có thể `deferred` nếu chưa xong ở E3.5 | `runtimeEnvironments` 24/24*                                                       |
| 9   | Embedded browser — core               | Mở website, back/forward/reload, zoom, find-in-page, download, xem localhost | yes                               | WebKitGTK khác Chromium ở vài site     | D4.3a/D4.3b + journey browser                                                      |
| 10  | Embedded browser — Chrome Extensions  | Toolbar, side panel, Web Store, content script                               | **no** (ngoài scope v1, ADR 0005) | —                                      | `support-disabled` có cấu trúc                                                     |
| 11  | Embedded browser — CDP/DevTools nhúng | DevTools docking trong app                                                   | **no** (ngoài scope v1, ADR 0005) | —                                      | Dùng Chrome/Chromium ngoài khi cần                                                 |
| 12  | Plugin catalog & install              | Cài/bật/tắt plugin, consent                                                  | yes                               | —                                      | `plugins` 49/49*                                                                   |
| 13  | Plugin UI frame isolation             | Plugin chạy UI trong frame cô lập                                            | yes (theo ADR 0006)               | —                                      | Test `../` + symlink containment                                                   |
| 14  | Plugin JS worker execution            | Chạy worker plugin                                                           | yes (nếu giữ tính năng)           | Có thể gate nếu cần                    | Test capability deny-by-default                                                    |
| 15  | Secrets & keychain                    | Lưu/đọc API key, browser password                                            | yes                               | Linux `basic_text` cảnh báo            | `os_keychain.rs`, `browserPasswords`                                               |
| 16  | Data upgrade từ Electron              | Mở app trên userData Electron cũ                                             | yes                               | —                                      | 6 test `migration.rs` + E2.3 fixture                                               |
| 17  | Auto-update                           | Check/update/snooze/install                                                  | yes                               | Linux package-install flow             | E1.3 + `updater` 13/13                                                             |
| 18  | Packaging & signing                   | Cài từ installer đã ký                                                       | yes                               | macOS notarization / Windows signing   | E1.1/E1.2                                                                          |
| 19  | OS notifications & TCC                | Notification, quyền Accessibility/Full Disk                                  | yes                               | TCC chỉ macOS                          | `notifications` 9/9, `macosTccPrompts` 5/5                                         |
| 20  | System tray                           | Ẩn vào tray, menu tray                                                       | yes                               | — (D1 open item)                       | D1.3                                                                               |
| 21  | Popout windows                        | Tách pane ra cửa sổ riêng                                                    | yes                               | — (D1 open item)                       | D1.1                                                                               |
| 22  | Deep links / protocol                 | Mở `orca://`                                                                 | yes                               | —                                      | D1.4                                                                               |
| 23  | WSL stack                             | WSL distro, move, drive UNC                                                  | yes (Windows)                     | Chỉ Windows                            | D2.5                                                                               |
| 24  | Emulator / ephemeral VM               | Android emulator stream, ephemeral VM                                        | **no** (v1, đang stub)            | Chỉ khi bật beta                       | `emulator`, `ephemeralVm`                                                          |
| 25  | Speech / STT                          | Dictation, model download                                                    | **no** (v1, đang stub)            | —                                      | `speech`                                                                           |
| 26  | Mobile pairing                        | Pair thiết bị qua QR                                                         | **no** (v1, đang stub)            | —                                      | `mobile`                                                                           |
| 27  | `legacyRelayBridge`                   | Shim tương thích relay cũ                                                    | **no** (bỏ ở v1)                  | —                                      | Có chủ đích no-op                                                                  |

## Quy tắc cập nhật

1. Thêm/bớt dòng phải ghi lý do trong commit message.
2. Dòng `required: yes` mà thiếu evidence → E3.5 phải fail.
3. Dòng `required: no` phải kèm lý do (scope ADR hoặc quyết định sản phẩm), không được để trống.
4. Ngoại lệ nền tảng phải nêu cụ thể (không dùng "OS differences").
