# D4 — Git, SSH, remote runtime, browser, integrations & plugins (ĐANG LÀM)

Mục tiêu: chuyển các miền sản phẩm nặng nhất — Source Control (Git/Worktrees), Remote/SSH/`orcad`, Embedded Browser, Plugin host, và toàn bộ tích hợp bên thứ ba (GitHub/GitLab/Bitbucket/Jira/Linear/Agent providers) — ra khỏi Electron main.

**Phụ thuộc:** B1.3, C1.3 (cancellation/error boundary), D2 (process/PTY), D3 (fs & keychain).

## Danh sách task chi tiết

### D4.1 — Git, repos, projects & worktrees (117 members) (ĐANG LÀM)

- [x] Đã hoàn tất catalog (`repos` **22/22 DONE**, `projects` **7/7 DONE**, `projectGroups` **11/11 DONE**, `folderWorkspaces` **5/5 DONE**), **`worktrees` (37/37 DONE)** (đã đóng `adoptProvisionedRoot`, `runApprovedSetup` kèm SHA-256 trust hash, `scanStartingWslDistro`, `sleep`/`sleepReopened`/`resumeSleptPane`/`retireStrandedSleepRecord`, `getBranchAutoRenameRetryAvailability`/`retryBranchAutoRename`/`dismissBranchAutoRename`/`waitBranchAutoRenameAttempt`) và **`git` (51/51 DONE)** (đã đóng `syncFork`, `atRiskLocalFiles`/`cancelAtRiskLocalFiles`, `findHugeFoldersToIgnore`, `cancelStatus`/`setStatusUpstreamRefWatch`, `discoverCommitMessageModels`/`generateCommitMessage`/`generatePullRequestFields` + cancel) kèm round-trip tests trên repo Git thật và `host_call` chạy qua `spawn_blocking`.
  - Giữ parity cho worktree sleep/resume, lineage, auto-rename branch, sparse checkout presets, và refresh events không gây churn (`bench:worktree-refresh-churn`).
  - Xác nhận golden journeys: `golden-file-open-edit-save`, `golden-source-control-commit`, `golden-source-control-open-diff`.

### D4.2 — SSH, remote runtime (`orcad`) & mobile pairing (107 members) (ĐANG LÀM)

> Ghi chú 2026-12-13: ssh/runtime/runtimeEnvironments DONE. WebSocket E2EE transport tới `orcad` từ xa + interactive askpass cho SSH vẫn để (thiếu daemon E2EE + TTY prompt cross-platform).

- [x] Đã nối **`ssh` (29/29\*)** (target CRUD + tombstones + `repos` re-adoption, parser `~/.ssh/config` + `ssh -G` + `importConfig`, OpenSSH `connect`/`testConnection`/`browseDir`, `ssh -N -L` port forwards & validation chống option injection), **`runtime` (22/22)** (local runtime status & window graph sync, local RPC dispatch, terminal/browser driver & fit state + event channels), **`runtimeEnvironments` (24/24\*)** (`orca-environments.json` + sidecar, pairing parser + TCP check, `managedOrcad`/`portForwards`/`wslHosts` sub-APIs), `plainSsh?` (**6/6 DONE**), `legacyRelayBridge?` (**11/11 WIRED (STUB)** — compat shim `not-bridged` có chủ đích), và `mobile` (**15/15 WIRED (STUB)**: đã có `listNetworkInterfaces`, devices/grants SQLite store & events, nhưng `getPairingQr`/`getRuntimePairingUrl`/`getRelayStatus`/Windows firewall vẫn stub).
- [ ] Còn lại của D4.2: nối transport WebSocket E2EE thực tới `orcad` daemon từ xa (thay trả deferred/`not_connected` có cấu trúc), interactive askpass prompt cho SSH & nâng cấp `mobile`. **Khảo sát + thiết kế 2026-12-13:** [D4.2-ssh-askpass-e2ee-plan.md](D4.2-ssh-askpass-e2ee-plan.md) — đường PTY đã xử lý xác thực tương tác; headless dùng `BatchMode=yes`; khuyến nghị ControlMaster trước khi làm askpass sidecar; E2EE tách spec riêng, không làm trong đợt migration.

### D4.3 — ADR & tái kiến trúc Embedded Browser + Extensions (ĐANG LÀM — đã viết nháp ADR 0005)

- [x] **Viết nháp [ADR 0005 — Embedded Browser trên Tauri](ADR-0005-embedded-browser.md) (**Accepted** 2026-12-08):** kiến trúc 2 tầng (Tauri v2 multi-webview cho core browsing/localhost + CDP/Chromium ngoài tùy chọn, tách Chrome Extensions ra ngoài phạm vi parity v1).
- [x] Đã nối **`browser` (74/74+ / 130+ merged methods\*)** theo hướng [ADR 0005](ADR-0005-embedded-browser.md): profile storage & isolated `data_directory`, cross-OS browser detection, site display/zoom/color-scheme, permissions, guest registry/audio/discard state, external link scheme validation, toàn bộ 44 `hostSubscribe` events, và ranh giới feature-gate Chrome Extensions (`support-disabled` cho `extensions*`); đã migrate `linkPreview` (**1/1 DONE**).
- [ ] Duyệt chính thức ADR 0005, nối CDP/WebContentsView cho element grab/DevTools docking/cookie decryption và loại bỏ 6 preload phụ Electron (`src/preload/browser-*.ts`) ở F1.

### D4.4 — ADR & tái kiến trúc Plugin Host (`plugins` 49 members) (ĐANG LÀM — đã viết nháp ADR 0006)

- [x] **Viết nháp [ADR 0006 — Plugin Host trên Tauri](ADR-0006-plugin-host.md) (**Accepted** 2026-12-08):** plugin frame bằng custom scheme `orca-plugin://<plugin-id>/...` deny-by-default trong capability + `MessageChannel` / origin check.
- [x] Đã nối **`plugins` (49/49\*)** theo hướng [ADR 0006](ADR-0006-plugin-host.md): custom protocol **`orca-plugin://`** (`handle_plugin_protocol` trong `main.rs`, không cấp capability cho plugin), kiểm tra containment + chặn symlink escape (`resolve_plugin_asset_path`), SHA-256 `contentHash`, consent/enabled/settings SQLite (`profile-state.db`), CSP-wrapped frames (`readPanelEntry`/`readCustomEditorEntry`), local install & `git ls-remote`; phần worker JS execution & marketplace install từ xa còn chờ runtime worker.
- [ ] Duyệt chính thức ADR 0006, nối JS worker execution & loại bỏ `src/preload/plugin-frame-guest.ts` ở F1.

### D4.5 — Integrations bên ngoài & tài khoản/usage agent (ĐANG LÀM — HTTP/CLI integrations đã nối)

- [x] **Code review & work items (đã nối qua `gh`/`glab` CLI & `curl` subprocess + keychain D3 — `Cargo.toml` chưa thêm `reqwest`, đã bọc qua `host_call` `spawn_blocking`):** `gh` (**61/61\***), `gl` (**28/28\***), `linear` (**25/25\***), `jira` (**28/28\***), kèm `bitbucket` (**3/3**), `hostedReview` (**4/4**), `googleSetup` (**5/5**). Domain files: `native/orca-tauri/src/domains/{gh,gl,linear,jira}.rs`. Một số method phụ (`gh`: `prChecks`/`setPrCommentReaction`/`resolveReviewThread`/`workItemDetails`; `gl`: `workItemDetails`/`addMrInlineComment`; `linear`: `customViews`; `jira`: `listCreateFields`/`getProjectStatusOrder`) còn hạn chế/stub.
- [ ] Còn lại của integrations: nối JS worker/CDP cho `plugins`/`browser` sau khi duyệt ADR 0005/0006, E2EE remote WS trong `runtimeEnvironments`/`ssh`, và nâng cấp nhóm `WIRED (STUB)` (`mobile`, `speech`, `rateLimits`, `slackHandOff`, `avatarGeneration`, `backgroundWorker?`, `legacyRelayBridge?`) cùng các method phụ của `gh`/`gl`/`linear`/`jira`/`skills`.
- [x] **Agent accounts (DONE):** `codexAccounts` (**12/12**), `claudeAccounts` (**10/10**), `codexConfigSync` (**1/1**).
- [x] **Usage analytics (DONE) & rate limits (`WIRED (STUB)`):** `claudeUsage` (**9/9**), `codexUsage` (**9/9**), `openCodeUsage` (**9/9**), `museUsage` (**9/9**); `rateLimits` (**11/11 WIRED (STUB)** — mới check config/keychain, 9 provider usage trả `null`).
- [x] Đã migrate toàn bộ 5 top-level `telemetry*` functions (`telemetryTrack`, `telemetrySetOptIn`, `telemetryGetConsentState`, `telemetryAssignBrowserExtensionsBanner`, `telemetryAcknowledgeBanner` — `domains/telemetry.rs`), `starNag` (**12/12 DONE**), `memory` (**5/5 DONE**), `botChanges` (**1/1 DONE**), `feedback` (**1/1 DONE**), `crashReports` (**9/9 DONE**), `diagnostics` (**6/6 DONE**), `bitbucket` (**3/3 DONE**), `hostedReview` (**4/4 DONE**), `googleSetup` (**5/5 DONE**); các namespace `backgroundWorker?` (**4/4**), `slackHandOff` (**1/1**), `avatarGeneration` (**3/3**) đang ở trạng thái `WIRED (STUB)`.
- [x] **Skills, chat, notebook (`DONE`) & speech (`WIRED (STUB)`):** `skills` (**28/28\*** — `bundledExecute`/`bundledAutoUpdate` & cloud shares chưa nối), `nativeChat` (**4/4**), `notebook` (**9/9** — Python venv/Jupyter kernel via `kernel-bridge.py`), `speech` (**24/24 WIRED (STUB)** — keychain creds thật, text pipeline của cleanup đã port sang Rust; `downloadModel`/STT engine thật còn thiếu).

## Hoàn tất khi

- [ ] ADR 0005 (`browser`) và ADR 0006 (`plugins`) được duyệt trước khi triển khai.
- [ ] Các luồng lõi (Git/worktrees, SSH/remote `orcad`, Browser theo ADR, GitHub/Linear/Jira, Agent accounts/skills) chạy end-to-end trên macOS, Windows, Linux.
- [ ] Các luồng lỗi mạng (timeout, 401/403, rate limit, offline) có test rõ ràng và không rò rỉ credential.
