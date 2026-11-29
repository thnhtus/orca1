# D2 — Process, terminal, PTY (TODO)

## Việc cần làm

- [ ] Quyết định nơi chạy PTY/process (Rust native, Node sidecar có thời hạn, hay kết hợp) và ghi ADR.
- [ ] Port vòng đời terminal: tạo, ghi, resize, scrollback, restore, exit code, cleanup khi app thoát.
- [ ] Đảm bảo tương thích shell hiện có trên macOS/Linux/Windows (bash, zsh, fish, pwsh, cmd, WSL).
- [ ] Port process tree/kill, signals, orphan cleanup và job control.
- [ ] Port các hook/agent process, provider exec và tiến trình nền cần thiết.
- [ ] Test tải và rò rỉ: mở/đóng nhiều terminal, app quit, crash, sleep/wake.

## Hoàn tất khi

- Terminal và agent process hoạt động end-to-end trên từng OS.
- Không còn `node-pty`/Electron cho đường chạy chính.
- Không rò rỉ process khi tắt app hoặc crash.
