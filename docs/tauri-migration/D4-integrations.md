# D4 — Git, SSH, remote runtime, browser, integrations & plugins (ĐANG LÀM)

Mục tiêu: chuyển các miền sản phẩm nặng nhất — Source Control (Git/Worktrees), Remote/SSH/`orcad`, Embedded Browser, Plugin host, và toàn bộ tích hợp bên thứ ba (GitHub/GitLab/Bitbucket/Jira/Linear/Agent providers) — ra khỏi Electron main.

**Phụ thuộc:** B1.3, C1.3 (cancellation/error boundary), D2 (process/PTY), D3 (fs & keychain).

## Danh sách task chi tiết

### D4.1 — Git, repos, projects & worktrees (117 members) (ĐANG LÀM)

- [x] Đã migrate catalog read-only (`repos.list` + `onChanged`, `projectGroups.list`, `folderWorkspaces.list`), `worktrees` (**3/37**: `listDetected` qua `git worktree list --porcelain`, `listLineage`, `listRetiredNames`) và lõi `git` (**19/51**: `status`, `diff`, `stage`, `unstage`, `bulkStage`, `bulkUnstage`, `discard`, `commit`, `abortMerge`, `abortRebase`, `conflictOperation`, `checkIgnored`, `fetch`, `push`, `pull`, `createBranch`, `refs`, `history`, `blame`) kèm round-trip test trên repo Git thật.
- [ ] Port phần còn lại của `repos` (20/22), `projects` (7), `worktrees` (34/37), `git` (32/51):
  - Chạy `git` CLI qua Rust async process pool (không chặn Tauri main thread), có `cancel`/timeout và tái sử dụng shared types/parsers ở `src/shared/git/` và `src/shared/worktrees/`.
  - Giữ parity cho worktree sleep/resume, lineage, auto-rename branch, sparse checkout presets, và refresh events không gây churn (`bench:worktree-refresh-churn`).
  - Xác nhận golden journeys: `golden-file-open-edit-save`, `golden-source-control-commit`, `golden-source-control-open-diff`.

### D4.2 — SSH, remote runtime (`orcad`) & mobile pairing (107 members) (TODO)

- [ ] Đánh giá và loại bỏ sớm phần legacy: kiểm tra `legacyRelayBridge?` (11 — ghi chú `revisit 2027-01-15`) và `plainSsh?` (6) để quyết định **bỏ hẳn** thay vì port.
- [ ] Port `runtime` (22) & `runtimeEnvironments` (24): giao tiếp RPC/WebSocket tới `orcad` daemon (tận dụng daemon đã viết sẵn, giữ port forwards, host catalog, pairing verification).
- [ ] Port `ssh` (29): thay `ssh2` (Node) bằng Rust (`russh` hoặc OpenSSH ControlMaster/mux wrapper) — hỗ trợ key auth, agent forwarding, proxy jump, remote file read/write.
- [ ] Port `mobile` (15): LAN/relay server, pairing QR và đồng bộ sự kiện từ mobile (`onOpenFileFromMobile`, `onOpenDiffFromMobile`).

### D4.3 — ADR & tái kiến trúc Embedded Browser + Extensions (TODO — blocker lớn nhất)

- [ ] **Viết `ADR 0005 — Embedded Browser trên Tauri` trước khi code:**
  - `browser` có **~130+ method** (74 trong `BrowserApi` + 7 sub-API cookies/audio/presence/discard/extensions) và **6 preload phụ** (`src/preload/browser-*.ts`), phụ thuộc trực tiếp vào Electron `WebContentsView`, `session.fromPartition`, Chromium DevTools & Chrome Extensions.
  - So sánh và chốt 1 trong 3 hướng:
    1. Multi-webview của Tauri v2 (`WebviewBuilder` nhúng vào window) — gọn nhẹ, nhưng không có Chrome Extensions chuẩn Chromium.
    2. Sidecar Chromium / CDP-managed browser cho tính năng browser nâng cao + Tauri webview cho preview nhẹ.
    3. Phân tầng tính năng (giữ core browsing/cookies/auth/agent-cursor trên Tauri multi-webview; đánh giá cắt hoặc tách Chrome extensions).
- [ ] Implement `browser` + `linkPreview` (1) theo ADR đã duyệt và loại bỏ 6 preload phụ Electron.

### D4.4 — ADR & tái kiến trúc Plugin Host (`plugins` 49 members) (TODO — blocker)

- [ ] **Viết `ADR 0006 — Plugin Host trên Tauri`:** thay `src/preload/plugin-frame-guest.ts` và cơ chế sandbox Electron bằng iframe/child webview cô lập CSP + declarative runtime (`generate:plugin-declarative-runtime`).
- [ ] Port `plugins` (49 members) với permission model least-privilege (plugin không bao giờ gọi thẳng `host_call` của app).

### D4.5 — Integrations bên ngoài & tài khoản/usage agent (TODO)

- [ ] **Code review & work items (HTTP/GraphQL — dùng `reqwest` Rust hoặc shared client + keychain D3):**
  - `gh` (61), `gl` (28), `bitbucket` (3), `hostedReview` (4), `linear` (25), `jira` (28), `googleSetup` (5), `slackHandOff` (1).
- [ ] **Agent accounts, usage analytics & rate limits:**
  - `codexAccounts` (12), `claudeAccounts` (10), `codexConfigSync` (1).
  - `claudeUsage` (9), `codexUsage` (9), `openCodeUsage` (9), `museUsage` (9), `rateLimits` (11) — đọc log cục bộ + tính tổng hợp (tách pure aggregator ra `src/shared/`).
- [ ] **Skills, chat, speech, notebook & diagnostics:**
  - `skills` (28), `nativeChat` (4), `notebook` (9 — Python venv/Jupyter kernel), `speech` (24 — audio capture/dictation), `avatarGeneration` (3), `diagnostics` (6), `crashReports` (9), `feedback` (1), `telemetry*` (5 fn), `starNag` (12), `backgroundWorker?` (4).

## Hoàn tất khi

- [ ] ADR 0005 (`browser`) và ADR 0006 (`plugins`) được duyệt trước khi triển khai.
- [ ] Các luồng lõi (Git/worktrees, SSH/remote `orcad`, Browser theo ADR, GitHub/Linear/Jira, Agent accounts/skills) chạy end-to-end trên macOS, Windows, Linux.
- [ ] Các luồng lỗi mạng (timeout, 401/403, rate limit, offline) có test rõ ràng và không rò rỉ credential.
