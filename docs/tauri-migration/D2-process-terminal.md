# D2 — Process, terminal, PTY, shell & WSL (ĐANG LÀM — ADR 0004 + paired daemon client + `pty` 13/66)

Mục tiêu: thay thế hoàn toàn `node-pty` và quản lý tiến trình từ Electron main bằng kiến trúc Rust native (kết nối Terminal Daemon ở Giai đoạn 1 → thay bằng `orca-pty-daemon` Rust ở Giai đoạn 2) bảo đảm hiệu năng terminal, cold-park/restore và không rò rỉ process trên macOS, Linux, Windows/WSL.

**Phụ thuộc:** A1.3 (inventory native crates), B1.3 (graceful shutdown), D3 (session scrollback storage).
**Namespaces thuộc đợt này:** `pty` (53/66 còn lại), `shell` (15/15 DONE), `terminalPreview` (6/6 DONE), `hooks` (4/4 DONE), `agentStatus` (21/21 DONE), `automations` (5/5 DONE), `wsl` (3/3 DONE), `wslMove` (15/15 DONE), `wslDriveProject` (2/2 DONE), `wslDriveUnc` (3/3 DONE), `pwsh` (1/1 DONE), `gitBash` (1/1 DONE), `emulator` (12/12 DONE), `ephemeralVm` (19/19 DONE).

## Danh sách task chi tiết

### D2.1 — ADR kiến trúc PTY & daemon ([ADR 0004](ADR-0004-pty-daemon.md)) (DONE)

- [x] Chốt kiến trúc 2 giai đoạn tại [ADR-0004-pty-daemon.md](ADR-0004-pty-daemon.md): không nhúng PTY vào process UI; Giai đoạn 1 dùng Rust client kết nối Terminal Daemon (`PROTOCOL_VERSION = 63`), Giai đoạn 2 thay bằng `orca-pty-daemon` Rust trước F1.
- [x] Tạo nền tảng `native/orca-tauri/src/daemon_client.rs` kiểm tra liveness endpoint không phá hủy (tuân thủ bất biến `src/main/daemon/AGENTS.md`) và client cặp `control` + `stream` bền vững trên Unix socket (`PersistentDaemonClient` + 4 unit tests).

### D2.2 — Vòng đời terminal & `pty` core (ĐANG LÀM — 13/66)

- [x] Port lớp RPC & streaming cốt lõi trên macOS/Linux (`domains/pty.rs` + `daemon_client.rs`): `spawn` (`createOrAttach`), `write`, `resize`, `kill`, `signal`, `getCwd`, `getSize`, `hasPty`, `clearBuffer`, `resetInputModes`, `listSessions` và đẩy `pty:data` / `pty:exit` live qua `PersistentDaemonClient`.
- [ ] Hoàn thiện `pty` trên Windows (Named Pipe RPC/stream) + 53 members còn lại (history seed, snapshot/cold-park, delivery ack/backpressure, `management`, `moveLeafToNewTab`, `inspectProcess`, `killFenced`).
- [ ] Port `orca-pty-daemon` Rust (Giai đoạn 2 ADR 0004) + scrollback/cold-park/restore lúc startup (`prepareTerminalStartupRestoration`); đã nối `terminalPreview` (**6/6 DONE**: `connect`/`input`/`fit`/`ack`/`unsubscribe`/`onData`).

### D2.3 — Shell discovery, login env & process cleanup (TODO)

- [ ] Port `shell` (15 members): dò tìm shell khả dụng (`zsh`, `bash`, `fish`, `pwsh`, `cmd`, `gitBash`), nạp login environment an toàn không treo startup.
- [ ] Port process tree tracking & orphan cleanup: Job Object trên Windows, process group (`setsid` / `killpg`) trên macOS/Linux — bảo đảm 0 tiến trình mồ côi khi đóng tab, thoát app hoặc crash.
- [ ] Tái sử dụng `native/socket-owner-macos` và `native/process-footprint-macos` khi kiểm tra sở hữu socket/tài nguyên tiến trình.

### D2.4 — Agent hooks, `agentStatus`, `provider-exec` & `automations` (ĐANG LÀM)

- [x] Port `hooks` (**4/4 DONE**: `check`, `inspectSetupScriptImports`, `readIssueCommand`, `writeIssueCommand`), `automations` (**5/5 DONE**: `listExternalManagerForOwner`, `runExternalActionForOwner`, `retainExternalScopes`, `snapshotWorkspaceName`, `onChanged`), và `agentStatus` (**21/21 DONE**: snapshot/clear/drop/infer, pane authority retirement fence + unit test).
- [ ] Gắn hook server (`native/windows-agent-hook` trên Windows) đẩy sự kiện live trực tiếp vào `agentStatus`.
- [ ] Tích hợp `native/provider-exec` cho thực thi provider/agent CLI; kiểm tra thoát sạch khi người dùng hủy tác vụ.

### D2.5 — Windows WSL stack (`wsl*`), `emulator` & `ephemeralVm` (ĐANG LÀM)

- [x] Port `wsl` (**3/3 DONE**), `wslMove` (**15/15 DONE**: preview/start/cancel/orchestrator/rewrite + `useProjectHereAgain`), `wslDriveProject` (**2/2 DONE**), `wslDriveUnc` (**3/3 DONE**), `pwsh` (**1/1 DONE**), `gitBash` (**1/1 DONE**), `emulator` (**12/12 DONE**: loopback stream guard, frame/video streams, scrcpy IPC), `ephemeralVm` (**19/19 DONE**: recipes/catalog/credential-name-only filter + runtime state & events).
- [ ] Đồng bộ thêm write-fence kiểm chứng WSL move đầy đủ khi chạy Windows GUI test & kết nối stream `adb`/`scrcpy` thực tế.

### D2.6 — Kiểm thử chịu tải & rò rỉ tiến trình (TODO)

- [ ] Stress test: mở/đóng liên tục 50 terminal, xả output lớn, sleep/wake máy, tắt đột ngột app (`SIGKILL`) rồi kiểm tra không rò rỉ FD/child process.
- [ ] Chạy parity với `smoke:windows-pty-native-capability` trên Windows và golden journeys `golden-agent-tui-launch` / `golden-shell-after-agent-exit`.

## Hoàn tất khi

- [ ] Terminal, shell và agent hooks hoạt động end-to-end trên macOS, Linux, Windows (+ WSL).
- [ ] Không còn `node-pty` trong đường chạy desktop chính.
- [ ] 0 process/FD leak sau stress test & crash test.
