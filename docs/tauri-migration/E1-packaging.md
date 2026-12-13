# E1 — Packaging, signing, notarization & updater (ĐANG LÀM — `updater` 13/13 IPC đã nối)

Mục tiêu: xây dựng pipeline đóng gói, ký số và tự động cập nhật thuần Tauri cho macOS, Windows và Linux trên toàn bộ kênh phát hành (`hourly`/`daily`/`dev`/`release`), thay thế hoàn toàn `electron-builder`, `@electron/osx-sign` và `electron-updater`.

**Phụ thuộc:** B2 (CI đa nền tảng), D1–D4 (tính năng lõi + `updater` namespace).
**Namespace thuộc đợt này:** `updater` (13 members).

## Danh sách task chi tiết

### E1.1 — Bundle & installer cho 3 hệ điều hành (TODO)

- [ ] **macOS:** cấu hình `.app` + `.dmg` (Universal binary `aarch64-apple-darwin` + `x86_64-apple-darwin` hoặc tách theo kiến trúc hiện hành), icon, `Info.plist` (`orca://` URL scheme, file associations, camera/mic/accessibility usage strings).
- [ ] **Windows:** cấu hình NSIS / WiX `.msi` (x64 + arm64), nhúng hoặc bootstrap WebView2 Evergreen, đăng ký `orca://` protocol, `native/windows-cli-launcher`, cấu hình shortcut Start Menu/uninstall.
- [ ] **Linux:** cấu hình `.AppImage`, `.deb`, `.rpm` với `.desktop` entry, icon, MIME/URL handler `orca://`.
- [ ] Đóng gói kèm các binary phụ cần thiết (sidecar/resources: `orcad`, `native/*` helpers nếu chạy ngoài process) trong `bundle.externalBin` / `bundle.resources`.

### E1.2 — Code signing, notarization & entitlements (TODO)

- [ ] **macOS:** thiết lập Developer ID Application signing, Hardened Runtime, notarization (`notarytool`), và kiểm tra entitlements bằng `verify:macos-entitlements` (`config/scripts/desktop-distribution/macos/verify-macos-entitlements.mjs`) — kiểm tra tương thích với `native/macos-shipit-scheduling` (hoặc loại bỏ nếu không còn dùng Squirrel.Mac).
- [ ] **Windows:** tích hợp quy trình ký Authenticode (tương đương `windows-signing-rehearsal.yml`) cho cả binary chính lẫn installer/updater.
- [ ] **Linux:** tạo checksum SHA256 + chữ ký GPG/minisign cho artifact phát hành.

### E1.3 — Auto-updater (`tauri-plugin-updater` + `updater` 13 members) (ĐANG LÀM)

- [ ] Cấu hình `tauri-plugin-updater` với cặp khóa ký manifest (public key nhúng trong `tauri.conf.json`, private key lưu trên CI secrets).
- [ ] Thiết kế kênh phát hành (stable / daily / hourly / dev) và định dạng `latest.json` trên R2 mirror (cập nhật `release-mirror-r2.yml` và `homebrew-bump.yml`).
- [x] Nối toàn bộ 13 members của namespace `updater` (`domains/updater.rs` + `namespaces/updater.ts`: `getVersion`, `getStatus`, `check`, `download`, `quitAndInstall`, `dismiss*`/`snooze*`, Linux install recovery, `listBuilds`, `onStatus`, `onClearDismissal`).
- [x] Policy check trên feed electron-updater (`native/orca-tauri/src/updater_feed.rs`): so version manifest `latest[-mac|-linux].yml`, chọn repo theo kênh (stable/rc/hourly/daily/adhoc), URL manifest theo tag; `check` báo `available`/`not-available`/`error` thật thay vì luôn `not-available` (manifest lấy từ `ORCA_TAURI_UPDATE_MANIFEST` khi chưa có HTTP client).
- [ ] Nối engine tải/ký thực tế qua `tauri-plugin-updater` và xử lý rollback nếu bản mới crash lúc boot.

### E1.4 — Ma trận kiểm thử cài đặt & cập nhật (TODO)

- [ ] Test cài mới (clean machine) trên macOS (arm64/x64), Windows 11, Ubuntu (X11 & Wayland).
- [ ] Test nâng cấp trực tiếp từ **bản Electron cuối cùng** lên **bản Tauri đầu tiên** (xác nhận tên app, bundle ID `com.stablyai.orca`, thay thế binary cũ sạch sẽ không tạo 2 bản song song).
- [ ] Test auto-update Tauri `vN → vN+1`, lỗi mạng giữa chừng, uninstall sạch (`orcaUninstall`) và chính sách downgrade.

## Hoàn tất khi

- [ ] Artifact ký hợp lệ (Gatekeeper pass trên macOS, SmartScreen/Authenticode sạch trên Windows, checksum hợp lệ trên Linux).
- [ ] Tự động cập nhật `Electron → Tauri` và `Tauri vN → vN+1` đã chạy thử và có bằng chứng trên từng OS.
- [ ] Toàn bộ pipeline phát hành mới không gọi `electron-builder`, `electron-updater` hay `@electron/osx-sign`.

> Ghi chú 2026-12-13: E1.1/E1.2/E1.4 cần CI đa nền tảng + signing secrets + máy test 3 OS — không thể hoàn thành trong môi trường dev hiện tại. E1.3 policy check đã xong; engine tải/ký `tauri-plugin-updater` + rollback hoãn cho phase release engineering.
