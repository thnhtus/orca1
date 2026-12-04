# D1 — OS shell, window, menu, tray, clipboard & permissions (ĐANG LÀM)

Mục tiêu: chuyển toàn bộ năng lực hệ điều hành và quản lý cửa sổ từ Electron (`BrowserWindow`, `Menu`, `Tray`, `clipboard`, `dialog`, `shell`, `Notification`, `globalShortcut`, `powerMonitor`, `screen`, `protocol`) sang Tauri + Rust native.

**Phụ thuộc:** B1.3 (lifecycle/logging), C1.3 (error/validation boundary).
**Namespaces thuộc đợt này:** `ui` (phần window/clipboard/commands: 120/147 còn lại), `app` (25/31 còn lại), `keybindings` (7/7 DONE), `dashboard` (11/11 DONE), `workspaceSpace` (18/18 DONE), `notifications` (9/9 DONE), `appIcon` (3/3 DONE), `pet` (4/4 DONE), `docPreview` (5/5 DONE), `preflight` (7/7 DONE), `cli` (6/6 DONE), `orcaUninstall` (3/3 DONE), `macosTccPrompts` (5/5 DONE), `developerPermissions` (4/4 DONE), `computerUsePermissions` (3/3 DONE), `agentAwake` (2/2 DONE).

## Danh sách task chi tiết

### D1.1 — Multi-window, state/focus & popout windows (ĐANG LÀM)

- [ ] Quản lý window labels tập trung trong Rust (`main`, popout `dashboard`, popout `workspaceSpace`, preview windows); khôi phục kích thước/vị trí/DPI đa màn hình.
- [x] Đã implement nhóm cửa sổ cơ bản trên `main`: `minimize`, `maximize`, `isMaximized`, `isWindowActive`, `onMaximizeChanged`, `onWindowActiveChanged`, `onFullscreenChanged` (`domains/ui.rs` + `main.rs`).
- [x] Implement phần còn lại của `UiWindowApi` trên `main`: `requestClose`, `onWindowCloseRequested` (`CloseRequested` interceptor trong `main.rs`), `confirmWindowClose`, `cancelWindowClose`, `notifyWindowRevealed`, `getZoomLevel`, `setZoomLevel` (clamped `[-5, 5]` → `webview.set_zoom`).
- [ ] Xử lý đặc thù macOS: `syncTrafficLights`, `setWindowMaterialSuppressed` (vibrancy/translucency), `appIcon` dock icon.

### D1.2 — Clipboard đa định dạng & native edit actions (ĐANG LÀM)

- [x] Đã port clipboard text & timed secret (`native/orca-tauri/src/os_clipboard.rs` + `domains/ui.rs`): `readClipboardText`, `writeClipboardText`, `writeTerminalClipboardText`, `writeSecretClipboardText` (tự xóa sau 60s nếu clipboard không đổi).
- [ ] Port 14 method clipboard còn lại trong `UiWindowApi`: `readClipboardLinkHtml`, `readSelectionClipboardText` (tái sử dụng `native/wayland-clipboard`), `writeSelectionClipboardText`, `clipboardHasImage`, `readClipboardImageThumbnail`, `saveClipboardImageAsTempFile`, `writeClipboardImage`, `readClipboardFilePaths`, `writeClipboardFile`, `savePastedTextAsFile`, `restoreNativeChatPastes`.
- [ ] Port `performNativePaste`, `performNativeSelectionAction`, context menu (`popupMenu`, `setRichMarkdownContextMenuTarget`, `markPlainTextContextMenuTarget`, `onRichMarkdownContextCommand`).

### D1.3 — Native menu, tray, keyboard layout & command events (TODO)

- [ ] Xây dựng App Menu & Tray đa nền tảng (tái sử dụng `native/macos-menu-dead-key` cho dead-key trên macOS).
- [ ] Chuyển luồng focus & shortcut capture (`setMarkdownEditorFocused`, `setTerminalInputFocused`, `setFloatingFocus`, `setShortcutRecorderFocused`, `getKeyboardInputSourceId`, `getMacCapturedDigitRowChords`, `getKeyboardLayoutSnapshot`, `onKeyboardLayoutChanged` — tái sử dụng `native/keyboard-layout-macos`).
- [ ] Nối toàn bộ command/menu events trong `UiCommandEventApi` (chuyển sang event bus chuẩn thay vì hàng chục channel rời rạc nếu giữ nguyên contract `PreloadApi['ui']`).

### D1.4 — Dialog, OS shell, deep links, protocol & power monitor (ĐANG LÀM)

- [x] File/folder dialogs đa nền tảng (`native/orca-tauri/src/os_dialogs.rs` — macOS `osascript`, Windows WinForms STA, Linux `zenity`): đóng trọn `appIcon` (**3/3 DONE**: `importCustom`, `readCustomPreview`, `removeCustom`), `pet` (**4/4 DONE**: `read`, `delete`, `import`, `importPetBundle`), và nối 6 pickers trong `shell` (`pickAttachment`, `pickAttachments`, `pickImage`, `pickRepoIconImage`, `pickAudio`, `pickDirectory` — **13/15**); còn `pickFloatingMarkdownDocument`, `pickFloatingWorkspaceDirectory`.
- [x] Mở URL/file/reveal folder cơ bản (`native/orca-tauri/src/os_shell.rs` + `domains/shell.rs`): `keybindings.openFile`/`revealFile` (`keybindings` 7/7), `shell.openUrl`, `shell.openInFileManager`, `shell.openPath`, `shell.openFilePath`, `shell.openFileUri` (`parse_local_file_uri` kèm unit test), `shell.pathExists`, `shell.pathsExist`, cùng `starNag.openWeb` (**12/12 DONE**).
- [x] Port trọn `shell` (**15/15 DONE**: thêm `openInExternalEditor` & `openForwardedUrl`) và `docPreview` (**5/5 DONE**).
- [ ] Custom protocol handler & deep links (`orca://`, `onOpenSkillShare`, `onOpenPluginInstallLink`, `onOpenMarkdownFiles`, `onBotLinkPending`) + single-instance forwarding.
- [x] Power monitor & awake status: `agentAwake` (**2/2 DONE**: `getStatus`, `onChanged`); còn `onSystemResumed` (`ui`) và OS power-save assertion.

### D1.5 — OS notifications & desktop permissions (TCC / Accessibility) (ĐANG LÀM)

- [x] Port `notifications` (**9/9 DONE**): `getDesktopAwayState`, `dispatch` (`osascript`/`notify-send`/PS), `acknowledgeAttention`, `dismiss`, `settleStructuredPrompts`, `openSystemSettings`, `getPermissionStatus`, `probeDelivery`, `playSound` (`afplay`/`paplay`).
- [x] Port `macosTccPrompts` (**5/5 DONE**), `developerPermissions` (**4/4 DONE**), `computerUsePermissions` (**3/3 DONE**).
- [x] Port `dashboard` (**11/11 DONE**): popout state, snapshot cache/replay & `host:dashboard:*` events.
- [x] Port `preflight` (**7/7 DONE**: đóng trọn `detectRemoteAgents`, `detectRemoteWindowsTerminalCapabilities`).
- [x] Port `cli` (**6/6 DONE**) và `orcaUninstall` (**3/3 DONE**); còn `app` (`getWindowsAdministratorStatus`, `restartAsAdministrator` — tái sử dụng `native/windows-security` / `native/windows-registry`).

## Hoàn tất khi

- [ ] Toàn bộ luồng window/menu/clipboard/dialog/deep-link/notifications đạt parity trên macOS, Windows, Linux (ngoại lệ nền tảng được ghi rõ).
- [ ] Đóng trọn các namespace `ui`, `app`, `keybindings`, `notifications`, `dashboard`, `appIcon`, `macosTccPrompts`, `developerPermissions`, `computerUsePermissions`, `agentAwake`, `cli`, `orcaUninstall`.
- [ ] Lỗi thiếu quyền (TCC denied, thiếu clipboard backend) trả mã lỗi có cấu trúc và UI hiển thị thông báo rõ.
