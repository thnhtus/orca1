# C2 — Chuyển IPC theo domain (TODO)

## Quy tắc

Mỗi nhóm xử lý theo chu trình: inventory channel/consumer → contract mới → migrate caller/handler → kiểm thử → xóa handler Electron và preload liên quan. Không để shim IPC chạy dài hạn.

## Nhóm dự kiến (chốt lại theo inventory A1)

Đã chuyển (read-only slice, host Rust): `settings`, `ui`, `onboarding`, `keybindings` (get), `orcaProfiles` (list/authStatus), `platform`, `stats` + event bus `settings.changed`/`ui.stateChanged`. Đánh dấu dưới đây là nhóm có ít nhất một method đã lên host; còn lại TODO.

- [ ] App lifecycle, identity, startup/shutdown, settings. (partial: `settings.get`/`getSync`/`onChanged`)
- [ ] Window/screen/focus, menu, tray, shortcut. (partial: `ui.get`/`onStateChanged`)
- [ ] Dialog, clipboard, shell/protocol/deep links.
- [ ] Filesystem/workspaces, file watch, assets. (partial: `orcaProfiles.list`/`authStatus`; `keybindings.get` file IO)
- [ ] Browser/session/webContents/guest views.
- [ ] Terminal, PTY, process, command execution.
- [ ] Git/source control, SSH, remote hosts.
- [ ] Database, secrets, credentials, keychain. (partial: profile-state DB read-only cho `settings.get`/`ui.get`; keychain còn TODO — D3)
- [ ] Agent/provider, integrations, usage, notifications. (partial: `stats.getSummary`, `onboarding.get`)
- [ ] Plugin/extension surfaces, webview isolation.

## Hoàn tất khi

- Mỗi domain có bảng channel→API mới→consumer→test→PR xóa Electron.
- API được chia command/event theo capability least privilege.
- Không còn channel chưa có owner hoặc đích.
