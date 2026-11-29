# C2 — Chuyển IPC theo domain (TODO)

## Quy tắc

Mỗi nhóm xử lý theo chu trình: inventory channel/consumer → contract mới → migrate caller/handler → kiểm thử → xóa handler Electron và preload liên quan. Không để shim IPC chạy dài hạn.

## Nhóm dự kiến (chốt lại theo inventory A1)

- [ ] App lifecycle, identity, startup/shutdown, settings.
- [ ] Window/screen/focus, menu, tray, shortcut.
- [ ] Dialog, clipboard, shell/protocol/deep links.
- [ ] Filesystem/workspaces, file watch, assets.
- [ ] Browser/session/webContents/guest views.
- [ ] Terminal, PTY, process, command execution.
- [ ] Git/source control, SSH, remote hosts.
- [ ] Database, secrets, credentials, keychain.
- [ ] Agent/provider, integrations, usage, notifications.
- [ ] Plugin/extension surfaces, webview isolation.

## Hoàn tất khi

- Mỗi domain có bảng channel→API mới→consumer→test→PR xóa Electron.
- API được chia command/event theo capability least privilege.
- Không còn channel chưa có owner hoặc đích.
