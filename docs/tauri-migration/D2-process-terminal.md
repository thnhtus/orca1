# D2 — Process, terminal, PTY, shell & WSL (ĐANG LÀM — ADR 0004 + probe xong)

Mục tiêu: thay thế hoàn toàn `node-pty` và quản lý tiến trình từ Electron main bằng kiến trúc Rust native (kết nối Terminal Daemon ở Giai đoạn 1 → thay bằng `orca-pty-daemon` Rust ở Giai đoạn 2) bảo đảm hiệu năng terminal, cold-park/restore và không rò rỉ process trên macOS, Linux, Windows/WSL.

**Phụ thuộc:** A1.3 (inventory native crates), B1.3 (graceful shutdown), D3 (session scrollback storage).
**Namespaces thuộc đợt này:** `pty` (66), `shell` (10/15 còn lại), `terminalPreview` (6), `hooks` (4), `agentStatus` (21), `automations` (5), `wsl` (3), `wslMove` (15), `wslDriveProject` (2), `wslDriveUnc` (3), `pwsh` (1), `gitBash` (1), `emulator` (12), `ephemeralVm` (19).

## Danh sách task chi tiết

### D2.1 — ADR kiến trúc PTY & daemon ([ADR 0004](ADR-0004-pty-daemon.md)) (DONE)

- [x] Chốt kiến trúc 2 giai đoạn tại [ADR-0004-pty-daemon.md](ADR-0004-pty-daemon.md): không nhúng PTY vào process UI; Giai đoạn 1 dùng Rust client kết nối Terminal Daemon (`PROTOCOL_VERSION = 63`), Giai đoạn 2 thay bằng `orca-pty-daemon` Rust trước F1.
- [x] Tạo nền tảng `native/orca-tauri/src/daemon_client.rs` kiểm tra liveness endpoint không phá hủy (tuân thủ bất biến `src/main/daemon/AGENTS.md` + 2 unit tests).

### D2.2 — Vòng đời terminal & `pty` core (TODO)

- [ ] Port CRUD & I/O: tạo PTY, ghi stdin, resize (cols/rows), phát data/exit events, mã thoát, cwd/title tracking, signal (`SIGINT`, `SIGTERM`, `SIGKILL`).
- [ ] Port scrollback, cold-park/reveal (giữ parity benchmark `bench:cold-park-reveal` / `bench:cold-park-resource`), khôi phục terminal lúc startup (`prepareTerminalStartupRestoration`, `recoverLegacyWorkerTerminalsForRendererStartup`).
- [ ] Port `terminalPreview` (6 members) phục vụ dashboard/mini-preview.

### D2.3 — Shell discovery, login env & process cleanup (TODO)

- [ ] Port `shell` (15 members): dò tìm shell khả dụng (`zsh`, `bash`, `fish`, `pwsh`, `cmd`, `gitBash`), nạp login environment an toàn không treo startup.
- [ ] Port process tree tracking & orphan cleanup: Job Object trên Windows, process group (`setsid` / `killpg`) trên macOS/Linux — bảo đảm 0 tiến trình mồ côi khi đóng tab, thoát app hoặc crash.
- [ ] Tái sử dụng `native/socket-owner-macos` và `native/process-footprint-macos` khi kiểm tra sở hữu socket/tài nguyên tiến trình.

### D2.4 — Agent hooks, `agentStatus`, `provider-exec` & `automations` (TODO)

- [ ] Port `hooks` (4 members): hook IPC/socket server (tái sử dụng `native/windows-agent-hook` trên Windows) và chuyển tiếp sự kiện sang `agentStatus` (21 members).
- [ ] Tích hợp `native/provider-exec` cho thực thi provider/agent CLI; kiểm tra thoát sạch khi người dùng hủy tác vụ.
- [ ] Port `automations` (5 members): bộ lập lịch và chạy tác vụ tự động nền.

### D2.5 — Windows WSL stack (`wsl*`), `emulator` & `ephemeralVm` (TODO)

- [ ] Port `wsl` (3), `pwsh` (1), `gitBash` (1), `wslDriveProject` (2), `wslDriveUnc` (3) — tách riêng module `#[cfg(target_os = "windows")]` với mock/contract test đa nền tảng.
- [ ] Port `wslMove` (15 members) **và hoàn thiện write-fence `assertWslMoveProjectWritable`** (đóng gap parity đã ghi nhận ở `sparsePresets` C1).
- [ ] Port `emulator` (12 members: `adb`/`scrcpy` frame stream) và `ephemeralVm` (19 members: VM lifecycle).

### D2.6 — Kiểm thử chịu tải & rò rỉ tiến trình (TODO)

- [ ] Stress test: mở/đóng liên tục 50 terminal, xả output lớn, sleep/wake máy, tắt đột ngột app (`SIGKILL`) rồi kiểm tra không rò rỉ FD/child process.
- [ ] Chạy parity với `smoke:windows-pty-native-capability` trên Windows và golden journeys `golden-agent-tui-launch` / `golden-shell-after-agent-exit`.

## Hoàn tất khi

- [ ] Terminal, shell và agent hooks hoạt động end-to-end trên macOS, Linux, Windows (+ WSL).
- [ ] Không còn `node-pty` trong đường chạy desktop chính.
- [ ] 0 process/FD leak sau stress test & crash test.
