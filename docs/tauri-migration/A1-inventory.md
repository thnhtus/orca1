# A1 — Inventory Electron surface (ĐANG LÀM)

Mục tiêu: có danh mục chính xác, khử trùng lặp của mọi thứ Electron đang cung cấp, gắn với consumer và miền sản phẩm, làm đầu vào cho các đợt sau.

## Snapshot tĩnh (2026-11-27)

Các số dưới đây được tạo từ regex/static scan trong `inventory/`, chưa phải xác nhận semantic đầy đủ. Dùng để định cỡ và chia miền; không dùng làm tiêu chí xóa handler hoặc kết luận parity.

- `inventory/surface-inventory.json`: 12.415 file TS trong `src/main`; 735 file có import Electron; 1.035 chỗ đăng ký IPC, 999 channel khác nhau đã resolve, 18 biểu thức chưa resolve.
- 244 file TS trong `src/preload`; 183 file có export `*Api`; 1.083 channel literal khác nhau.
- 11.825 file TS/TSX renderer, 0 import Electron; 6 web shim/fallback files. Renderer literal IPC chỉ là 9; nhiều lời gọi đi qua wrapper/API.
- 99 domain IPC có tên. Dải lớn nhất: `browser` (73), `gh` (59), `pty` (52), `git` (49), `runtimeEnvironments` (41), `fs` (39), `plugins` (37), `worktrees` (29), `jira` (28), `gitlab` (28), `linear` (24).
- Electron API tham chiếu trong file import Electron: `BrowserWindow` 497 refs/175 files; `session` 1.158/220; `app` 940/226; `ipcMain` 1.565/235; `dialog` 146/51; `shell` 124/49; `clipboard` 136/22; `protocol` 99/60; `autoUpdater` 44/13; `powerMonitor` 60/17. Đây là lexical counts, không phải số call sites thực.
- Các API khác cần phân loại theo source: PTY package 72 files; `ssh2` 58; SQLite keywords 23; fs-watch 14. Keyword scan không chứng minh đầy đủ dependency hay ownership.

## Việc cần làm

- [ ] Tạo inventory IPC: channel, `handle`/`on`/`send`, payload schema, consumer (preload export → renderer call site), miền sản phẩm, OS liên quan.
- [ ] Tạo inventory preload exports: `src/preload/api`, `src/preload/index.ts`, các preload chuyên biệt (browser, plugin, native-chat, document-preview).
- [ ] Tạo inventory Electron API dùng trong `src/main`: `BrowserWindow`, `WebContentsView`, `session`, `protocol`, `dialog`, `shell`, `clipboard`, `Menu`, `Tray`, `globalShortcut`, `Notification`, `powerMonitor`, `screen`, `autoUpdater`, `utilityProcess`, `MessagePortMain`.
- [ ] Tạo inventory process/PTY/terminal, filesystem watch, SQLite/native addons, SSH, Git, browser.
- [ ] Tạo inventory build/packaging: `electron.vite.config.ts`, `config/scripts/desktop-build`, installer, updater manifest, code signing/notarization.
- [ ] Gắn mỗi mục một đích: Tauri plugin, Rust command, giữ TypeScript sau boundary mới, hoặc bỏ.
- [ ] Đo lại số liệu đã nêu trong `README.md` bằng lệnh thật, ghi ngày và lệnh đã chạy.

## Lệnh khảo sát đã dùng (tham chiếu, không phải bằng chứng đầy đủ)

```bash
grep -rhoE "ipcMain\.(handle|on)\(['\"]([^'\"]+)['\"]" src/main --include=*.ts
find src/preload -name "*.ts" | wc -l
grep -rln "from 'electron'" src/main --include=*.ts | wc -l
```

## Hoàn tất khi

- Inventory có thể truy vấn theo miền và theo consumer; không còn mục "chưa rõ đích".
- Mỗi miền có owner, OS, mức rủi ro và thứ tự chuyển.
- Có danh sách tính năng bắt buộc parity dùng cho E3/F1.
