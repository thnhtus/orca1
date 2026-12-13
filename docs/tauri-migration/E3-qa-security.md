# E3 — QA, security & performance gate (TODO — 0%)

Mục tiêu: xác nhận toàn diện chất lượng, bảo mật và hiệu năng của bản Orca Tauri trên cả 3 OS trước khi mở khóa cutover F1. Không dựa trên cảm tính — mọi tiêu chí phải có lệnh chạy và số liệu đo thực tế.

**Phụ thuộc:** D1–D4, E1, E2.

## Danh sách task chi tiết

### E3.1 — Golden E2E journeys trên Tauri (TODO)

- [ ] Chuyển/mở rộng harness kiểm thử E2E (`tests/e2e/golden-journeys/`) chạy được trên bản Orca Tauri ở chế độ ẩn cửa sổ (`ORCA_BACKGROUND_LAUNCH=1`, không steal focus) cho các luồng bắt buộc:
  - App boot + load profile + render workspace + lưu/đọc `settings`/`ui`/`keybindings`.
  - Mở/sửa/lưu file (`golden-file-open-edit-save`).
  - Source control: diff + commit (`golden-source-control-commit`, `golden-source-control-open-diff`).
  - Terminal & agent launch (`golden-agent-tui-launch`, `golden-shell-after-agent-exit`, `golden-tab-bar-agent-launch`).
  - Profile index bền vững (`golden-posix-profile-index-fsync`).
  - Browser (theo phạm vi ADR 0005), remote `orcad` / SSH, và auto-update (`win-update-e2e`, `win-crash-survival-e2e`).
- [ ] Thực thi đầy đủ trên ma trận OS: macOS (arm64), Windows 11 (x64), Linux (Ubuntu).

### E3.2 — Kiểm thử độ bền native (Chaos & Fault Injection) (TODO)

- [ ] PTY & process leak test: mở/đóng 50 terminal, kill app đột ngột, sleep/wake → 0 orphan process, 0 FD leak.
- [ ] File lock & DB resilience: 2 instance mở cùng lúc (single-instance lock hoạt động), file DB read-only hoặc bị khóa → không crash, báo lỗi rõ.
- [ ] Keychain denied / locked: không crash, không treo startup, hướng dẫn người dùng kết nối lại.

### E3.3 — Security audit toàn diện (TODO)

- [ ] **Capabilities & ACL:** rà mọi file trong `native/orca-tauri/capabilities/*.json` — chỉ cấp quyền tối thiểu theo từng window label; không mở rộng quyền FS/Shell tổng quát.
- [ ] **CSP & isolation:** xác nhận CSP của renderer, guest webview (browser) và plugin iframe không yếu hơn bản Electron; trang ngoài không truy cập được `window.__TAURI_INTERNALS__` hay `window.api`.
- [ ] **Boundary fuzzing & injection:** kiểm tra path traversal (`../`, symlink, UNC Windows), command injection (`shell.openExternal`, `git`, `ssh`, `cli`), và secret redaction trong log/crash report.
- [ ] **Dependency audit:** chạy `cargo audit` / `cargo deny` cho `native/orca-tauri/Cargo.lock` và `pnpm check:dependencies`.

### E3.4 — Benchmark hiệu năng trước/sau (đối chiếu [performance-findings.md](performance-findings.md)) (TODO)

- [ ] Ghi nhận baseline Electron và đo lại trên Tauri (cùng máy, cùng profile fixture, trung vị ≥5 lần chạy):
  - **Cold startup time** (đến khi renderer interactive — so với `bench:startup`).
  - **RAM idle & multi-terminal** (RSS tổng app + webview + daemon).
  - **Idle CPU & main-thread jank** (so với `bench:idle-cpu`, `bench:main-thread-jank`).
  - **Terminal throughput & cold-park reveal** (so với `bench:cold-park-reveal`, `bench:cold-park-resource`).
  - **Installer & unpacked disk size** (macOS `.dmg`/`.app`, Windows installer, Linux `.AppImage`/`.deb`).
- [ ] Xác nhận không có hạng mục nào tệ hơn ngưỡng cho phép đã chốt; lập bảng so sánh đính kèm vào báo cáo cutover.

### E3.5 — Triage defect & Go/No-Go sign-off (TODO)

- [ ] Phân loại toàn bộ lỗi còn mở: **P0 Blocker** (phải bằng 0 trước F1), **P1 Non-blocker** (có workaround), **Follow-up** (sau cutover).

## Hoàn tất khi

- [ ] 0 P0 Blocker; 0 lỗi bảo mật Critical/High chưa xử lý.
- [ ] Golden E2E pass trên macOS, Windows, Linux với bằng chứng log/artifact.
- [ ] Báo cáo benchmark trước/sau hoàn chỉnh và đạt ngưỡng mục tiêu.

> Ghi chú 2026-12-13: E3.1 golden journeys + E3.2 chaos + E3.4 benchmark cần chạy trên 3 OS + harness E2E; E3.3 security audit một phần đã có (CSP + capabilities tối thiểu cho main/popout windows, path traversal tests, redact token trong log). Toàn bộ E3 để cho phase QA/CI đa nền tảng.
