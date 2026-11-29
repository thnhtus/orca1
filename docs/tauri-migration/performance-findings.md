# Performance scan — findings and investigation backlog

**Ngày scan:** 2026-11-27  
**Phạm vi:** static scan trên source/config với grep, đọc các file hot-path đại diện và chạy audit hiện có. Đây là danh sách điểm nghi vấn/đã có guardrail, không phải profiler chứng minh mỗi điểm đang gây jank. Không sửa code sản phẩm.

## Tóm tắt điều hành

1. **Không thể kết luận Rust/Tauri tự làm app hết lag.** Renderer vẫn chạy React/DOM/WebView. Rust có thể giảm overhead native/Node và cải thiện tác vụ CPU/IO cụ thể; không tự giảm re-render, layout, terminal paint hay long task trong renderer.
2. **Terminal/PTY là miền rủi ro hiệu năng nổi bật.** Có 330 file renderer nhắc `xterm`, 22 file main nhắc `WebContentsView|BrowserView`; đường giao nhận PTY có dispatcher, ack gate, watchdog, buffer clamp, replay và shutdown buffering. Phải đo output throughput, frame time, queue/backpressure và RAM theo số pane trước khi quyết định rewrite.
3. **Store updates và danh sách lớn có rủi ro fan-out.** Repo đã có ratchet riêng cho whole-hot-map selectors. Renderer có 3,761 occurrence `useEffect`, 980 `addEventListener`, 273 file dùng `requestAnimationFrame`; đây là số lượng tham khảo, không đồng nghĩa leak hoặc lỗi.
4. **Synchronous I/O ở main là vùng cần ưu tiên profiling.** Repo đã có baseline: 591 entry trong `main-sync-fs-baseline.txt`, 1,575 entry trong `main-blocking-helper-baseline.txt`; `performance-audit.md` nói ratchet chặn tăng mới. Không nên port cả khối sang Rust trước khi biết call nào nằm trên hot path.
5. **Kết quả audit hiện hành không phải bottleneck report.** `pnpm --silent audit:perf` trả về 5 diagnostics (bao gồm cảnh báo `no-await-in-loop` trong fixture/test). Công cụ advisory có thể scan cả test code; cần kiểm tra production findings riêng và dùng runtime profiling.

## Mức độ tin cậy

- **Cao:** repo đã có các performance ratchet/baseline chính thức; cần giữ hoặc giảm debt, không tăng.
- **Trung bình:** đường terminal/PTy, browser embedding, store hot maps và synchronous main helpers là vùng đáng đo dựa trên cấu trúc/guardrails hiện tại.
- **Thấp:** mọi số đếm grep về hooks, listeners, maps, base64, JSON; chúng chỉ giúp định hướng, chưa chỉ ra chi phí thực.

## Findings theo miền

### P1 — Terminal/PTY output và render

**Bằng chứng scan**

- `xterm` được nhắc ở 330 file `src/renderer`.
- `src/renderer/src/components/terminal-pane/pty-transport/delivery/pty-dispatcher.ts` dài 339 dòng; comment xác nhận một listener/channel route theo PTY ID.
- Dispatcher kết hợp ack gate, pre-handler buffer, shutdown buffer, watchdog/re-attach, replay, freeze diagnostics; đây là một pipeline nhiều trạng thái cần đo end-to-end.
- `src/renderer/src/components/terminal-pane/pty-transport/remote-runtime/remote-runtime-pty-transport.ts` dài 4,380 dòng (bao gồm cả trách nhiệm/logic cần phân rã khi đọc sâu; độ dài không tự chứng minh chậm).
- Có test performance liên quan WebGL atlas: `src/renderer/src/lib/pane-manager/terminal-rendering/terminal-webgl-atlas-integrity.performance.test.ts`, `terminal-webgl-atlas-memory-rebuild.performance.test.ts`.

**Giả thuyết cần xác minh**

- Burst output tạo queue/React/IPC pressure, xterm paint vượt frame budget, hoặc ack/backpressure làm trễ input.
- WebGL atlas rebuild, replay/scrollback, hay nhiều terminal ẩn vẫn tiêu thụ CPU/RAM.

**Đo tiếp**

- 1/4/8/16 terminal, output xác định (ví dụ 1 MiB/s mỗi PTY), đo p50/p95 input-to-echo, dropped bytes, queue depth, ack delay, renderer long tasks, frame time, CPU/RAM.
- So sánh local/remote/WSL; visible vs hidden; WebGL vs fallback; cold vs warm.
- Kiểm tra cleanup khi close pane/window, app suspend/resume và host disconnect.

**Ưu tiên xử lý:** đo trước; tối ưu batching/coalescing/backpressure/visibility gating nếu số liệu chứng minh. Rust chỉ xem xét cho PTY/process native nếu profile quy bottleneck vào bridge/runtime.

### P2 — Hot state selectors / re-render fan-out

**Bằng chứng**

- `config/performance-audit.md` mô tả `app-store-performance/no-whole-hot-map-selector`: selector trả toàn bộ map keyed theo host/agent/pane/tab/Git status khiến owner re-render khi bất kỳ entry nào đổi.
- Guardrail `pnpm check:whole-hot-map-selector-ratchet` không cho tăng site mới; khuyến nghị chọn kết quả ổn định ngay trong selector hoặc dùng lý do disable có giải thích.

**Giả thuyết**

- Cập nhật trạng thái thường xuyên của host/agent/pane làm component không liên quan re-render, tạo jank khi nhiều workspace/terminal.

**Đo tiếp**

- React Profiler ở workspace đông pane/agent; đếm commits và render duration khi chỉ một host thay đổi.
- Tập trung selector owner tiêu thụ cả map; thêm render-isolation assertion theo hướng dẫn repo nếu cần.

**Ưu tiên:** giảm subscription scope/selector output; không chuyển sang Rust.

### P3 — Synchronous filesystem/SQLite/process trên main

**Bằng chứng**

- `config/main-sync-fs-baseline.txt`: 591 dòng baseline theo file.
- `config/main-blocking-helper-baseline.txt`: 1,575 entries; tài liệu `config/performance-audit.md` nói ratchet theo caller của sync fs/child_process/SQLite và worker-only entry được loại trừ.
- Grep toàn `src/main` + `src/shared`: 997 file có ít nhất một tên hàm chứa `Sync(`. Lượt đếm call thô gồm `readFileSync` 798, `writeFileSync` 797, `existsSync` 711, `rmSync` 504, `mkdirSync` 467, `mkdtempSync` 332, `statSync` 218, `execFileSync` 58. Đây là grep lexical, không phải số call-site đã phân tích AST; một file có thể đếm nhiều lần.
- Các file nhiều caller theo baseline gồm `src/main/persistence/profile-state/recovery/profile-state-recovery-command.ts` (36), `src/main/orca-profiles/cloud-auth/profile-cloud-service.ts` (30), `src/main/cli/appimage/appimage-extracted-root.ts` (29), `src/main/hermes/hook-service.ts` (27), `src/main/codex/configuration/settings/codex-config-mirror.ts` (27), `src/main/startup/main-process-preflight.ts` (25).

**Giả thuyết**

- Sync I/O hoặc process spawn trên main event loop có thể block cửa sổ/IPC/startup. Nhiều baseline entries có thể là utility/operation cold-path; không quy tất cả thành lag.

**Đo tiếp**

- Dùng event-loop delay monitor/trace cho startup và thao tác UI đồng thời với filesystem/SQLite/Git; map stack/call-site tới latency.
- Tách main event loop khỏi worker/service bằng async API hoặc worker khi profile xác nhận blocking.
- Giữ ratchet hiện hành, ưu tiên file startup và thao tác được gọi trong tương tác người dùng.

**Ưu tiên:** xử lý chặn event loop cụ thể; Rust không tự làm synchronous operation biến mất.

### P4 — Browser embedding và session

**Bằng chứng**

- `WebContentsView|BrowserView` xuất hiện ở 22 file `src/main`.
- Grep liệt kê `session.` 4,338 lần, `webContents` 1,060, `BrowserWindow` 518, `dialog` 484 trong `src/main` (lexical count, gồm test/usage đa dạng).

**Rủi ro migration/performance**

- Embedded browser là khác biệt kiến trúc lớn của Tauri; có thể phải dùng webview/window riêng, không tương đương BrowserView.
- Nhiều session/profile/tab có thể chi phối RAM, nhưng số lượng process và memory sharing phụ thuộc Electron/OS; chưa có đo thực tế.

**Đo tiếp**

- RAM/CPU theo số guest views/tabs/profile; memory sau đóng tab; navigation, cookie/session restore và background throttling.
- Prototype Tauri cho browser use case trước khi kết luận parity hoặc lợi ích RAM.

### P5 — Lists, virtualization, React effects/listeners

**Bằng chứng**

- Tìm thấy 95 file renderer nhắc `react-virtual`, `virtualizer`, `Virtuoso` hoặc `@tanstack/react-virtual`.
- Trong `src/renderer`: 3,761 dòng có `useEffect`, 980 `addEventListener`, 273 file có `requestAnimationFrame`, 179 file nhắc `ResizeObserver|MutationObserver|IntersectionObserver`, 21 call-site `setInterval` ngoài test (ước lượng grep).
- Nhiều list render bằng `.map()` (ví dụ `src/renderer/src/components/bots`: 479 occurrences) — cần phân biệt render static nhỏ với list dài.

**Giả thuyết**

- List lớn chưa virtualized, observers/timers không visibility-gated, hoặc effect subscription gây fan-out/leak có thể tăng render/CPU.

**Đo tiếp**

- Audit các list hiển thị hàng trăm/hàng nghìn rows; xác minh virtualization, stable keys và memoization dựa trên React Profiler.
- Theo dõi listener/timer count khi mount/unmount; kiểm tra cleanup và hidden-pane throttling.
- Không kết luận dựa trên tổng count; chọn luồng cụ thể (bots, history, Git, logs, agent sessions).

### P6 — Payload serialization/copy

**Bằng chứng sơ bộ**

- `base64` xuất hiện ở 351 file; `JSON.stringify` 2,768 lần; `structuredClone` 177 lần trong source main/renderer. Không chứng minh payload lớn hay clone nóng.

**Giả thuyết**

- IPC gửi snapshot lớn, base64 file/assets hoặc stringify lặp có thể tăng CPU, allocation và copy memory.

**Đo tiếp**

- Instrument IPC theo channel: payload bytes, rate, serialize/deserialize time, largest p95; chú ý terminal chunks, file content, snapshots.
- Thay payload polling/snapshot lặp bằng delta/stream khi chứng minh có vấn đề; dùng binary path phù hợp khi framework hỗ trợ.

### P7 — Timers/polling/background work

**Bằng chứng**

- 21 call-site `setInterval` renderer ngoài test; ví dụ `src/renderer/src/runtime/agent-orchestration/worker-auto-close.ts` (1s), `src/renderer/src/components/bots/use-bot-tidy-up.ts`, terminal watchdog, browser viewport recheck.
- `config/recurring-timer-baseline.txt` có 98 dòng; `config/performance-audit.md` mô tả ratchet: timer mới cần visibility gating/backoff hoặc push signal.

**Đánh giá**

- Các timer có mục đích (watchdog, countdown, liveness) không mặc định là lỗi. Rà hidden/background mode, polling interval, cancellation và backoff.

### P8 — Main bundle/module graph và startup

**Bằng chứng**

- `src/main` có 163 thư mục con; nhiều chức năng và integrations. Không có bundle profile/startup trace trong lượt scan này.
- `src/main/startup/main-process-preflight.ts` có 25 references trong blocking-helper baseline.

**Đo tiếp**

- Đo cold start theo milestone (process spawn, DB ready, window visible, renderer interactive, workspace ready); phân biệt app start với workspace load.
- Lập startup dependency graph và lazy-load integrations/providers không cần cho first paint.
- Đo bundle size/parse/evaluate main và renderer; không suy ra từ số file.

## Kế hoạch profiling đề xuất trước và trong Tauri migration

### Baseline (trước khi port)

- Chọn cùng một máy, OS, build type, dataset, workspace và agent config; ghi CPU/RAM, app version, commit và viewport.
- Kịch bản: cold startup; mở workspace lớn; mở/đóng 1/8 terminal; burst output; Git status với repo lớn; scroll list dài; embedded browser với nhiều tab; idle 5 phút; suspend/resume.
- Thu: process tree RSS/private memory, CPU, startup milestones, renderer long tasks/frame time, input latency, IPC payload/rate, PTY queue/ack, fs/git operation latency.
- Lưu raw evidence/commands dưới `docs/tauri-migration/evidence/` (không commit secrets/user data).

### Regression gate

- So sánh Electron baseline và Tauri trên cùng máy/fixture; báo median và p95, không chỉ một lần chạy.
- Mục tiêu riêng cho idle RAM, startup, terminal input latency, scroll/frame jank, Git/filesystem operation.
- Chỉ tuyên bố cải thiện khi sample lặp lại và không đánh đổi crash rate, dữ liệu hay correctness.

## Những gì chưa làm

- Chưa chạy Electron app hay thu runtime profile/heap/trace/screenshot.
- Chưa audit từng hotspot bằng call graph/React Profiler; grep có false positive và tính cả test.
- Chưa chạy full `pnpm check:changed`; chỉ chạy lệnh audit advisory như ghi ở trên.
- Chưa thực hiện thay đổi source; đây là backlog định hướng, không phải xác nhận bottleneck.
