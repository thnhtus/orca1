# B1 — Dựng Tauri host tối thiểu (ĐANG LÀM)

Mục tiêu: tạo host Tauri + Rust chạy được với renderer hiện tại, nhưng không thêm Electron làm runtime dự phòng.

## Việc cần làm

- [x] Tạo `native/orca-tauri/` (không đặt `src-tauri/` ở root vì `check-root-directory-entries` chặn entry mới ở root; nằm trong `native/` như các crate Rust có sẵn). Cargo crate `orca-tauri`, `tauri.conf.json`, `build.rs`, icon.
- [x] Build renderer cho host: `config/vite.tauri.config.ts` → `out/tauri` (input `src/renderer/index.html` là entry desktop thật, không phải `web-index.html`). Electron build giữ nguyên trong lúc chuyển.
- [x] Một cửa vào host API duy nhất: command `host_call { method, params }` dispatch `platform.get`, `stats.getSummary`; method lạ trả lỗi `unknown host method: <name>` (không trả default — default sẽ biến tính năng thiếu thành dữ liệu bịa).
- [x] Inject giá trị sync qua init script: `platform.get` là sync trong contract preload, Tauri không có sync IPC, nên host nhét `window.__ORCA_TAURI_PLATFORM__` trước khi renderer chạy.
- [ ] Thêm app lifecycle, logging, panic/crash capture và graceful shutdown.
- [ ] Thêm capability file (deny-by-default) khi bắt đầu expose API thật; hiện chỉ có command nội bộ, chưa dùng plugin.
- [ ] Xác định build/runtime blockers Windows và Linux (chưa chạy — dev toolchain ở đây là macOS).
- [ ] Dùng Tauri plugin chỉ khi plugin đáp ứng yêu cầu và quyền; ghi quyết định dependency.

## Bằng chứng (macOS, 2026-11-28)

Window luôn `visible: false`, không lấy focus. Kết quả trả về qua command `host_smoke_report` rồi host `exit(0|1)`; runner là `native/orca-tauri/scripts/smoke.mjs`.

- Host API trực tiếp (`ORCA_TAURI_SMOKE=1`, trang `tauri-smoke.html`): `host_info`, `host_echo`, `host_call('platform.get'|'stats.getSummary')`, init script và lỗi `unknown host method` đều đúng.
- Ứng dụng thật (`ORCA_TAURI_SMOKE=app`, trang `index.html`):
  - `pnpm exec vite build --config config/vite.tauri.config.ts`
  - `TAURI_CONFIG='{"build":{"devUrl":null}}' cargo build --release --manifest-path native/orca-tauri/Cargo.toml`
  - `ORCA_TAURI_SMOKE=app node native/orca-tauri/scripts/smoke.mjs --release`
  - → `PAGE_LOAD Finished url=tauri://localhost` / `SMOKE OK {"url":"tauri://localhost","platform":{"platform":"macos",...},"stats":{"totalAgentsSpawned":78,...},"title":"Orca","rootChildren":1}` — renderer desktop thật boot dưới Tauri, `window.api` do bridge của Tauri cài, `stats.getSummary` đọc đúng `orca-stats.json` thật của app.

`TAURI_CONFIG='{"build":{"devUrl":null}}'` chỉ ảnh hưởng lần `cargo build` kế tiếp, nên build packaged phải chạy lại sau khi đổi config.

## Lưu ý

- `tauri.conf.json` đặt `app.windows: []` — window do `create_main_window()` trong Rust tạo. Khai báo window ở cả hai chỗ làm Tauri panic `a webview with label main already exists` (SIGABRT trong `_sendFinishLaunchingNotification`).
- `identifier: com.stablyai.orca`; `frontendDist: ../../out/tauri`; `devUrl` trỏ `http://127.0.0.1:5174` và **chưa dùng được** vì 5173/5174 đang thuộc project khác (`dommief-ui`), không phải Orca. Dev mode sẽ mở server riêng của Orca ở port trống (5291–5293 đang trống) khi cần.
- `native/orca-tauri/.gitignore` chỉ bỏ `target/`; `Cargo.lock` được commit để build tái lập.
- Chưa có `capabilities/` (deny-by-default theo default Tauri; khi expose command thật phải thêm capability).
- Chưa chạy trên Windows/Linux (blocker để ghi vào F1/E1).

## Hoàn tất khi

- Tauri dev run và packaged smoke app mở renderer; command/event mẫu hoạt động. ✔ (macOS, packaged)
- Capability mặc định deny-by-default; không expose API native tổng quát. (đúng theo default, chưa test khi có command thật)
- Không thay đổi code sản phẩm để giả lập tính năng chưa migrate. ✔
- Không có Electron fallback trong app Tauri. ✔
