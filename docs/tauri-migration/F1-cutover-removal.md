# F1 — Cutover và xóa Electron hoàn toàn (TODO — 0%)

**Điều kiện tiên quyết (hard gate):** B1, B2, C1, C2, D1–D4 hoàn tất; E1 (packaging/updater), E2 (data upgrade) và E3 (QA/security/perf sign-off, 0 P0 blocker) đều ở trạng thái `DONE`.

Mục tiêu: chuyển phát hành mặc định sang Tauri, theo dõi ổn định sau phát hành, sau đó **xóa hoàn toàn** mọi mã nguồn, cấu hình, dependency và CI job liên quan tới Electron theo ADR 0001.

## Danh sách task chi tiết

### F1.1 — Rollout theo kênh & theo dõi ổn định (TODO)

- [ ] Phát hành Tauri trên kênh nội bộ (`hourly` / `daily` / `dev`) trước, xác nhận auto-update `Electron → Tauri` hoạt động thực tế.
- [ ] Mở rollout rộng sang kênh `stable` theo tỷ lệ phần trăm (ví dụ 10% → 50% → 100%).
- [ ] Theo dõi telemetry trong cửa sổ ổn định đã chốt: crash rate, lỗi migration dữ liệu E2, lỗi kết nối PTY/Git/SSH, tỷ lệ `HostMethodNotMigratedError` (phải bằng **0**).

### F1.2 — Xóa dependency & cấu hình build Electron (TODO)

- [ ] Gỡ khỏi `package.json` và `pnpm-lock.yaml`: `electron`, `electron-vite`, `electron-builder`, `electron-updater`, `@electron/osx-sign`, `@electron/rebuild`, `@electron-toolkit/tsconfig`, `node-pty` (nếu D2 không còn dùng), `ssh2` (nếu D4 không còn dùng).
- [ ] Xóa `electron.vite.config.ts`, `config/scripts/electron-installation/`, các script chỉ dành cho Electron trong `config/scripts/desktop-build/`, `config/scripts/desktop-distribution/`, và các script `build:electron-vite` / `ensure:electron-runtime` trong `package.json`.
- [ ] Đổi tên các script phát triển/build chính (`dev`, `build:desktop`, `test:e2e`) trỏ thẳng sang Tauri.

### F1.3 — Xóa `src/preload` và mã Electron trong `src/main` (TODO)

- [ ] Xóa toàn bộ `src/preload/` (bao gồm `src/preload/index.ts`, `src/preload/api/*`, và 8 preload phụ browser/plugin/doc-preview); di chuyển `PreloadApi` types sang `src/shared/` hoặc `src/renderer/src/host-api/` để giữ type contract cho renderer + web.
- [ ] Xóa mọi nhánh code kiểm tra `isElectron` / adapter tương thích Electron trong `src/renderer/` và `src/shared/`.
- [ ] Xóa toàn bộ mã `src/main/` chỉ phục vụ Electron host (735 file import `electron` + 1.035 IPC handlers) và các native addon không còn consumer.

### F1.4 — Dọn CI, test harness & tài liệu (TODO)

- [ ] Xóa hoặc thay thế các GitHub Actions workflow Electron cũ (`adhoc-mac-build.yml`, `daily-mac-build.yml`, `hourly-mac-build.yml`, `release-mac-build.yml`, `dev-channel-win-*.yml`, `e2e.yml` bản Electron, `check:runtime-electron-ratchet`).
- [ ] Cập nhật `AGENTS.md`, `README.md`, `.github/CONTRIBUTING.md` và docs nội bộ sang quy trình dev/build/test Tauri.

### F1.5 — Kiểm chứng cuối cùng từ repo sạch (TODO)

- [ ] Chạy kiểm tra quét tồn dư Electron trên toàn repo:
  ```bash
  rg -i "from ['\"]electron['\"]|electron-vite|electron-builder|electron-updater" src config package.json .github
  ```
  → **0 kết quả** (ngoại trừ ghi chú lịch sử có chủ đích trong `docs/tauri-migration/`).
- [ ] Chạy full build + unit tests + E2E smoke trên bản clone sạch ở cả macOS, Windows, Linux.

## Hoàn tất khi

- [ ] Không còn package `electron*`, `src/preload/`, `electron.vite.config.ts` hay import `electron` trong source, config, scripts và CI.
- [ ] Bản phát hành Tauri là bản duy nhất trên mọi kênh và mọi OS, không có fallback Electron.
- [ ] Lưu đầy đủ commit SHA và log lệnh kiểm chứng của F1.5 vào [README.md](README.md).

> Ghi chú 2026-12-13: F1 cutover chỉ bắt đầu sau khi E1 (packaging/signing), E2 (data upgrade 3 OS), E3 (QA/security/benchmark) đạt gate. Hiện chưa đủ điều kiện; không xóa Electron trong phase này.
