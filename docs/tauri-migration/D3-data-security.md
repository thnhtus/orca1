# D3 — Dữ liệu, storage, secrets & filesystem (ĐANG LÀM)

Mục tiêu: làm chủ hoàn toàn tầng lưu trữ SQLite, file hệ thống (file watch, code search, drag/drop), profile management và secrets/keychain trong Rust, bảo toàn 100% dữ liệu người dùng khi chuyển từ Electron.

**Phụ thuộc:** B1.3 (logging không leak secrets), C1.3 (path/input validation).
**Namespaces thuộc đợt này:** `fs` (**42/42 DONE**), `session` (10/10 DONE), `orcaProfiles` (21/21\* DONE), `aiVault` (15/15 DONE), `workspaceCleanup` (9/9 DONE), `workspaceSpace` (18/18 DONE), `folderWorkspaces` (5/5 DONE), `workspacePorts` (4/4 DONE), `localhostWorktreeLabels` (1/1 DONE), `projectGroups` (11/11 DONE), `settings` (10/10 DONE), `export` (1/1 DONE), `browserPasswords` (18/18\* DONE), `opencodeGoCredentials` (3/3 DONE), `minimaxCredentials` (5/5 DONE), `zcodePlanCredentials` (3/3 DONE), `grokAccounts` (1/1 DONE), `cursorAccounts` (1/1 DONE), `bitbucket` (3/3 DONE).

## Danh sách task chi tiết

### D3.1 — Kiến trúc SQLite & profile-state concurrency (ĐANG LÀM)

Kế hoạch chi tiết 4 bước: [D3.1-connection-pool-plan.md](D3.1-connection-pool-plan.md).

> Ghi chú 2026-12-13: baseline đã có WAL + busy_timeout (5s) tại storage.rs. Connection pool/writer serialized + journal-file-lock tích hợp hoãn cho phase sau (rủi ro cao, cần refactor storage 1245 dòng).

- [ ] Nâng cấp `native/orca-tauri/src/storage.rs` từ kiểu mở/đóng từng lệnh sang connection pool/writer serialized (`WAL` mode, `busy_timeout`, fsync bền vững tương đương `golden-posix-profile-index-fsync`) + tích hợp `native/journal-file-lock` để tránh đụng lock giữa tiến trình. (Đã sửa fallback `USERPROFILE` trên Windows cho `keybindings_path`.)
- [x] Đã migrate `session` (**10/10 DONE**: thêm `patchEntries` & `applyDesktopRelays`), `settings` (**10/10 DONE**), `folderWorkspaces` (5/5), `projectGroups` (**11/11 DONE**), và `orcaProfiles` (**21/21 DONE**: thêm `transferProject` SQLite giữa các profile, `signInProgress`/`cancelSignIn`, `signOutCurrent`, `openCloudConsole`, cloud/org contracts).

### D3.2 — Secrets, keychain & migration từ Electron `safeStorage` (ĐANG LÀM → baseline OK)

- [x] Tạo tầng OS credential store đa nền tảng (`native/orca-tauri/src/os_keychain.rs`): macOS Keychain qua `/usr/bin/security -i` (hex qua stdin, không lộ secret trên `argv`), Linux `secret-tool`, Windows DPAPI, kèm `read_secret` và `secret_protection` (`sealed`/`plaintext`).
- [x] Port 5 credential/account namespaces: `opencodeGoCredentials` (3/3), `zcodePlanCredentials` (3/3), `minimaxCredentials` (5/5), `grokAccounts` (1/1), `cursorAccounts` (1/1).
- [x] `orcaProfiles` cloud session `electron-safe-storage-v1`: host Tauri chủ động trả `sealed` + thông điệp đăng nhập lại (storage.rs `read_cloud_session`), không giải mã chéo khóa Electron — đúng chính sách `reconnect-required`; migration.rs phát hiện format và E2 có test. (2026-12-13)
- [x] `browserPasswords`: không giải mã trực tiếp Chromium SafeStorage; luồng import CSV là đường chính, direct import trả thông báo rõ ràng (`browser_passwords.rs`). (2026-12-13)
- [ ] `plugin-secrets-store.ts` (`secrets.json.enc`, `electron-safe-storage-v1`) là host-api nội bộ cho plugin worker, chưa có Rust equivalent; port khi triển khai plugin host theo ADR 0006 (D4.3), không phải IPC surface renderer.
- [ ] Audit chuyển macOS sang `security-framework` FFI thay vì spawn `/usr/bin/security` (hiện CLI stdin an toàn, ưu tiên sau khi parity).
- [x] Port `browserPasswords` (**18/18 DONE**: metadata theo profile trong `profile-state.db`, secret chỉ lưu trong OS keychain `os_keychain.rs`, CSV RFC-4180 import & unit test origin/scheme guard).
- [x] Audit log & error path: redact token/password/cookie trong `host_log` + panic hook (2026-12-13, commit 14e5460225); IPC error từ keychain không đính kèm secret (chỉ spawn/IO error).

### D3.3 — Filesystem (`fs` 42/42 DONE), file watch & code search (DONE)

- [x] **Đọc/ghi/liệt kê/tìm kiếm/save/import có sandbox (`native/orca-tauri/src/domains/fs.rs` + `storage::allowed_local_fs_roots`):** `readDir`, `readFile`, `readFileChunk` (base64 chunked read), `writeFile` (`diskPrecondition`), `writeFileBytes` (SHA-256 precondition + atomic temp/rename), `createFile`, `createDir`, `rename`, `copy`, `deletePath`, `stat`, `pathExists`, `pathsExist`, `listFiles`, `listMarkdownDocuments`, `findSymlinkBelowRoot`, `readLocalLogTail`, `startLocalLogTail`, `stopLocalLogTail`, `onLocalLogTailChanged` (`host:fs:localLogTailChanged`), `saveDownloadedFile`, `startDownloadedFile`, `appendDownloadedFileChunk`, `finishDownloadedFile`, `cancelDownloadedFile`, `prepareDroppedPaths`, `importExternalPaths` (bỏ qua symlink + collision rename), `resolveDroppedPathsForAgent`, `cancelListFiles`, `cancelSearch`, `search` (`rg --json` với fallback Rust thuần hỗ trợ `caseSensitive`/`wholeWord`/`includePattern`/`excludePattern`) + Rust unit tests.
- [x] **Preview / watch / remote upload còn lại (42/42 DONE):** `getPathForFile`, `readPreviewRange`, `grantRuntimeFilePreview`, `downloadFile`, `downloadFolder`, watcher nền (`watchWorktree`/`unwatchWorktree`/`onFsChanged`), `stageExternalPathsForRuntimeUpload`, `uploadExternalFileToRuntime` (TOCTOU fence + remote transport boundary), `uploadPathsToAgentSessionAttachments` + 3 unit tests mới.
- [x] Đã migrate nhóm workspace utility & disk cleanup: `workspaceCleanup` (**9/9 DONE**), `workspacePorts` (**4/4 DONE**), `localhostWorktreeLabels` (**1/1 DONE**), và `export` (**1/1 DONE**: `htmlToPdf`).
- [x] Port `workspaceSpace` (**18/18 DONE**: disk scan có hủy `analyze`/`cancel`/`onProgress` + đồng bộ cửa sổ).

### D3.4 — `aiVault` & foreign SQLite readers (ĐANG LÀM)

> Ghi chú 2026-12-13: `aiVault` DONE. Foreign sqlite readers (cursor/opencode) hoãn — cần port read-only immutable copy, scope nhỏ, phase sau.

- [x] Port `aiVault` (**15/15 DONE**: `domains/ai_vault.rs` quét JSONL đa agent, tìm kiếm, `cancelListSessions`, `resolveSessionTitles`, `prepareSessionResume`/`Handoff`, `listSubagentSessions`, `getFirstUserPrompt`, `deleteSession` giới hạn root + security unit tests, `onWindowFocused`, `getScanProgress`/`onScanProgress`).
- [x] `cursorProfile` reader đã có Rust tương đương (`cursor_accounts::read_desktop_profile`, read-only, busy_timeout 250ms, blob/text handling) — 2026-12-13. `openCodeBinderSessions`/`openCodePromptFailure` là worker nội bộ cho AI-vault/opencode binder, không phải IPC surface renderer; giữ nguyên TS cho tới khi port AI-vault opencode scanner (phase sau), không cần port vội.

## Hoàn tất khi

- [ ] Dữ liệu `profile-state.db`, `orca-profile-index.json`, workspaces và cache đọc/ghi toàn vẹn, không mất dữ liệu hay corrupt khi crash giữa chừng.
- [ ] Secrets được lưu trong OS keychain/DPAPI, có audit không rò rỉ trong log/IPC.
- [ ] `fs` (42), `session` (10), `aiVault` (15), `orcaProfiles` (local + keychain) và các credential namespace có test round-trip + security test path traversal pass trên cả 3 OS.
