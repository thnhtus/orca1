# D1 — OS shell, window, menu, tray, clipboard & permissions (TODO — 0%)

Mục tiêu: chuyển toàn bộ năng lực hệ điều hành và quản lý cửa sổ từ Electron (`BrowserWindow`, `Menu`, `Tray`, `clipboard`, `dialog`, `shell`, `Notification`, `globalShortcut`, `powerMonitor`, `screen`, `protocol`) sang Tauri + Rust native.

**Phụ thuộc:** B1.3 (lifecycle/logging), C1.3 (error/validation boundary).
**Namespaces thuộc đợt này:** `ui` (phần window/clipboard/commands: 142/147 còn lại), `app` (29/31 còn lại), `keybindings` (`openFile`/`revealFile`), `dashboard` (11), `workspaceSpace` (popout window sync), `notifications` (9), `appIcon` (3), `docPreview` (5), `preflight` (7), `cli` (6), `orcaUninstall` (3), `macosTccPrompts` (5), `developerPermissions` (4), `computerUsePermissions` (3), `agentAwake` (2).

## Danh sách task chi tiết

### D1.1 — Multi-window, state/focus & popout windows (TODO)

- [ ] Quản lý window labels tập trung trong Rust (`main`, popout `dashboard`, popout `workspaceSpace`, preview windows); khôi phục kích thước/vị trí/DPI đa màn hình.
- [ ] Implement nhóm `UiWindowApi`: `minimize`, `maximize`, `isMaximized`, `onMaximizeChanged`, `onFullscreenChanged`, `isWindowActive`, `onWindowActiveChanged`, `requestClose`, `onWindowCloseRequested`, `confirmWindowClose`, `cancelWindowClose`, `notifyWindowRevealed`, `getZoomLevel`, `setZoomLevel`.
- [ ] Xử lý đặc thù macOS: `syncTrafficLights`, `setWindowMaterialSuppressed` (vibrancy/translucency), `appIcon` dock icon.

### D1.2 — Clipboard đa định dạng & native edit actions (TODO)

- [ ] Port 18 method clipboard trong `UiWindowApi`: `readClipboardText`, `readClipboardLinkHtml`, `readSelectionClipboardText` (Linux primary selection — tái sử dụng `native/wayland-clipboard`), `writeClipboardText`, `writeTerminalClipboardText`, `writeSecretClipboardText` (đánh dấu concealed trên macOS/Windows), `writeSelectionClipboardText`, `clipboardHasImage`, `readClipboardImageThumbnail`, `saveClipboardImageAsTempFile`, `writeClipboardImage`, `readClipboardFilePaths`, `writeClipboardFile`, `savePastedTextAsFile`, `restoreNativeChatPastes`.
- [ ] Port `performNativePaste`, `performNativeSelectionAction`, context menu (`popupMenu`, `setRichMarkdownContextMenuTarget`, `markPlainTextContextMenuTarget`, `onRichMarkdownContextCommand`).

### D1.3 — Native menu, tray, keyboard layout & command events (TODO)

- [ ] Xây dựng App Menu & Tray đa nền tảng (tái sử dụng `native/macos-menu-dead-key` cho dead-key trên macOS).
- [ ] Chuyển luồng focus & shortcut capture (`setMarkdownEditorFocused`, `setTerminalInputFocused`, `setFloatingFocus`, `setShortcutRecorderFocused`, `getKeyboardInputSourceId`, `getMacCapturedDigitRowChords`, `getKeyboardLayoutSnapshot`, `onKeyboardLayoutChanged` — tái sử dụng `native/keyboard-layout-macos`).
- [ ] Nối toàn bộ command/menu events trong `UiCommandEventApi` (chuyển sang event bus chuẩn thay vì hàng chục channel rời rạc nếu giữ nguyên contract `PreloadApi['ui']`).

### D1.4 — Dialog, OS shell, deep links, protocol & power monitor (TODO)

- [ ] File/folder dialogs (`pickFloatingMarkdownDocument`, `pickFloatingWorkspaceDirectory`, `fs` picker) với path allowlist chặt (không mở `fs` toàn hệ thống cho renderer).
- [ ] Mở file/URL/reveal folder (`shell.openExternal`, `keybindings.openFile`, `keybindings.revealFile`, `starNag.openWeb`) — kiểm tra scheme allowlist (`http`, `https`, `mailto`) tránh command injection.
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
