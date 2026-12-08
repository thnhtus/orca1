# ADR 0004 — Kiến trúc PTY, Terminal & Process Lifecycle trên Tauri (D2)

**Trạng thái:** Accepted · **Ngày:** 2026-12-03 · **Duyệt:** thnhtus (2026-12-08) · **Liên quan:** [A2](A2-architecture.md), [D2](D2-process-terminal.md), [`src/main/daemon/AGENTS.md`](../../src/main/daemon/AGENTS.md).

## Bối cảnh

Orca không chạy PTY trực tiếp bên trong tiến trình Electron main: toàn bộ phiên terminal, agent CLI, cold-park/restore và reattach sau khi restart/crash UI đều do **Terminal Daemon** độc lập quản lý (`src/main/daemon/`), giao tiếp qua Unix Domain Socket (macOS/Linux) hoặc Windows Named Pipe theo giao thức có phiên bản (`src/main/daemon/protocol/`, hiện tại `PROTOCOL_VERSION = 63`).

Ngoài ra, repo đã sở hữu sẵn các khối native quan trọng trong `native/`:

- `native/provider-exec/provider-exec.c` — thực thi provider/agent CLI.
- `native/socket-owner-macos` — xác minh chủ sở hữu socket trên macOS.
- `native/process-footprint-macos` — đo mức dùng tài nguyên tiến trình.
- `native/windows-agent-hook` — hook tiến trình agent trên Windows.
- `src/main/daemon/endpoint/publication/daemon-endpoint-ownership.ts` — giao thức atomic `.p<hex>` + `link` + liveness probe + `rename` (đã qua 7 vòng review, ghi rõ trong [`src/main/daemon/AGENTS.md`](../../src/main/daemon/AGENTS.md)).

## Quyết định

**Không nhúng PTY vào tiến trình chính `orca-tauri`.** Tách rõ 2 giai đoạn để vừa đạt parity nhanh vừa xóa sạch `node-pty`/Node trước F1:

### Giai đoạn 1 (D2.2–D2.4 — Native Rust Daemon Client trong `orca-tauri`)

1. `native/orca-tauri` đóng vai trò **client thuần Rust** kết nối tới Terminal Daemon qua Unix socket / Windows Named Pipe (`native/orca-tauri/src/daemon_client.rs`).
2. **Tuân thủ tuyệt đối bất biến endpoint ownership của `src/main/daemon/AGENTS.md`:**
   - Client chỉ `connect()`, **không bao giờ** `unlink`/`rename` socket canonical.
   - Phân biệt 3 trạng thái liveness: `Occupied` (`Connected`), `Dead` (`NotFound` / `ConnectionRefused`), và `Indeterminate` (`PermissionDenied` / `TimedOut` — **không bao giờ** coi là chết).
3. Implement giao thức khung (framed RPC + streaming binary output) bám sát `src/main/daemon/protocol/` (`hello`, `createOrAttach`, `write`, `resize`, `kill`, `listSessions`, `coldPark`, `snapshot`) và đẩy byte stream terminal về renderer qua Tauri binary channel / event có backpressure (tránh serialize từng chunk qua JSON array gây jank như cảnh báo ở [performance-findings.md](performance-findings.md)).

### Giai đoạn 2 (D2.5–D2.6 — Thay Terminal Daemon Node bằng `orca-pty-daemon` Rust trước F1)

1. Xây dựng binary Rust độc lập `native/orca-pty-daemon` nói **cùng giao thức socket/framed RPC** của Giai đoạn 1:
   - macOS/Linux: `openpty` / `forkpty` (`portable-pty` hoặc wrapper POSIX trực tiếp) + process group (`setsid` / `killpg`).
   - Windows: ConPTY (`CreatePseudoConsole`) + Windows Job Object đảm bảo 0 tiến trình mồ côi.
   - Giữ nguyên giao thức `.p<hex>` + `link` + probe + `rename` và tái sử dụng `native/provider-exec`, `native/socket-owner-macos`, `native/windows-agent-hook`.
2. Đóng gói `orca-pty-daemon` làm `bundle.externalBin` của Tauri (E1), cho phép xóa hoàn toàn `node-pty` và `src/main/daemon/` Node ở F1 mà không phải viết lại tầng renderer hay tầng client trong `orca-tauri`.

## Phương án bị loại

- **Nhúng PTY trực tiếp vào tiến trình `orca-tauri`:** bị loại vì khi UI crash, reload hoặc tự cập nhật, toàn bộ shell và phiên coding agent của người dùng sẽ bị giết sạch — phá vỡ tính năng cốt lõi `reattach` / `crash-survival` của Orca.
- **Giữ daemon Node vĩnh viễn sau F1:** bị loại theo ADR 0003 vì vẫn kéo Node runtime + `node-pty` native addon theo bản phát hành cuối.

## Hệ quả & kế hoạch kiểm chứng

- **Điều kiện duyệt Giai đoạn 2 (deadline):** `orca-pty-daemon` Rust độc lập phải hoàn tất và đạt stress test trước khi F1 bắt đầu — đây là điều kiện cứng, không được cutover khi còn `node-pty` trong bản phát hành. Duyệt Giai đoạn 1 (client Rust, đã chạy) không tự động duyệt Giai đoạn 2: việc chuyển sang daemon Rust cần xác nhận riêng khi D2.5/D2.6 xong.
- **Lợi ích:** Tauri app thừa hưởng ngay tính năng crash-survival/reattach ở Giai đoạn 1 và thay thế lõi PTY sang Rust hoàn toàn minh bạch ở Giai đoạn 2 nhờ ranh giới giao thức socket cố định.
- **Kiểm chứng bắt buộc (D2.6 / E3):**
  - Stress test 50 terminal song song + xả output lớn + `SIGKILL` host UI → 100% terminal còn sống và reattach sạch.
  - Đạt ngưỡng `bench:cold-park-reveal`, `bench:cold-park-resource`, `smoke:windows-pty-native-capability`, và golden journeys `golden-agent-tui-launch` / `golden-shell-after-agent-exit`.

## Revisions

- **r1 (2026-12-08):** Duyệt Accepted + bổ sung điều kiện cứng cho Giai đoạn 2 (deadline trước F1).
