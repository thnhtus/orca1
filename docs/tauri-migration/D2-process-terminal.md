# D2 — Process, terminal, PTY, shell & WSL (ĐANG LÀM — ADR 0004 + paired daemon client + `pty` 66/66 DONE)

Mục tiêu: thay thế hoàn toàn `node-pty` và quản lý tiến trình từ Electron main bằng kiến trúc Rust native (kết nối Terminal Daemon ở Giai đoạn 1 → thay bằng `orca-pty-daemon` Rust ở Giai đoạn 2) bảo đảm hiệu năng terminal, cold-park/restore và không rò rỉ process trên macOS, Linux, Windows/WSL.

**Phụ thuộc:** A1.3 (inventory native crates), B1.3 (graceful shutdown), D3 (session scrollback storage).
**Namespaces thuộc đợt này:** `pty` (**66/66 DONE**), `shell` (15/15 DONE), `terminalPreview` (6/6 DONE), `hooks` (4/4 DONE), `agentStatus` (21/21 DONE), `automations` (5/5 DONE), `wsl` (3/3 DONE), `pwsh` (1/1 DONE), `gitBash` (1/1 DONE), và nhóm `WIRED (STUB)`: `wslMove` (15/15), `wslDriveProject` (2/2), `wslDriveUnc` (3/3), `emulator` (12/12), `ephemeralVm` (19/19).

## Danh sách task chi tiết

### D2.1 — ADR kiến trúc PTY & daemon ([ADR 0004](ADR-0004-pty-daemon.md)) (ĐANG LÀM — ADR 0004 **Accepted** 2026-12-08; client Giai đoạn 1 đã dựng; Giai đoạn 2 phải xong trước F1)

- [ ] Duyệt [ADR-0004-pty-daemon.md](ADR-0004-pty-daemon.md) (đã viết nháp kiến trúc 2 giai đoạn: không nhúng PTY vào process UI; Giai đoạn 1 dùng Rust client kết nối Terminal Daemon `PROTOCOL_VERSION = 63`, Giai đoạn 2 thay bằng `orca-pty-daemon` Rust trước F1).
- [x] Tạo nền tảng `native/orca-tauri/src/daemon_client.rs` kiểm tra liveness endpoint không phá hủy (tuân thủ bất biến `src/main/daemon/AGENTS.md`) và client cặp `control` + `stream` bền vững trên Unix socket (`PersistentDaemonClient` + 4 unit tests).

### D2.2 — Vòng đời terminal & `pty` core (`pty` 66/66 DONE; chờ `orca-pty-daemon` Rust)

- [x] Port lớp RPC & streaming cốt lõi trên macOS/Linux (`domains/pty.rs` + `daemon_client.rs`): `spawn` (`createOrAttach`), `write`, `resize`, `kill`, `signal`, `getCwd`, `getSize`, `hasPty`, `clearBuffer`, `resetInputModes`, `listSessions` và đẩy `pty:data` / `pty:exit` live qua `PersistentDaemonClient`.
- [x] Hoàn thiện Windows Named Pipe RPC/stream (`windows_daemon_pipe_path` + duplex pipe client trong `daemon_client.rs`) và đủ **66/66 members** (`domains/pty.rs` — 61 routes + unit tests): delivery flow control/debug snapshot, `inspectProcess`/`killFenced`, `moveLeafToNewTab`, `getMainBufferSnapshot`, `getGoneSessionIds`, serializer generation coordination & toàn bộ `pty.management` (9 routes).
- [ ] Port `orca-pty-daemon` Rust (Giai đoạn 2 ADR 0004) + scrollback/cold-park/restore lúc startup (`prepareTerminalStartupRestoration`); đã nối `terminalPreview` (**6/6 DONE**: `connect`/`input`/`fit`/`ack`/`unsubscribe`/`onData`).

### D2.3 — Shell discovery, login env & process cleanup (ĐANG LÀM)

- [x] Đã nối `shell` (**15/15 DONE** trong [D1](D1-os-shell.md) / `domains/shell.rs` + `os_shell.rs`) và probe `pwsh` (1/1), `gitBash` (1/1); còn dò tìm shell khả dụng (`zsh`, `bash`, `fish`, `pwsh`, `cmd`, `gitBash`) & nạp login environment an toàn không treo startup cho PTY daemon.
- [ ] Port process tree tracking & orphan cleanup: Job Object trên Windows, process group (`setsid` / `killpg`) trên macOS/Linux — bảo đảm 0 tiến trình mồ côi khi đóng tab, thoát app hoặc crash.
- [ ] Tái sử dụng `native/socket-owner-macos` và `native/process-footprint-macos` khi kiểm tra sở hữu socket/tài nguyên tiến trình.

### D2.4 — Agent hooks, `agentStatus`, `provider-exec` & `automations` (ĐANG LÀM)

- [x] Port `hooks` (**4/4 DONE**: `check`, `inspectSetupScriptImports`, `readIssueCommand`, `writeIssueCommand`), `automations` (**5/5 DONE**: `listExternalManagerForOwner`, `runExternalActionForOwner`, `retainExternalScopes`, `snapshotWorkspaceName`, `onChanged`), và `agentStatus` (**21/21 DONE**: snapshot/clear/drop/infer, pane authority retirement fence + unit test).
- [ ] Gắn hook server (`native/windows-agent-hook` trên Windows) đẩy sự kiện live trực tiếp vào `agentStatus`.
- [ ] Tích hợp `native/provider-exec` cho thực thi provider/agent CLI; kiểm tra thoát sạch khi người dùng hủy tác vụ.

### D2.5 — Windows WSL stack (`wsl*`), `emulator` & `ephemeralVm` (ĐANG LÀM — phần lớn mới `WIRED (STUB)`)

- [x] Đã port `wsl` (**3/3 DONE**), `pwsh` (**1/1 DONE**), `gitBash` (**1/1 DONE**), và nối đủ routes IPC (`WIRED (STUB)`) cho `wslMove` (15/15), `wslDriveProject` (2/2), `wslDriveUnc` (3/3), `emulator` (12/12), `ephemeralVm` (19/19).
- [ ] Thay logic stub bằng hành vi thực tế: `wslMove` (`preview`/`start` & orchestrator), `wslDriveProject` / `wslDriveUnc` conversion + write-fence trên Windows GUI test, `emulator` (stream `adb`/`scrcpy` & touch/keyboard thực tế), và `ephemeralVm` (`provision`/`resume`/`suspend`/`doctor`).

### D2.6 — Kiểm thử chịu tải & rò rỉ tiến trình (TODO)

- [ ] Stress test: mở/đóng liên tục 50 terminal, xả output lớn, sleep/wake máy, tắt đột ngột app (`SIGKILL`) rồi kiểm tra không rò rỉ FD/child process.
- [ ] Chạy parity với `smoke:windows-pty-native-capability` trên Windows và golden journeys `golden-agent-tui-launch` / `golden-shell-after-agent-exit`.

## Hoàn tất khi

- [ ] Terminal, shell và agent hooks hoạt động end-to-end trên macOS, Linux, Windows (+ WSL).
- [ ] Không còn `node-pty` trong đường chạy desktop chính.
- [ ] 0 process/FD leak sau stress test & crash test.
