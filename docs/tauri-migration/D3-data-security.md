# D3 — Dữ liệu, storage, secrets & filesystem (TODO — 0%)

Mục tiêu: làm chủ hoàn toàn tầng lưu trữ SQLite, file hệ thống (file watch, code search, drag/drop), profile management và secrets/keychain trong Rust, bảo toàn 100% dữ liệu người dùng khi chuyển từ Electron.

**Phụ thuộc:** B1.3 (logging không leak secrets), C1.3 (path/input validation).
**Namespaces thuộc đợt này:** `fs` (42), `session` (10), `orcaProfiles` (phần local CRUD + keychain: 19/21 còn lại), `aiVault` (15), `workspaceCleanup` (9), `workspaceSpace` (disk scan), `folderWorkspaces` (5), `workspacePorts` (4), `localhostWorktreeLabels` (1), `projectGroups` (11), `settings` (write/import), `export` (1), `browserPasswords` (18), `opencodeGoCredentials` (3), `minimaxCredentials` (5), `zcodePlanCredentials` (3), `grokAccounts` (1), `cursorAccounts` (1).

## Danh sách task chi tiết

### D3.1 — Kiến trúc SQLite & profile-state concurrency (TODO)

- [ ] Nâng cấp `native/orca-tauri/src/storage.rs` từ kiểu mở/đóng từng lệnh sang connection pool/writer serialized (`WAL` mode, `busy_timeout`, fsync bền vững tương đương `golden-posix-profile-index-fsync`) + tích hợp `native/journal-file-lock` để tránh đụng lock giữa tiến trình.
- [ ] Hoàn thiện toàn bộ write-path cho `profile-state.db`: `settings.set`, `projectGroups`, `folderWorkspaces`, `session` (10 members: `get`, `listHostIds`, `set`, `patch`, `patchEntries`, `applyDesktopRelays`, `closeTerminalSurface`, `flush`, `readTerminalScrollback`).
- [ ] Port `orcaProfiles` local CRUD: `createLocal`, `switchProfile`, `transferProject`, `findProjectProfiles` và lưu `orca-profile-index.json` atomic + `.bak` fallback.

### D3.2 — Secrets, keychain & migration từ Electron `safeStorage` (TODO — rủi ro cao)

- [ ] Viết ADR/thiết kế tầng secret storage Rust đa nền tảng:
  - macOS: Keychain Services (`security-framework` / `keyring`)
  - Windows: DPAPI / Credential Manager (`windows` crate / `native/windows-security`)
  - Linux: Secret Service D-Bus (`oo7` / `keyring`) + fallback có cảnh báo rõ.
- [ ] Xử lý tương thích dữ liệu đã mã hóa bằng Electron `safeStorage` (`electron-safe-storage-v1`) cho `orcaProfiles` và `browserPasswords`:
  - Kiểm chứng xem Tauri có đọc được key keychain Electron (cùng macOS Keychain access group / Windows DPAPI current-user) hay phải có bước giải mã + re-encrypt / `reconnect-required` trong E2.
- [ ] Port các credential namespaces: `opencodeGoCredentials` (3), `minimaxCredentials` (5), `zcodePlanCredentials` (3), `grokAccounts` (1), `cursorAccounts` (1), `browserPasswords` (18).
- [ ] Audit log & error path: tuyệt đối không in token/password/cookie trong log, panic message hay IPC error.

### D3.3 — Filesystem (`fs` 42 members), file watch & code search (TODO)

- [ ] Chia nhỏ `fs` (42 members) thành 4 nhóm command có kiểm tra path boundary (chống path traversal / symlink escape):
  1. **Đọc/ghi/liệt kê:** `readDir`, `readFileChunk`, đọc/ghi có precondition (`FileWriteDiskPrecondition`, `FileBytesWritePrecondition`), `PathExistenceResult`, `LocalFileAccess`.
  2. **File watch & log tail:** dùng crate `notify` (có debounce/ignore chuẩn như `.git`/`node_modules`) cho `watchWorktree` và `LocalLogTailWatch`.
  3. **Code search:** tích hợp `ignore` / `grep-searcher` (cùng lõi ripgrep bằng Rust thuần, không phải spawn tiến trình mỗi lần tìm).
  4. **Drag/drop & staging upload:** `prepareDroppedPaths`, `resolveDroppedPaths`, `AgentSessionAttachmentPathUpload`, `RuntimeUploadFileStreamRequest`.
- [ ] Port `export` (HTML → PDF) và nhóm workspace disk scan (`workspaceCleanup` 9, `workspaceSpace` scan, `workspacePorts` 4, `localhostWorktreeLabels` 1).

### D3.4 — `aiVault` & foreign SQLite readers (TODO)

- [ ] Port `aiVault` (15 members: lưu trữ + tìm kiếm chỉ mục cục bộ) sang `rusqlite` / FTS5.
- [ ] Port các reader trong `src/main/foreign-sqlite-readers/` (nếu còn dùng cho import lịch sử/cấu hình từ công cụ ngoài) ở chế độ read-only + immutable copy khi file đang bị app khác khóa.

## Hoàn tất khi

- [ ] Dữ liệu `profile-state.db`, `orca-profile-index.json`, workspaces và cache đọc/ghi toàn vẹn, không mất dữ liệu hay corrupt khi crash giữa chừng.
- [ ] Secrets được lưu trong OS keychain/DPAPI, có audit không rò rỉ trong log/IPC.
- [ ] `fs` (42), `session` (10), `aiVault` (15), `orcaProfiles` (local + keychain) và các credential namespace có test round-trip + security test path traversal pass trên cả 3 OS.
