# D1 — OS shell, window, menu, tray, clipboard & permissions (ĐANG LÀM)

Mục tiêu: chuyển toàn bộ năng lực hệ điều hành và quản lý cửa sổ từ Electron (`BrowserWindow`, `Menu`, `Tray`, `clipboard`, `dialog`, `shell`, `Notification`, `globalShortcut`, `powerMonitor`, `screen`, `protocol`) sang Tauri + Rust native.

**Phụ thuộc:** B1.3 (lifecycle/logging), C1.3 (error/validation boundary).
**Namespaces thuộc đợt này:** `ui` (147/147 DONE), `app` (31/31 DONE), `keybindings` (7/7 DONE), `dashboard` (11/11 DONE), `workspaceSpace` (18/18 DONE), `notifications` (9/9 DONE), `appIcon` (3/3 DONE), `pet` (4/4 DONE), `docPreview` (5/5 DONE), `preflight` (7/7 DONE), `cli` (6/6 DONE), `orcaUninstall` (3/3 DONE), `macosTccPrompts` (5/5 DONE), `developerPermissions` (4/4 DONE), `computerUsePermissions` (3/3 DONE), `agentAwake` (2/2 DONE).

## Danh sách task chi tiết

### D1.1 — Multi-window, state/focus & popout windows (ĐANG LÀM)

- [x] Quản lý window labels + khôi phục bounds cho `main` và popout (`main`, `dashboardPopout` → `popout.html`, `workspaceSpacePopout` → `space.html`); bounds lưu trong profile-state domain `windowBounds`, áp lại khi mở và ghi khi `CloseRequested`/`Destroyed`. Còn: preview windows và clamp bounds theo monitor/DPI.
- [x] Popout windows thật (`native/orca-tauri/src/popout_windows.rs`): window tái sử dụng `dashboardPopout` (`popout.html`, 960×720, min 480×360) và `workspaceSpacePopout` (`space.html`, 1180×820, min 700×520), nạp qua `build.rollupOptions.input` của `config/vite.tauri.config.ts`; `dashboard.openPopout`/`getPopoutOpen` và `workspaceSpace.openWindow` mở/focus window thật; đóng window phát `host:dashboard:popoutOpenChanged` (false) / `host:workspaceSpace:windowClosed`; các route relay (`publishWindowState`, `requestWindowState`, `revealWorktree`, `requestWorktreeRefresh`, `requestIssueRefresh`, `publishWindowAnalysis`) giờ định tuyến đúng main ↔ space như Electron. Đã đồng bộ zoom popout theo main khi `ui.setZoomLevel` (2026-12-13).
- [x] Đã implement nhóm cửa sổ cơ bản trên `main`: `minimize`, `maximize`, `isMaximized`, `isWindowActive`, `onMaximizeChanged`, `onWindowActiveChanged`, `onFullscreenChanged` (`domains/ui.rs` + `main.rs`).
- [x] Implement phần còn lại của `UiWindowApi` trên `main`: `requestClose`, `onWindowCloseRequested` (`CloseRequested` interceptor trong `main.rs`), `confirmWindowClose`, `cancelWindowClose`, `notifyWindowRevealed`, `getZoomLevel`, `setZoomLevel` (clamped `[-5, 5]` → `webview.set_zoom`).
- [~] macOS đặc thù: `syncTrafficLights` đã set vị trí NSWindowButton qua AppKit (2026-12-13, commit adcc1b064a); `setWindowMaterialSuppressed` đã bật/gỡ NSVisualEffectView `under-window` qua Tauri effects trên macOS (2026-12-13); `appIcon` live Dock tile đã có: import custom set `NSApp.setApplicationIconImage`, remove restore nil, startup áp lại icon đã lưu (2026-12-13); bundle Finder metadata (`persistMacDockIcon` ghi `.app`, chỉ cho packaged/signed) còn lại, hoãn phase distribution.

### D1.2 — Clipboard đa định dạng & native edit actions (ĐANG LÀM)

- [x] Đã port clipboard text & timed secret (`native/orca-tauri/src/os_clipboard.rs` + `domains/ui.rs`): `readClipboardText`, `writeClipboardText`, `writeTerminalClipboardText`, `writeSecretClipboardText` (tự xóa sau 60s nếu clipboard không đổi).
- [x] Port 14 method clipboard còn lại trong `UiWindowApi` (`os_clipboard.rs` + `domains/ui.rs` + `<userData>/pastes` allowlist): `readClipboardLinkHtml`, `readSelectionClipboardText`, `writeSelectionClipboardText`, `clipboardHasImage`, `readClipboardImageThumbnail`, `saveClipboardImageAsTempFile`, `writeClipboardImage`, `readClipboardFilePaths`, `writeClipboardFile`, `savePastedTextAsFile`, `restoreNativeChatPastes` (kèm unit tests parser PNG/HTML/URI-list & path boundary).
- [x] Port `performNativePaste`, `performNativeSelectionAction`, focus state & `popupMenu` (`setMarkdownEditorFocused`, `setRichMarkdownContextMenuTarget`, `markPlainTextContextMenuTarget`, `onRichMarkdownContextCommand`).

### D1.3 — Native menu, tray, keyboard layout & command events (ĐANG LÀM)

- [x] Xây dựng App Menu đa nền tảng trong `native/orca-tauri/src/main.rs` (`install_app_menu` + `on_menu_event` cho Orca/File/Edit/View/Window).
- [x] System Tray (`native/orca-tauri/src/system_tray.rs`): icon template macOS + icon app cho Windows/Linux, menu `Open Orca` / `Quit` (macOS thêm `Settings`, `Check for Updates...` như Electron), Windows left-click mở app, Quit đi qua đường `quitAndStopAllSessions` để không còn PTY orphan. Thiếu `libayatana-appindicator3` trên Linux → log `ORCA_TAURI_TRAY_UNAVAILABLE` và app vẫn chạy (không crash).
- [x] Chuyển luồng focus, keyboard layout & command events: toàn bộ 147/147 members `ui` (`ui-command-events.ts` + `namespaces/ui.ts`) & `app` (`getKeyboardInputSourceId`, `getMacCapturedDigitRowChords`, `getKeyboardLayoutSnapshot`, `onKeyboardLayoutChanged`).

### D1.4 — Dialog, OS shell, deep links, protocol & power monitor (ĐANG LÀM)

- [x] File/folder dialogs đa nền tảng (`native/orca-tauri/src/os_dialogs.rs` — macOS `osascript`, Windows WinForms STA, Linux `zenity`): đóng trọn `appIcon` (**3/3 DONE**), `pet` (**4/4 DONE**), `shell` (**15/15 DONE**), và `app` (**31/31 DONE**: `pickFloatingMarkdownDocument`, `pickFloatingWorkspaceDirectory`, `getFloatingTerminalCwd`, `getFloatingMarkdownDirectory` kèm runtime fs root allowlist).
- [x] Mở URL/file/reveal folder cơ bản (`native/orca-tauri/src/os_shell.rs` + `domains/shell.rs`): `keybindings.openFile`/`revealFile` (`keybindings` 7/7), `shell.openUrl`, `shell.openInFileManager`, `shell.openPath`, `shell.openFilePath`, `shell.openFileUri` (`parse_local_file_uri` kèm unit test), `shell.pathExists`, `shell.pathsExist`, cùng `starNag.openWeb` (**12/12 DONE**).
- [x] Port trọn `shell` (**15/15 DONE**: thêm `openInExternalEditor` & `openForwardedUrl`) và `docPreview` (**5/5 DONE**).
- [x] Deep links & single-instance forwarding: argv (skill share, plugin install, `orca://bot`/connector/access-request, Open With markdown/csv/tsv) được parse trong `native/orca-tauri/src/deep_links.rs` và đẩy vào pending queue mà `ui.consumePending*` phục vụ renderer (`consumePendingMarkdownFileOpens` resolve path thành `FileDocument` theo floating workspace, trả lại batch nếu chưa resolve được); launch thứ hai chuyển argv qua loopback (`orca-tauri.instance`) tới instance đang giữ lock thay vì mở cửa sổ mới. Đăng ký `orca://` với OS nằm ở E1 (Info.plist / NSIS / .desktop).
- [x] Power monitor & awake status: `agentAwake` (**2/2 DONE**: `getStatus`, `onChanged`); `onSystemResumed` (`ui`) qua `native/orca-tauri/src/power_monitor.rs` (drift detector có unit test, emit `host:ui:systemResumed`); OS power-save assertion còn mở.

### D1.5 — OS notifications & desktop permissions (TCC / Accessibility) (ĐANG LÀM)

- [x] Port `notifications` (**9/9 DONE**): `getDesktopAwayState`, `dispatch` (`osascript`/`notify-send`/PS), `acknowledgeAttention`, `dismiss`, `settleStructuredPrompts`, `openSystemSettings`, `getPermissionStatus`, `probeDelivery`, `playSound` (`afplay`/`paplay`).
- [x] Port `macosTccPrompts` (**5/5 DONE**), `developerPermissions` (**4/4 DONE**), `computerUsePermissions` (**3/3 DONE**).
- [x] Port `dashboard` (**11/11 DONE**): popout state, snapshot cache/replay & `host:dashboard:*` events.
- [x] Port `preflight` (**7/7 DONE**: đóng trọn `detectRemoteAgents`, `detectRemoteWindowsTerminalCapabilities`).
- [x] Port `cli` (**6/6 DONE**), `orcaUninstall` (**3/3 DONE**), và `app` (**31/31 DONE**, gồm `getWindowsAdministratorStatus` & `restartAsAdministrator`).

## Hoàn tất khi

- [ ] Toàn bộ luồng window/menu/clipboard/dialog/deep-link/notifications đạt parity trên macOS, Windows, Linux (ngoại lệ nền tảng được ghi rõ).
- [ ] Đóng trọn các namespace `ui` (147/147 DONE), `app` (31/31 DONE), `keybindings`, `notifications`, `dashboard`, `appIcon`, `macosTccPrompts`, `developerPermissions`, `computerUsePermissions`, `agentAwake`, `cli`, `orcaUninstall`; còn popout bounds restore.
- [ ] Lỗi thiếu quyền (TCC denied, thiếu clipboard backend) trả mã lỗi có cấu trúc và UI hiển thị thông báo rõ.
