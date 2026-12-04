# D4 — Git, SSH, remote runtime, browser, integrations & plugins (ĐANG LÀM)

Mục tiêu: chuyển các miền sản phẩm nặng nhất — Source Control (Git/Worktrees), Remote/SSH/`orcad`, Embedded Browser, Plugin host, và toàn bộ tích hợp bên thứ ba (GitHub/GitLab/Bitbucket/Jira/Linear/Agent providers) — ra khỏi Electron main.

**Phụ thuộc:** B1.3, C1.3 (cancellation/error boundary), D2 (process/PTY), D3 (fs & keychain).

## Danh sách task chi tiết

### D4.1 — Git, repos, projects & worktrees (117 members) (ĐANG LÀM)

- [x] Đã hoàn tất catalog (`repos` **22/22 DONE**, `projects` **7/7 DONE**, `projectGroups` **11/11 DONE**, `folderWorkspaces` **5/5 DONE**), và có `worktrees` (**3/37**) + lõi `git` (**19/51**) kèm round-trip test trên repo Git thật.
- [ ] Port phần còn lại của `worktrees` (34/37) và `git` (32/51):
  - Chạy `git` CLI qua Rust async process pool (không chặn Tauri main thread), có `cancel`/timeout và tái sử dụng shared types/parsers ở `src/shared/git/` và `src/shared/worktrees/`.
  - Giữ parity cho worktree sleep/resume, lineage, auto-rename branch, sparse checkout presets, và refresh events không gây churn (`bench:worktree-refresh-churn`).
  - Xác nhận golden journeys: `golden-file-open-edit-save`, `golden-source-control-commit`, `golden-source-control-open-diff`.

### D4.2 — SSH, remote runtime (`orcad`) & mobile pairing (107 members) (TODO)

- [x] Đã migrate `plainSsh?` (**6/6 DONE**), `legacyRelayBridge?` (**11/11 DONE**), và `mobile` (**15/15 DONE**: `listNetworkInterfaces`, devices/grants SQLite store, Windows firewall probe/guard, events).
- [ ] Port `runtime` (22) & `runtimeEnvironments` (24): giao tiếp RPC/WebSocket tới `orcad` daemon (tận dụng daemon đã viết sẵn, giữ port forwards, host catalog, pairing verification).
- [ ] Port `ssh` (29): thay `ssh2` (Node) bằng Rust (`russh` hoặc OpenSSH ControlMaster/mux wrapper) — hỗ trợ key auth, agent forwarding, proxy jump, remote file read/write.

### D4.3 — ADR & tái kiến trúc Embedded Browser + Extensions (ĐANG LÀM — đã viết nháp ADR 0005)

- [x] **Viết nháp [ADR 0005 — Embedded Browser trên Tauri](ADR-0005-embedded-browser.md) (chờ duyệt):** đề xuất kiến trúc 2 tầng (Tauri v2 multi-webview cho core browsing/localhost + CDP/Chromium ngoài tùy chọn, tách Chrome Extensions ra ngoài phạm vi parity v1).
- [ ] Duyệt ADR 0005, implement `browser` (~130+ methods) theo quyết định đã chốt và loại bỏ 6 preload phụ Electron (`src/preload/browser-*.ts`); đã migrate `linkPreview` (**1/1 DONE**).

### D4.4 — ADR & tái kiến trúc Plugin Host (`plugins` 49 members) (ĐANG LÀM — đã viết nháp ADR 0006)

- [x] **Viết nháp [ADR 0006 — Plugin Host trên Tauri](ADR-0006-plugin-host.md) (chờ duyệt):** đề xuất cô lập plugin frame bằng custom scheme `orca-plugin://<plugin-id>/...` deny-by-default trong capability + `MessageChannel` / origin check.
- [ ] Duyệt ADR 0006 và port `plugins` (49 members) với permission model least-privilege (plugin không bao giờ gọi thẳng `host_call` của app).

### D4.5 — Integrations bên ngoài & tài khoản/usage agent (ĐANG LÀM — HTTP/GraphQL integrations đã xong)

- [x] **Code review & work items (DONE — `reqwest` Rust + keychain D3):** `gh` (**61/61**), `gl` (**28/28**), `linear` (**25/25**), `jira` (**28/28**) — REST/GraphQL + OAuth/`gh` CLI, kèm `bitbucket` (**3/3**), `hostedReview` (**4/4**), `googleSetup` (**5/5**), `slackHandOff` (**1/1**). Domain files: `native/orca-tauri/src/domains/{gh,gl,linear,jira}.rs`.
- [ ] Còn lại của integrations: chỉ `browser`/`plugins` (ADR 0005/0006) và `ssh`/`runtime`/`runtimeEnvironments` ở D4.2/D4.3/D4.4.
- [x] **Agent accounts (DONE):** `codexAccounts` (**12/12**), `claudeAccounts` (**10/10**), `codexConfigSync` (**1/1**).
- [x] **Usage analytics & rate limits (DONE):** `claudeUsage` (**9/9**), `codexUsage` (**9/9**), `openCodeUsage` (**9/9**), `museUsage` (**9/9**), `rateLimits` (**11/11**).
- [x] Đã migrate toàn bộ 5 top-level `telemetry*` functions (`telemetryTrack`, `telemetrySetOptIn`, `telemetryGetConsentState`, `telemetryAssignBrowserExtensionsBanner`, `telemetryAcknowledgeBanner` — `domains/telemetry.rs`), `starNag` (**12/12 DONE**), `memory` (**5/5 DONE**), `botChanges` (**1/1 DONE**), `backgroundWorker?` (**4/4 DONE**), `feedback` (**1/1 DONE**), `crashReports` (**9/9 DONE**), `diagnostics` (**6/6 DONE**), `bitbucket` (**3/3 DONE**), `hostedReview` (**4/4 DONE**), `googleSetup` (**5/5 DONE**), `slackHandOff` (**1/1 DONE**), `avatarGeneration` (**3/3 DONE**).
- [x] **Skills, chat, speech, notebook (DONE):** `skills` (**28/28**), `speech` (**24/24** — keychain creds, model catalog/states, dictation audio buffer & events), `nativeChat` (**4/4**), `notebook` (**9/9** — Python venv/Jupyter kernel via `kernel-bridge.py`).

## Hoàn tất khi

- [ ] ADR 0005 (`browser`) và ADR 0006 (`plugins`) được duyệt trước khi triển khai.
- [ ] Các luồng lõi (Git/worktrees, SSH/remote `orcad`, Browser theo ADR, GitHub/Linear/Jira, Agent accounts/skills) chạy end-to-end trên macOS, Windows, Linux.
- [ ] Các luồng lỗi mạng (timeout, 401/403, rate limit, offline) có test rõ ràng và không rò rỉ credential.
