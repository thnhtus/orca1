# D1 — OS shell, window, menu, tray, clipboard & permissions (ĐANG LÀM)

Mục tiêu: chuyển toàn bộ năng lực hệ điều hành và quản lý cửa sổ từ Electron (`BrowserWindow`, `Menu`, `Tray`, `clipboard`, `dialog`, `shell`, `Notification`, `globalShortcut`, `powerMonitor`, `screen`, `protocol`) sang Tauri + Rust native.

**Phụ thuộc:** B1.3 (lifecycle/logging), C1.3 (error/validation boundary).
**Namespaces thuộc đợt này:** `ui` (phần window/clipboard/commands: 131/147 còn lại), `app` (25/31 còn lại), `keybindings` (`openFile`/`revealFile`), `dashboard` (11), `workspaceSpace` (popout window sync), `notifications` (9), `appIcon` (2/3 còn lại), `docPreview` (5), `preflight` (7), `cli` (6), `orcaUninstall` (3), `macosTccPrompts` (5), `developerPermissions` (4), `computerUsePermissions` (3), `agentAwake` (2).

## Danh sách task chi tiết

### D1.1 — Multi-window, state/focus & popout windows (ĐANG LÀM)

- [ ] Quản lý window labels tập trung trong Rust (`main`, popout `dashboard`, popout `workspaceSpace`, preview windows); khôi phục kích thước/vị trí/DPI đa màn hình.
- [x] Đã implement nhóm cửa sổ cơ bản trên `main`: `minimize`, `maximize`, `isMaximized`, `isWindowActive`, `onMaximizeChanged`, `onWindowActiveChanged`, `onFullscreenChanged` (`domains/ui.rs` + `main.rs`).
- [ ] Implement phần còn lại của `UiWindowApi`: `requestClose`, `onWindowCloseRequested`, `confirmWindowClose`, `cancelWindowClose`, `notifyWindowRevealed`, `getZoomLevel`, `setZoomLevel`.
- [ ] Xử lý đặc thù macOS: `syncTrafficLights`, `setWindowMaterialSuppressed` (vibrancy/translucency), `appIcon` dock icon.

### D1.2 — Clipboard đa định dạng & native edit actions (ĐANG LÀM)

- [x] Đã port clipboard text đa nền tảng (`native/orca-tauri/src/os_clipboard.rs`): `readClipboardText`, `writeClipboardText`, `writeTerminalClipboardText` (macOS `pbpaste`/`pbcopy`, Windows PowerShell UTF-8, Linux `wl-paste`/`xclip`/`xsel`).
- [ ] Port 15 method clipboard còn lại trong `UiWindowApi`: `readClipboardLinkHtml`, `readSelectionClipboardText` (tái sử dụng `native/wayland-clipboard`), `writeSecretClipboardText` (concealed + auto-clear), `writeSelectionClipboardText`, `clipboardHasImage`, `readClipboardImageThumbnail`, `saveClipboardImageAsTempFile`, `writeClipboardImage`, `readClipboardFilePaths`, `writeClipboardFile`, `savePastedTextAsFile`, `restoreNativeChatPastes`.
- [ ] Port `performNativePaste`, `performNativeSelectionAction`, context menu (`popupMenu`, `setRichMarkdownContextMenuTarget`, `markPlainTextContextMenuTarget`, `onRichMarkdownContextCommand`).

### D1.3 — Native menu, tray, keyboard layout & command events (TODO)

- [ ] Xây dựng App Menu & Tray đa nền tảng (tái sử dụng `native/macos-menu-dead-key` cho dead-key trên macOS).
- [ ] Chuyển luồng focus & shortcut capture (`setMarkdownEditorFocused`, `setTerminalInputFocused`, `setFloatingFocus`, `setShortcutRecorderFocused`, `getKeyboardInputSourceId`, `getMacCapturedDigitRowChords`, `getKeyboardLayoutSnapshot`, `onKeyboardLayoutChanged` — tái sử dụng `native/keyboard-layout-macos`).
- [ ] Nối toàn bộ command/menu events trong `UiCommandEventApi` (chuyển sang event bus chuẩn thay vì hàng chục channel rời rạc nếu giữ nguyên contract `PreloadApi['ui']`).

### D1.4 — Dialog, OS shell, deep links, protocol & power monitor (ĐANG LÀM)

- [ ] File/folder dialogs (`pickFloatingMarkdownDocument`, `pickFloatingWorkspaceDirectory`, `shell.pick*`, `pet.import*`, `appIcon.importCustom`) với path allowlist chặt.
- [x] Mở URL/file/reveal folder cơ bản (`native/orca-tauri/src/os_shell.rs`): `keybindings.openFile`/`revealFile` (đóng trọn `keybindings` 7/7), `shell.openUrl` (allowlist `http`/`https` + unit test chống injection), `shell.openInFileManager`, `shell.openPath`, `shell.pathExists`, `shell.pathsExist`.
- [ ] Port phần còn lại của `shell` (`openInExternalEditor`, `openFilePath`, `openFileUri`, `openForwardedUrl`, 6 `pick*` dialogs) và `starNag.openWeb`.
- [ ] Custom protocol handler & deep links (`orca://`, `onOpenSkillShare`, `onOpenPluginInstallLink`, `onOpenMarkdownFiles`, `onBotLinkPending`) + single-instance forwarding.
- [ ] Power monitor & awake: `onSystemResumed` (`ui`) và `agentAwake` (ngăn sleep khi agent chạy).

### D1.5 — OS notifications & desktop permissions (TCC / Accessibility) (TODO)

- [ ] Port `notifications` (9 members): tái sử dụng `native/notification-status-macos` và `native/windows-notifications` (và freedesktop/D-Bus trên Linux).
- [ ] Port `macosTccPrompts` (5), `developerPermissions` (4), `computerUsePermissions` (3): tái sử dụng `native/computer-use-{macos,linux,windows}` và FFI macOS TCC (phần không có trên Windows/Linux trả trạng thái rõ ràng theo platform guard).
- [ ] Port `cli` (6 — tái sử dụng `native/windows-cli-launcher`), `orcaUninstall` (3), `preflight` (7) và `app` (`relaunch`, `restart`, `quit`, `reload`, `getWindowsAdministratorStatus`, `restartAsAdministrator` — tái sử dụng `native/windows-security` / `native/windows-registry`).

## Hoàn tất khi

- [ ] Toàn bộ luồng window/menu/clipboard/dialog/deep-link/notifications đạt parity trên macOS, Windows, Linux (ngoại lệ nền tảng được ghi rõ).
- [ ] Đóng trọn các namespace `ui`, `app`, `keybindings`, `notifications`, `dashboard`, `appIcon`, `macosTccPrompts`, `developerPermissions`, `computerUsePermissions`, `agentAwake`, `cli`, `orcaUninstall`.
- [ ] Lỗi thiếu quyền (TCC denied, thiếu clipboard backend) trả mã lỗi có cấu trúc và UI hiển thị thông báo rõ.
