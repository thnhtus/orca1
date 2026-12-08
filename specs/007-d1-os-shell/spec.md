# Feature Specification: D1 — OS shell, window, menu, tray, clipboard & permissions

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — hầu hết namespace DONE; còn system tray, popout windows, deep links/protocol, `onSystemResumed`, macOS window-material/traffic lights, và lỗi thiếu quyền có cấu trúc.

**Input**: Work item D1 trong `docs/tauri-migration/D1-os-shell.md`.

## Ngữ cảnh

Đã có trong `native/orca-tauri/`: window controls/events, close guard, zoom, native App Menu (`install_app_menu`/`on_menu_event` trong `main.rs`), OS dialogs (`os_dialogs.rs`), OS shell (`os_shell.rs`), clipboard đầy đủ (`os_clipboard.rs`, gồm timed secret 60s), notifications (`osascript`/`notify-send`/PowerShell + `afplay`/`paplay`), TCC prompts, developer/computer-use permissions, `agentAwake`, `preflight`, `cli`, `orcaUninstall`, `dashboard`/`workspaceSpace` (kèm popout state).

Chưa có: **system tray** (xác nhận: không có `TrayIcon`/`tray_icon`/`SystemTray` trong `native/orca-tauri/src`), cửa sổ popout riêng (`dashboard`, `workspaceSpace`, preview windows), custom protocol handler `orca://` + deep links, `onSystemResumed`, macOS `syncTrafficLights`/`setWindowMaterialSuppressed`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Người dùng quản lý cửa sổ như trên Electron (Priority: P1)

Người dùng mở nhiều workspace, mở dashboard/workspace-space ở cửa sổ riêng, đóng/mở lại và thấy vị trí/kích thước được khôi phục đúng trên từng màn hình.

**Why this priority**: Cửa sổ là bề mặt tương tác chính; sai vị trí/kích thước/DPI làm app khó dùng trên setup nhiều màn hình.

**Independent Test**: Mở popout dashboard, di chuyển sang màn hình thứ hai, đổi kích thước, thoát app, mở lại → vị trí/kích thước/DPI khôi phục đúng.

**Acceptance Scenarios**:

1. **Given** popout dashboard đang mở trên màn hình 2, **When** khởi động lại app, **Then** window khôi phục đúng màn hình, vị trí và kích thước.
2. **Given** window `main` đóng, **When** close guard chạy, **Then** app không thoát nếu còn tác vụ chưa lưu.
3. **Given** macOS, **When** window ở chế độ fullscreen/vibrancy, **Then** traffic lights và window material hiển thị đúng.

---

### User Story 2 - Người dùng dùng tray để chạy nền (Priority: P2)

Người dùng đóng cửa sổ chính nhưng app vẫn chạy ở tray, có menu tray để mở lại hoặc thoát.

**Why this priority**: Là tính năng đã có trên Electron; thiếu nó là mất parity rõ rệt với người dùng chạy nền.

**Independent Test**: Đóng window chính, xác nhận tray icon còn, menu tray có mục "Open" và "Quit" hoạt động.

**Acceptance Scenarios**:

1. **Given** app đang chạy, **When** người dùng chọn "Quit" từ tray, **Then** app thoát sạch (flush PTY, không để process mồ côi).
2. **Given** Linux, **When** tray được bật, **Then** app yêu cầu `libayatana-appindicator` và ghi rõ trong packaging nếu thiếu.

---

### User Story 3 - Link `orca://` mở đúng màn hình trong app (Priority: P3)

Người dùng bấm link `orca://skill-share/...`, `orca://plugin-install/...` hoặc mở file markdown từ ngoài; app nhận và điều hướng đúng, chỉ một instance xử lý.

**Why this priority**: Deep link là đường vào từ web/email; hỏng thì tính năng chia sẻ skill/plugin không hoạt động.

**Independent Test**: Bấm link `orca://plugin-install/<id>` khi app đã chạy và khi app chưa chạy; cả hai đưa người dùng tới đúng màn hình.

**Acceptance Scenarios**:

1. **Given** app chưa chạy, **When** bấm link `orca://`, **Then** app khởi động và xử lý link pending.
2. **Given** app đang chạy (single instance), **When** bấm link, **Then** instance hiện tại nhận sự kiện, không mở instance thứ hai.

---

### User Story 4 - Clipboard đầy đủ định dạng, có secret tự xóa (Priority: P2)

Người dùng copy ảnh, HTML, đường dẫn file, hoặc copy secret; secret tự xóa khỏi clipboard sau 60 giây nếu không đổi.

**Why this priority**: Thiếu định dạng clipboard phá flow dán ảnh/rich text; secret tồn đọng là rủi ro bảo mật.

**Independent Test**: Copy ảnh từ app khác → dán vào Orca; copy secret → sau 60s kiểm tra clipboard đã bị xóa.

**Acceptance Scenarios**:

1. **Given** clipboard có ảnh PNG, **When** người dùng paste, **Then** ảnh được lưu thành temp file và chèn đúng.
2. **Given** người dùng copy secret qua `writeSecretClipboardText`, **When** 60s trôi qua không đổi, **Then** clipboard được xóa.

---

### User Story 5 - Thiếu quyền hệ thống thì báo rõ, không im lặng (Priority: P3)

Khi TCC (Accessibility/Full Disk Access) bị từ chối hoặc backend clipboard thiếu, người dùng thấy thông báo rõ và nút mở System Settings.

**Why this priority**: Lỗi im lặng khiến người dùng tưởng app hỏng.

**Independent Test**: Từ chối quyền Accessibility, mở tính năng cần quyền; xác nhận thấy lỗi có mã + hướng dẫn.

**Acceptance Scenarios**:

1. **Given** quyền TCC bị từ chối, **When** gọi API cần quyền, **Then** nhận lỗi có `code` (ví dụ `permission_denied`) và UI có nút mở Settings.
2. **Given** Linux thiếu backend clipboard, **When** đọc clipboard, **Then** nhận lỗi có cấu trúc, không crash.

### Edge Cases

- macOS: `syncTrafficLights` và `setWindowMaterialSuppressed` (vibrancy/translucency) phải hoạt động khi window ở chế độ fullscreen/ẩn.
- Popout window label phải nằm trong danh sách tập trung; không tự sinh label ngoài danh sách.
- Deep link đến khi app đang tắt → phải xếp hàng pending và xử lý sau khi renderer sẵn sàng.
- Tray trên Linux cần dependency `libayatana-appindicator`; thiếu phải fail có thông báo, không crash im lặng.
- `onSystemResumed` (sau sleep/wake) phải phát event để PTY/agent cập nhật trạng thái.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: Host MUST quản lý window labels tập trung trong Rust (`main`, popout `dashboard`, popout `workspaceSpace`, preview windows).
- **FR-002**: Host MUST khôi phục kích thước, vị trí và DPI của từng window trên đa màn hình.
- **FR-003**: macOS MUST xử lý `syncTrafficLights` và `setWindowMaterialSuppressed` (vibrancy/translucency).
- **FR-004**: Host MUST hỗ trợ system tray với menu (Open/Quit) trên macOS, Windows, Linux.
- **FR-005**: Host MUST handle custom protocol `orca://` và deep links (`onOpenSkillShare`, `onOpenPluginInstallLink`, `onOpenMarkdownFiles`, `onBotLinkPending`).
- **FR-006**: Single-instance MUST forward deep link tới instance đang chạy, không tạo instance thứ hai.
- **FR-007**: Clipboard MUST hỗ trợ text, HTML, image, file paths, URI list và timed secret (tự xóa 60s).
- **FR-008**: Host MUST cung cấp `performNativePaste`, `performNativeSelectionAction`, focus state và context menu targets.
- **FR-009**: Notifications MUST dispatch native trên 3 OS và phát event khi người dùng tương tác.
- **FR-010**: Host MUST phát `onSystemResumed` và cập nhật trạng thái awake/power-save.
- **FR-011**: Lỗi thiếu quyền (TCC denied, thiếu clipboard backend) MUST trả mã lỗi có cấu trúc.
- **FR-012**: UI MUST hiển thị thông báo rõ ràng kèm đường dẫn/hành động mở System Settings khi thiếu quyền.
- **FR-013**: Mọi hành vi OS-specific MUST được kiểm tra trên macOS, Windows, Linux với ngoại lệ ghi rõ.

### Key Entities

- **WindowSpec**: label, kind (main/popout/preview), persisted geometry (size, position, display id, DPI), material settings.
- **DeepLink**: scheme, host, path, payload, arrival state (queued/delivered).
- **ClipboardPayload**: mime type, content, secret flag, expiry.
- **PermissionState**: permission kind, status (granted/denied/unknown/unsupported), remediation action.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: Popout window khôi phục đúng vị trí/kích thước/DPI trên 2 màn hình ở 3/3 lần thử.
- **SC-002**: Tray icon hiển thị và menu Open/Quit hoạt động trên macOS, Windows 11 và Ubuntu.
- **SC-003**: Deep link `orca://` mở đúng màn hình khi app chạy và khi app tắt (2/2 trường hợp).
- **SC-004**: Secret clipboard tự xóa trong khoảng 60–75 giây ở 3/3 lần thử.
- **SC-005**: 4/4 tình huống thiếu quyền hiển thị lỗi có mã + hướng dẫn, không crash.
- **SC-006**: 0 process mồ côi sau khi Quit từ tray khi đang có 3 terminal mở.

## Assumptions

- Tray là tính năng bắt buộc parity (đã có trên Electron), không phải tùy chọn.
- `dashboard` và `workspaceSpace` popout giữ hành vi hiện tại của Electron.
- Linux tray chấp nhận phụ thuộc `libayatana-appindicator`; packaging E1 chịu trách nhiệm khai báo.
- Dialog native dùng cách hiện có (`osascript` macOS, WinForms STA Windows, `zenity` Linux) — không thay bằng plugin mới trừ khi có lý do.
- `ORCA_BACKGROUND_LAUNCH=1` áp dụng cho mọi test UI tự động (không steal focus).
