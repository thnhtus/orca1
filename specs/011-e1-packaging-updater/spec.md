# Feature Specification: E1 — Packaging, signing, notarization & updater

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — IPC `updater` 13/13 đã nối nhưng engine là stub (`{"state":"idle"}` + persisted flags). Chưa có: bundle/installer 3 OS, signing/notarization, `tauri-plugin-updater`, R2 manifest, ma trận test cài/update.

**Input**: Work item E1 trong `docs/tauri-migration/E1-packaging.md`.

## Ngữ cảnh

Hiện trạng kỹ thuật (đã kiểm): `native/orca-tauri/tauri.conf.json` có `"version": "0.0.0"`, `"bundle": {"active": false, "icon": []}`, `"app": {"windows": [], "security": {"csp": null}}`. `Cargo.lock` không có plugin Tauri nào (`grep -c tauri-plugin` = 0). `updater.rs` là máy trạng thái `idle` + domain `updaterState` (nudgeDismissedAt/availableDismissedAt/snoozedAt), `updater_check` phát `checking → not-available`, `updater_quit_and_install` sleep 120ms rồi `app.restart()`, `updater_list_builds` trả `{ok:true, channel, builds:[]}`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng cài app như một app bình thường trên từng OS (Priority: P1)

Người dùng tải `.dmg` trên macOS, `.exe`/`.msi` trên Windows, `.AppImage`/`.deb` trên Linux; cài, mở, thấy icon đúng, `orca://` đăng ký.

**Why this priority**: Không có installer thì không phát hành được; đây là điều kiện tồn tại của bản Tauri.

**Independent Test**: Build installer cho từng OS, cài trên máy sạch, mở app và xác nhận `orca://` mở được.

**Acceptance Scenarios**:

1. **Given** máy macOS sạch, **When** cài `.dmg`, **Then** app xuất hiện trong Applications, mở được, `orca://` đăng ký trong `Info.plist`.
2. **Given** Windows 11 sạch, **When** cài `.exe` NSIS, **Then** app có shortcut Start Menu, `orca://` đăng ký, không hiện cửa sổ console.
3. **Given** Ubuntu, **When** cài `.deb`/`.AppImage`, **Then** có `.desktop` entry, icon đúng, MIME/URL handler `orca://`.

---

### User Story 2 - Bản cài được ký và qua kiểm tra bảo mật OS (Priority: P1)

Người dùng macOS không thấy cảnh báo "unidentified developer"; Windows không bị SmartScreen chặn; Linux có checksum hợp lệ.

**Why this priority**: Bản không ký không dùng được trong thực tế và có thể bị OS chặn hẳn.

**Independent Test**: Chạy `spctl -a -vv` trên `.app`; mở installer trên Windows sạch và xem SmartScreen; kiểm tra `sha256sum` khớp file công bố.

**Acceptance Scenarios**:

1. **Given** `.app` đã notarize, **When** chạy `spctl`, **Then** Gatekeeper accept.
2. **Given** installer Windows đã ký Authenticode, **When** cài, **Then** publisher hiển thị tên hợp lệ, không cảnh báo unknown publisher.
3. **Given** artifact Linux, **When** kiểm checksum, **Then** khớp giá trị công bố.

---

### User Story 3 - App tự cập nhật thật qua kênh phát hành (Priority: P1)

Người dùng đang dùng v1 nhận thông báo có v1.1, tải và cập nhật; nếu bản mới crash lúc boot thì rollback.

**Why this priority**: Không có updater thật thì bản phát hành sai không thể sửa nhanh.

**Independent Test**: Trỏ updater tới một manifest thử trên R2 với version cao hơn; xác nhận phát hiện, tải, verify chữ ký, cài, restart sang version mới.

**Acceptance Scenarios**:

1. **Given** manifest hợp lệ có version cao hơn, **When** `updater_check`, **Then** phát hiện bản mới và `download` tải đúng artifact.
2. **Given** manifest bị sửa (sai chữ ký), **When** tải, **Then** từ chối cài và giữ version hiện tại.
3. **Given** bản mới crash lúc boot, **When** app khởi động lại, **Then** rollback về version trước hoặc vào chế độ an toàn có thông báo.

---

### User Story 4 - Nâng cấp từ Electron sang Tauri không tạo 2 bản song song (Priority: P2)

Người dùng đang dùng bản Electron cuối, cài bản Tauri đầu; app tên/bundle ID `com.stablyai/orca` giữ nguyên, binary cũ được thay thế sạch.

**Why this priority**: Hai bản song song gây nhầm lẫn dữ liệu và tranh chấp single-instance.

**Independent Test**: Trên máy có Electron bản cuối, chạy updater/cài bản Tauri; kiểm tra chỉ còn 1 app, dữ liệu được migration (E2).

**Acceptance Scenarios**:

1. **Given** Electron bản cuối đã cài, **When** cài bản Tauri, **Then** chỉ còn 1 app, bundle ID giữ nguyên, không có 2 icon.
2. **Given** người dùng cố quay lại Electron, **When** chạy, **Then** có tài liệu chính sách downgrade rõ ràng.

### Edge Cases

- Kênh `hourly`/`daily`/`dev`/`release` phải tách manifest; không được trộn.
- Manifest `latest.json` trên R2 phải có chữ ký; public key nhúng `tauri.conf.json`, private key trên CI secrets.
- macOS Universal binary (aarch64 + x86_64) hoặc tách kiến trúc — chọn và ghi rõ.
- Windows arm64 ngoài x64: quyết định hỗ trợ hay bỏ, ghi trong spec/parity.
- Linux Wayland/X11 cài đặt phải chạy; AppImage cần FUSE hoặc fallback extract.
- `macos-shipit-scheduling` crate có thể không còn cần nếu bỏ Squirrel.Mac — phải quyết định.
- `updater_show_linux_package` phải lỗi rõ khi không có package cache.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: macOS MUST build `.app` + `.dmg` với icon và `Info.plist` (`orca://`, file associations, camera/mic/accessibility usage strings).
- **FR-002**: Windows MUST build NSIS/WiX `.msi` (x64, quyết định arm64), bootstrap WebView2 Evergreen, đăng ký `orca://`, shortcut Start Menu/uninstall.
- **FR-003**: Linux MUST build `.AppImage`, `.deb`, `.rpm` với `.desktop` entry, icon, MIME/URL handler `orca://`.
- **FR-004**: Bundle MUST đóng gói binary phụ cần thiết (`orcad`, helper trong `native/*`) qua `bundle.externalBin`/`bundle.resources`.
- **FR-005**: macOS MUST ký Developer ID + Hardened Runtime + notarize (`notarytool`) và pass `verify:macos-entitlements`.
- **FR-006**: Windows MUST ký Authenticode cho binary chính, installer và updater.
- **FR-007**: Linux MUST phát hành checksum SHA256 + chữ ký GPG/minisign.
- **FR-008**: Updater MUST dùng `tauri-plugin-updater` với cặp khoá ký manifest (public trong config, private trong CI secrets).
- **FR-009**: Hệ thống MUST có kênh `stable`/`daily`/`hourly`/`dev` với định dạng `latest.json` trên R2 mirror.
- **FR-010**: Updater MUST tải, verify chữ ký, cài và hỗ trợ rollback khi bản mới crash lúc boot.
- **FR-011**: Namespace `updater` 13 member MUST trả trạng thái thật từ engine, không phải stub.
- **FR-012**: Pipeline phát hành MUST NOT gọi `electron-builder`, `electron-updater`, `@electron/osx-sign`.
- **FR-013**: MUST có ma trận test: cài mới (3 OS), nâng cấp Electron→Tauri, Tauri vN→vN+1, lỗi mạng giữa chừng, uninstall sạch, chính sách downgrade.

### Key Entities

- **ReleaseChannel**: name (stable/daily/hourly/dev), manifest URL, signing key ref.
- **Artifact**: OS, arch, format, signature, checksum, size.
- **UpdateManifest**: version, notes, artifact list, signature.
- **InstallTest**: OS, arch, install path, result, evidence link.
- **UpdaterStatus**: state (idle/checking/available/downloading/ready/error), error code, rollback state.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: Gatekeeper pass trên macOS, SmartScreen/Authenticode sạch trên Windows, checksum hợp lệ trên Linux — 3/3.
- **SC-002**: Auto-update `Tauri vN → vN+1` chạy thật trên 3/3 OS với log bằng chứng.
- **SC-003**: Nâng cấp điện từ Electron bản cuối sang Tauri chỉ còn 1 app, 0 icon trùng, bundle ID giữ nguyên.
- **SC-004**: 0 tham chiếu `electron-builder`/`electron-updater`/`@electron/osx-sign` trong pipeline phát hành mới.
- **SC-005**: Manifest sai chữ ký bị từ chối 3/3 lần; rollback khi crash thành công 1/1 (test có chủ đích).
- **SC-006**: `updater` namespace trả state thật (không `not-available` hardcode) khi có bản mới.

## Assumptions

- CI secrets cho signing/notarization có sẵn hoặc sẽ được cấp (Apple Developer ID, Windows cert, GPG key).
- R2 bucket mirror hiện có thể dùng cho release manifest (`release-mirror-r2.yml` sẽ được cập nhật).
- `tauri-plugin-updater` được chấp nhận thêm plugin (ghi capability + rủi ro theo A2).
- Bundle ID `com.stablyai/orca` giữ nguyên để tương thích dữ liệu và updater.
- Test cài mới cần máy/VM sạch; CI ảo có thể chỉ chạy phần build, phần cài là manual có log.
