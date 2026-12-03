# B2 — Thay build/dev/CI bằng Tauri (TODO — 0%)

Mục tiêu: tích hợp build, test, lint và smoke test Tauri vào `package.json` và GitHub Actions trên cả 3 OS (macOS, Windows, Linux) song song với Electron trong giai đoạn chuyển tiếp, đảm bảo tới F1 có thể rút Electron ra mà CI còn lại không gãy.

**Phụ thuộc:** B1.2, B1.4.

## Danh sách task chi tiết

### B2.1 — Scripts cục bộ trong `package.json` (TODO)

- [ ] Thêm nhóm script chuẩn (chạy song song với Electron scripts hiện tại):
  - `dev:tauri`: khởi chạy Vite renderer (`config/vite.tauri.config.ts`) + `cargo run` host ở port riêng.
  - `build:tauri:web`: `vite build --config config/vite.tauri.config.ts`.
  - `build:tauri`: build renderer + `cargo build --release --manifest-path native/orca-tauri/Cargo.toml`.
  - `test:tauri`: `cargo test --manifest-path native/orca-tauri/Cargo.toml` + `vitest run src/renderer/src/tauri-host/host-call-contract.test.ts`.
  - `lint:tauri`: `cargo clippy --manifest-path native/orca-tauri/Cargo.toml --all-targets -- -D warnings` + `cargo fmt --check`.
  - `smoke:tauri`: build packaged + chạy `ORCA_TAURI_SMOKE=app node native/orca-tauri/scripts/smoke.mjs --release` (với `ORCA_BACKGROUND_LAUNCH=1`).
- [ ] Đảm bảo `pnpm check:changed` phát hiện thay đổi trong `native/orca-tauri/` và `src/renderer/src/tauri-host/` để tự chạy contract test + Rust check.

### B2.2 — Tách bạch artifact dùng chung khỏi Electron (TODO)

- [ ] Rà soát các script trong `config/scripts/` đang dùng chung cho CLI, `orcad`, web, mobile và desktop (`workspace-package-build`, `cli-build`, `orcad-distribution`, `web-build`, `mobile-web-app`) — đảm bảo không script nào ngoài desktop kéo `electron` hoặc `ensure:electron-runtime`.
- [ ] Giữ `check:runtime-electron-ratchet` và mở rộng kiểm tra không để `src/renderer/src/tauri-host/` hay `src/shared/` import `electron`.

### B2.3 — GitHub Actions CI cho Tauri (macOS, Windows, Linux) (TODO)

- [ ] Tạo workflow `.github/workflows/tauri-check.yml` chạy trên PR khi đụng `native/orca-tauri/**`, `src/renderer/src/tauri-host/**`, `src/shared/**`, `config/vite.tauri.config.ts`:
  - Pin Rust toolchain bằng `native/orca-tauri/rust-toolchain.toml` (MSRV + `rustfmt` + `clippy`).
  - Cache Cargo an toàn (`Swatinem/rust-cache` với `workspaces: native/orca-tauri`).
  - Matrix 3 OS: `macos-latest`, `windows-latest`, `ubuntu-latest` (cài sẵn deps WebKitGTK/libgtk-3 trên Ubuntu).
  - Chạy: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `pnpm tc:web`, `host-call-contract.test.ts`, và `build:tauri`.
- [ ] Thêm bước smoke test headless/ẩn cửa sổ (`ORCA_BACKGROUND_LAUNCH=1`) trên macOS (và xvfb trên Linux / runner phù hợp trên Windows).

### B2.4 — Chuẩn bị đường thay thế các workflow release & E2E (TODO)

- [ ] Lập danh sách đối chiếu các workflow Electron hiện hành (`adhoc-mac-build.yml`, `daily-mac-build.yml`, `hourly-mac-build.yml`, `release-mac-build.yml`, `dev-channel-win-build.yml`, `dev-channel-win-publish.yml`, `e2e.yml`, `win-update-e2e.yml`) và tạo skeleton tương ứng cho Tauri (nối sang E1 và E3).

## Hoàn tất khi

- [ ] `pnpm test:tauri`, `pnpm lint:tauri`, `pnpm build:tauri` chạy sạch cục bộ và reproducible (`Cargo.lock` + `rust-toolchain.toml` được pin).
- [ ] `.github/workflows/tauri-check.yml` xanh trên cả 3 OS (macOS, Windows, Linux).
- [ ] Renderer, CLI, `orcad`, web và mobile build/test độc lập, không cần cài Electron binary.
