# D2 — Process, terminal, PTY, shell & WSL (ĐANG LÀM — ADR 0004 + paired daemon client + `pty` 66/66 DONE; `orca-pty-daemon` Rust khởi công 2026-12-12)

Mục tiêu: thay thế hoàn toàn `node-pty` và quản lý tiến trình từ Electron main bằng kiến trúc Rust native (kết nối Terminal Daemon ở Giai đoạn 1 → thay bằng `orca-pty-daemon` Rust ở Giai đoạn 2) bảo đảm hiệu năng terminal, cold-park/restore và không rò rỉ process trên macOS, Linux, Windows/WSL.

**Phụ thuộc:** A1.3 (inventory native crates), B1.3 (graceful shutdown), D3 (session scrollback storage).
**Namespaces thuộc đợt này:** `pty` (**66/66 DONE**), `shell` (15/15 DONE), `terminalPreview` (6/6 DONE), `hooks` (4/4 DONE), `agentStatus` (21/21 DONE), `automations` (5/5 DONE), `wsl` (3/3 DONE), `pwsh` (1/1 DONE), `gitBash` (1/1 DONE), và nhóm `WIRED (STUB)`: `wslMove` (15/15), `wslDriveProject` (2/2), `wslDriveUnc` (3/3), `emulator` (12/12), `ephemeralVm` (19/19).

## Danh sách task chi tiết

### D2.1 — ADR kiến trúc PTY & daemon ([ADR 0004](ADR-0004-pty-daemon.md)) (ĐANG LÀM — ADR 0004 **Accepted** 2026-12-08; client Giai đoạn 1 đã dựng; Giai đoạn 2 phải xong trước F1)

- [x] Duyệt [ADR-0004-pty-daemon.md](ADR-0004-pty-daemon.md) (**Accepted** 2026-12-08; Giai đoạn 2 `orca-pty-daemon` Rust là hard gate trước F1).
- [x] Tạo nền tảng `native/orca-tauri/src/daemon_client.rs` kiểm tra liveness endpoint không phá hủy (tuân thủ bất biến `src/main/daemon/AGENTS.md`) và client cặp `control` + `stream` bền vững trên Unix socket lẫn Windows Named Pipe (`PersistentDaemonClient` + `windows_daemon_pipe_path` + unit tests).

### D2.2 — Vòng đời terminal & `pty` core (`pty` 66/66 DONE; chờ `orca-pty-daemon` Rust)

- [x] Port lớp RPC & streaming cốt lõi trên macOS/Linux (`domains/pty.rs` + `daemon_client.rs`): `spawn` (`createOrAttach`), `write`, `resize`, `kill`, `signal`, `getCwd`, `getSize`, `hasPty`, `clearBuffer`, `resetInputModes`, `listSessions` và đẩy `pty:data` / `pty:exit` live qua `PersistentDaemonClient`.
- [x] Hoàn thiện Windows Named Pipe RPC/stream (`windows_daemon_pipe_path` + duplex pipe client trong `daemon_client.rs`) và đủ **66/66 members** (`domains/pty.rs` — 61 routes + unit tests): delivery flow control/debug snapshot, `inspectProcess`/`killFenced`, `moveLeafToNewTab`, `getMainBufferSnapshot`, `getGoneSessionIds`, serializer generation coordination & toàn bộ `pty.management` (9 routes).
- [x] Port `orca-pty-daemon` Rust (Giai đoạn 2 ADR 0004) + scrollback/cold-park journal + list/ack routes (`listColdParked`/`acknowledgeColdRestore`, 2026-12-13); restore phiên terminal sống lúc boot còn ở daemon (`prepareTerminalStartupRestoration` — `app.prepareTerminalStartupRestoration` giờ kiểm tra journal `agent-session-domain.db`/`agent-session-journal.db` thật và trả `structuredAgentSessionsPersisted`; restore phiên terminal sống lúc boot còn ở daemon); đã nối `terminalPreview` (**6/6 DONE**: `connect`/`input`/`fit`/`ack`/`unsubscribe`/`onData`).
  - **Bắt đầu 2026-12-12** trong `native/orca-pty-daemon/`: khung daemon (parse argv `--socket/--token/--pid-record/--launch-nonce/--log-file`, hello + token auth đúng `HelloMessage`, router `ping`/`listSessions`/`shutdown`, control + stream connection, ownership watch 30s × 2 lần) và publication endpoint theo bất biến AGENTS.md (bind `.p<hex>` → `link` → chứng minh incumbent chết bằng probe → `rename` một syscall → verify `dev+ino`; `Indeterminate` không bao giờ bị coi là chết). Dọn artifact có ownership check (token/PID record) khi thoát, canonical socket giữ lại. Client `orca-tauri` tự khởi động `orca-pty-daemon` khi endpoint không có ai phục vụ (`pty_daemon_fallback.rs`). Đã có PTY thật trực tiếp qua `openpty` + `fork` (`pty.rs`, libc — session/process group riêng, shell override/$SHELL/login shell, `TIOCSWINSZ` resize thật, exec handshake báo lỗi exec thay vì thoát giả, startup command theo paste-safe bracketed-paste) và session host (`session_host.rs` — `createOrAttach`/`write`/`resize`/`kill`/`signal`/`getSnapshot`, stream `data`/`exit` ra stream socket với exit cause quan sát được (`exited`/`signaled`/`unknown`), pause/resume backpressure, registry đồng bộ, scrollback 512 KB/session và reattach replay snapshot). Kiểm chứng: 32 unit test + 2 e2e qua Unix socket thật, gồm spawn shell thật, ghi lệnh và nhận output `orca-pty-ok` trên stream socket, `stty size` trả đúng winsize đã set (`cargo test --manifest-path native/orca-pty-daemon/Cargo.toml`), `orca-tauri` 207 test xanh. D2.6 (một phần): stress e2e 50 terminal + output lớn (`seq 1 20000`) xác nhận không leak FD/process sau khi đóng session (test bắt được fd leak thật: session entry giữ master fd sau khi shell exit — đã sửa), và SIGKILL daemon không để lại shell orphan (đóng PTY master → SIGHUP). Đã có backend ConPTY cho Windows (`pty_windows.rs` — CreatePseudoConsole + process với PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, API Win32 khai báo trực tiếp bằng `extern "system"`, không thêm dependency; `cargo check/clippy --target x86_64-pc-windows-msvc` sạch; resize ConPTY và runtime test thật trên Windows còn chờ máy Windows). Còn: chaos/fault injection sâu hơn (sleep/wake, đầy đĩa). Đã xong: cold-park journal persistence (persist/forget/load_persisted + --journal) và screen model (ScreenModel wired vào reattach/getSnapshot thay raw scrollback).

### D2.3 — Shell discovery, login env & process cleanup (ĐANG LÀM)

- [x] Đã nối `shell` (**15/15 DONE** trong [D1](D1-os-shell.md) / `domains/shell.rs` + `os_shell.rs`) và probe `pwsh` (1/1), `gitBash` (1/1); còn dò tìm shell khả dụng (`zsh`, `bash`, `fish`, `pwsh`, `cmd`, `gitBash`) & nạp login environment an toàn không treo startup cho PTY daemon.
- [ ] Port process tree tracking & orphan cleanup: Job Object trên Windows, process group (`setsid` / `killpg`) trên macOS/Linux — bảo đảm 0 tiến trình mồ côi khi đóng tab, thoát app hoặc crash.
- [ ] Tái sử dụng `native/socket-owner-macos` và `native/process-footprint-macos` khi kiểm tra sở hữu socket/tài nguyên tiến trình.

### D2.4 — Agent hooks, `agentStatus`, `provider-exec` & `automations` (ĐANG LÀM)

- [x] Port `hooks` (**4/4 DONE**: `check`, `inspectSetupScriptImports`, `readIssueCommand`, `writeIssueCommand`), `automations` (**5/5 DONE**: `listExternalManagerForOwner`, `runExternalActionForOwner`, `retainExternalScopes`, `snapshotWorkspaceName`, `onChanged`), và `agentStatus` (**21/21 DONE**: snapshot/clear/drop/infer, pane authority retirement fence + unit test).
- [ ] Gắn hook server (`native/windows-agent-hook` trên Windows) đẩy sự kiện live trực tiếp vào `agentStatus`.
- [~] Tích hợp `native/provider-exec`: các agent CLI spawn trực tiếp (`avatar_generation.rs`) đã có cancel → `child.kill()` + wait + timeout; provider-exec C sidecar (owner-pipe protocol, subreaper Linux) chỉ cần cho đường agent TUI dài hạn, hoãn khi tích hợp provider runtime thật.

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

### Ghi chú (2026-12-13)

- Các hạng mục Windows-only (hook server integration `native/windows-agent-hook`, `wslMove preview/start`, `emulator`, `ephemeralVm`, ConPTY resize/runtime test) **tạm hoãn** — cần môi trường Windows để validate; Job Object process-tree cleanup đã thêm.
- Chaos/fault injection (sleep/wake, đầy đĩa) hoãn cho phase sau.
