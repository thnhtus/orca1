# B2 — Thay build/dev/CI bằng Tauri (ĐANG LÀM)

Mục tiêu: tích hợp build, test, lint và smoke test Tauri vào `package.json` và GitHub Actions trên cả 3 OS (macOS, Windows, Linux) song song với Electron trong giai đoạn chuyển tiếp, đảm bảo tới F1 có thể rút Electron ra mà CI còn lại không gãy.

**Phụ thuộc:** B1.2, B1.4.

## Danh sách task chi tiết

### B2.1 — Scripts cục bộ trong `package.json` (ĐANG LÀM)

- [x] Thêm nhóm script chuẩn đa nền tảng trong `package.json` + wrapper `native/orca-tauri/scripts/build.mjs`:
  - `dev:tauri:web`, `build:tauri:web`, `build:tauri`, `test:tauri`, `lint:tauri`, `smoke:tauri`.
- [ ] Đảm bảo `pnpm check:changed` phát hiện thay đổi trong `native/orca-tauri/` và `src/renderer/src/tauri-host/` để tự chạy contract test + Rust check.

### B2.2 — Tách bạch artifact dùng chung khỏi Electron (TODO)

- [ ] Rà soát các script trong `config/scripts/` đang dùng chung cho CLI, `orcad`, web, mobile và desktop (`workspace-package-build`, `cli-build`, `orcad-distribution`, `web-build`, `mobile-web-app`) — đảm bảo không script nào ngoài desktop kéo `electron` hoặc `ensure:electron-runtime`.
- [ ] Giữ `check:runtime-electron-ratchet` và mở rộng kiểm tra không để `src/renderer/src/tauri-host/` hay `src/shared/` import `electron`.

### B2.3 — GitHub Actions CI cho Tauri (macOS, Windows, Linux) (ĐANG LÀM)

- [x] Tạo `native/orca-tauri/rust-toolchain.toml` (kèm `rustfmt` + `clippy`) và workflow `.github/workflows/tauri-check.yml` chạy matrix 3 OS (`ubuntu-24.04`, `macos-15`, `windows-2025`) với `Swatinem/rust-cache@v2`, `cargo fmt`/`clippy`/`test`, `host-call-contract.test.ts`, `tc:web`, và packaged `build:tauri`.
- [ ] Xác nhận lần chạy xanh trên GitHub Actions PR cho cả 3 OS và thêm bước smoke test headless.

### B2.4 — Chuẩn bị đường thay thế các workflow release & E2E (TODO)

- [ ] Lập danh sách đối chiếu các workflow Electron hiện hành (`adhoc-mac-build.yml`, `daily-mac-build.yml`, `hourly-mac-build.yml`, `release-mac-build.yml`, `dev-channel-win-build.yml`, `dev-channel-win-publish.yml`, `e2e.yml`, `win-update-e2e.yml`) và tạo skeleton tương ứng cho Tauri (nối sang E1 và E3).

## Hoàn tất khi

- [ ] `pnpm test:tauri`, `pnpm lint:tauri`, `pnpm build:tauri` chạy sạch cục bộ và reproducible (`Cargo.lock` + `rust-toolchain.toml` được pin).
- [ ] `.github/workflows/tauri-check.yml` xanh trên cả 3 OS (macOS, Windows, Linux).
- [ ] Renderer, CLI, `orcad`, web và mobile build/test độc lập, không cần cài Electron binary.
