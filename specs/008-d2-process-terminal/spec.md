# Feature Specification: D2 — Process, terminal, PTY, shell & WSL

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — `pty` 66/66 route DONE (qua paired daemon client); còn `orca-pty-daemon` Rust độc lập, process tree/orphan cleanup, hook server live, `provider-exec`, và chuyển 5 namespace WSL/emulator/VM từ stub sang thật.

**Input**: Work item D2 trong `docs/tauri-migration/D2-process-terminal.md`.

## Ngữ cảnh

Giai đoạn 1 (hiện tại): Rust client `native/orca-tauri/src/daemon_client.rs` kết nối Terminal Daemon hiện có (`PROTOCOL_VERSION = 63`) qua Unix socket (macOS/Linux) hoặc Named Pipe (Windows), phát `pty:data`/`pty:exit` qua `PersistentDaemonClient`.

Giai đoạn 2 (ADR 0004, đã **Accepted**) đa dạng: thay bằng `orca-pty-daemon` Rust độc lập **trước F1**, kèm scrollback/cold-park/restore lúc startup.

Đã DONE: `pty` (66/66 — 61 route + tests: delivery flow control, `inspectProcess`, `killFenced`, `moveLeafToNewTab`, `getMainBufferSnapshot`, `getGoneSessionIds`, serializer generation, `pty.management` 9 route), `terminalPreview` (6/6), `shell` (15/15), `hooks` (4/4), `agentStatus` (21/21), `automations` (5/5), `wsl` (3/3), `pwsh` (1/1), `gitBash` (1/1).

Chưa: `orca-pty-daemon` crate (không tồn tại trong `native/`), process tree tracking (Windows Job Object, POSIX `setsid`/`killpg`), hook server live (`native/windows-agent-hook`), `native/provider-exec`, và `wslMove`(15)/`wslDriveProject`(2)/`wslDriveUnc`(3)/`emulator`(12)/`ephemeralVm`(19) còn stub.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Terminal hoạt động như Electron, không rò process (Priority: P1)

Người dùng mở nhiều terminal, chạy agent, đóng tab và thoát app; không còn process mồ côi, không rò FD, terminal cold-park/restore đúng.

**Why this priority**: Terminal là bề mặt chính của sản phẩm; rò process làm treo máy người dùng và không thể phát hành.

**Independent Test**: Mở/đóng 50 terminal, chạy output lớn, `SIGKILL` app, sau đó đếm process con và FD → 0 mồ côi, 0 rò.

**Acceptance Scenarios**:

1. **Given** 50 terminal mở và đóng liên tục, **When** kiểm tra process tree, **Then** 0 process mồ côi còn lại.
2. **Given** app bị `SIGKILL`, **When** khởi động lại, **Then** session warm reattach được (trừ dev parent kill mode) và không nhân đôi process.
3. **Given** terminal bị cold-park, **When** người dùng reveal lại, **Then** nội dung scrollback hiển thị đúng và thời gian reveal trong ngưỡng đã chốt.

---

### User Story 2 - Terminal chạy trên Windows và WSL như macOS (Priority: P1)

Người dùng Windows mở PowerShell/cmd/git-bash, và người dùng WSL mở shell trong distro; gõ lệnh hoạt động, resize đúng.

**Why this priority**: Windows là nền tảng hỗ trợ chính; PTY trên Windows khác hẳn POSIX và là nơi dễ hỏng nhất.

**Independent Test**: Trên Windows 11, mở terminal `pwsh` và một phiên WSL; chạy lệnh, resize, thoát; kiểm tra 0 process mồ côi.

**Acceptance Scenarios**:

1. **Given** Windows 11, **When** mở terminal qua Named Pipe, **Then** gõ lệnh chạy và resize đúng.
2. **Given** WSL distro đã cài, **When** mở terminal WSL, **Then** shell trong distro chạy với cwd đúng.
3. **Given** đóng tab terminal WSL, **When** kiểm tra distro, **Then** không còn process con mồ côi.

---

### User Story 3 - Agent hook và trạng thái agent cập nhật live (Priority: P2)

Người dùng chạy agent (Claude/Codex/Aider...); trạng thái agent (đang chạy/chờ/kết thúc) cập nhật tức thì mà không cần refresh.

**Why this priority**: Là giá trị cốt lõi của sản phẩm (parallel agentic development); trạng thái sai làm người dùng mất kiểm soát.

**Independent Test**: Chạy agent trong terminal, xác nhận `agentStatus` cập nhật trong vài giây khi agent bắt đầu/kết thúc; huỷ tác vụ thì process thoát sạch.

**Acceptance Scenarios**:

1. **Given** agent vừa khởi động, **When** hook server nhận sự kiện, **Then** UI hiển thị trạng thái "running" trong dưới 2 giây.
2. **Given** người dùng huỷ tác vụ agent, **When** `provider-exec` nhận cancel, **Then** process con thoát sạch và trạng thái về "idle".

---

### User Story 4 - WSL move / drive conversion / emulator / ephemeral VM hoạt động thật trên Windows (Priority: P3)

Người dùng Windows di chuyển project sang WSL, convert ổ đĩa, dùng emulator Android, hoặc ephemeral VM; thao tác hoàn tất thật thay vì trả "unavailable".

**Why this priority**: Hiện là stub — người dùng Windows thấy nút nhưng không có tác dụng; đây là gap parity rõ ràng.

**Independent Test**: Trên Windows, chạy `wslMove.preview` và `wslMove.start` trên một repo thật; xác nhận có tiến trình và kết quả thật.

**Acceptance Scenarios**:

1. **Given** repo trên Windows filesystem, **When** `wslMove.start` chạy, **Then** repo được di chuyển vào distro, tiến trình `host:wslMove:progress` phát đúng phase.
2. **Given** emulator đang chạy, **When** gửi touch/keyboard, **Then** thao tác tới scrcpy thật (không phải no-op).
3. **Given** `ephemeralVm.provision`, **When** chạy, **Then** VM được tạo thật và `doctor` báo trạng thái.

### Edge Cases

- `PROTOCOL_VERSION` của daemon phải khớp 63; lệch phải báo lỗi rõ, không treo.
- Unix socket còn sót từ instance chết: phải dọn/liveness-check trước khi tạo mới (bất biến trong `src/main/daemon/AGENTS.md`).
- Windows Named Pipe collision khi 2 instance: single-instance lock phải chặn trước.
- WSL move trên distro đang dừng: phải báo lỗi có cấu trúc (`wsl_move_unavailable`) thay vì crash.
- Emulator stream URL phải là loopback (`127.0.0.1`/`localhost`/`::1`) — từ chối URL khác (đã có `is_valid_loopback_stream_url`).
- Scrollback restore khi app bị kill giữa ghi: không được corrupt file scrollback.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Host MUST cung cấp `pty` đầy đủ 66 member qua daemon client (Unix socket + Windows Named Pipe).
- **FR-002**: Host MUST phát `pty:data`/`pty:exit` live, không polling.
- **FR-003**: Hệ thống MUST có `orca-pty-daemon` Rust độc lập (Giai đoạn 2 ADR 0004) trước F1 — điều kiện cứng duyệt ADR 0004.
- **FR-004**: Hệ thống MUST hỗ trợ scrollback cold-park/restore lúc startup (`prepareTerminalStartupRestoration`).
- **FR-005**: Hệ thống MUST tracking process tree: Job Object (Windows), process group `setsid`/`killpg` (macOS/Linux).
- **FR-006**: Hệ thống MUST đảm bảo 0 process/FD mồ côi sau đóng tab, thoát app, crash, và sleep/wake.
- **FR-007**: Hệ thống MUST tái sử dụng `native/socket-owner-macos` và `native/process-footprint-macos` cho kiểm tra sở hữu tài nguyên.
- **FR-008**: Hook server (`native/windows-agent-hook` trên Windows) MUST đẩy sự kiện live vào `agentStatus`.
- **FR-009**: `native/provider-exec` MUST được tích hợp cho thực thi provider/agent CLI, thoát sạch khi cancel.
- **FR-010**: `wslMove` MUST có `preview`/`start` + orchestrator thật trên Windows.
- **FR-011**: `wslDriveProject`/`wslDriveUnc` MUST convert thật kèm write-fence trên Windows.
- **FR-012**: `emulator` MUST stream `adb`/`scrcpy` và gửi touch/keyboard thật.
- **FR-013**: `ephemeralVm` MUST hỗ trợ `provision`/`resume`/`suspend`/`doctor` thật.
- **FR-014**: Đường chạy desktop chính MUST không còn `node-pty`.
- **FR-015**: Shell discovery (`zsh`, `bash`, `fish`, `pwsh`, `cmd`, `gitBash`) MUST an toàn, không treo startup.
- **FR-016**: Kiểm thử chịu tải MUST chạy trên macOS, Windows, Linux (kể cả smoke `smoke:windows-pty-native-capability`).

### Key Entities

- **PtySession**: id, pid, shell, cwd, size, state (running/cold-parked/ended), scrollback ref.
- **DaemonConnection**: transport (unix-socket/named-pipe), protocol version, control channel, stream channel.
- **ProcessTree**: root pid, descendants, ownership (job object/process group), orphan policy.
- **AgentHookEvent**: source (windows-agent-hook/provider-exec), pane id, state transition, timestamp.
- **WslMoveOperation**: distro, source path, phase, progress, blockers.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: 0 process mồ côi và 0 rò FD sau stress test 50 terminal + `SIGKILL` + sleep/wake.
- **SC-002**: Cold-park reveal dưới ngưỡng đã chốt (đối chiếu `bench:cold-park-reveal`) ở 5/5 lần đo.
- **SC-003**: `pty` hoạt động đầy đủ trên macOS, Windows 11 (kể cả WSL) — 3/3 OS smoke pass.
- **SC-004**: `agentStatus` cập nhật trong dưới 2 giây sau khi agent bắt đầu/kết thúc ở 5/5 lần thử.
- **SC-005**: `wslMove`, `emulator`, `ephemeralVm` không còn trả `unavailable`/no-op trên Windows trong 3/3 luồng chính.
- **SC-006**: 0 `node-pty` trong đường chạy desktop chính.

## Assumptions

- Terminal Daemon Protocol 63 vẫn tương thích trong suốt Giai đoạn 1; thay đổi protocol phải qua ADR 0004 revision.
- ADR 0004 đã duyệt; deadline Giai đoạn 2 là trước F1.
- WSL test cần máy Windows thật hoặc runner Windows có WSL2; CI ảo có thể chỉ chạy phần POSIX.
- `provider-exec` và `windows-agent-hook` đã tồn tại trong `native/` và có thể dùng trực tiếp.
