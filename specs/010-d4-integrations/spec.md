# Feature Specification: D4 — Git, SSH, remote runtime, browser, integrations & plugins

**Feature Branch**: `feat/tauri-rust-migration`

**Created**: 2026-12-08

**Status**: ĐANG LÀM — Git/repos/worktrees/SSH/runtime/integrations phần lớn DONE; còn ADR 0005 (browser CDP/DevTools/cookie), ADR 0006 (plugin JS worker), remote E2EE WebSocket, SSH askpass, và nhóm stub `mobile`/`speech`/`slackHandOff`/`avatarGeneration`/`backgroundWorker?`/`legacyRelayBridge?`.

**Input**: Work item D4 trong `docs/tauri-migration/D4-integrations.md`.

## Ngữ cảnh

Đã DONE: catalog (`repos` 22/22, `projects` 7/7, `projectGroups` 11/11, `folderWorkspaces` 5/5), `worktrees` 37/37 (sleep/resume, lineage, branch auto-rename, SHA-256 trust hash cho `runApprovedSetup`), `git` 51/51 (round-trip trên repo thật, `spawn_blocking`, cancel), `ssh` 29/29*, `runtime` 22/22, `runtimeEnvironments` 24/24* (`orca-environments.json`, pairing parser, TCP check, `managedOrcad`/`portForwards`/`wslHosts`), `plainSsh?` 6/6, `browser` 74/74* (profiles, zoom, permissions, guest state, 44 `hostSubscribe`, gate extensions `support-disabled`), `plugins` 49/49* (`orca-plugin://` containment, SHA-256 `contentHash`, consent/enabled/settings SQLite, CSP frames, `git ls-remote`), `linkPreview` 1/1, integrations `gh` 61/61*, `gl` 28/28*, `linear` 25/25*, `jira` 28/28* (qua CLI/curl subprocess — `Cargo.toml` chưa có `reqwest`), `bitbucket` 3/3, `hostedReview` 4/4, `googleSetup` 5/5, `codexAccounts` 12/12, `claudeAccounts` 10/10, usage 9/9×4, `skills` 28/28*, `nativeChat` 4/4, `notebook` 9/9, `rateLimits` (8 provider thật + codex reset-credit ledger — commit `ce5b8fe29a`).

ADR 0005/0006 đã được duyệt; chưa (browser CDP/DevTools docking/cookie decryption) và chưa (plugin JS worker), remote E2EE WebSocket tới `orcad` (đang trả deferred/`not_connected`), SSH interactive askpass, `mobile` pairing/firewall, `speech` (download/STT giả lập), `slackHandOff` (luôn `not-authenticated`), `avatarGeneration` (luôn `no-image`), `backgroundWorker?` (PAUSED tĩnh), `legacyRelayBridge?` (compat shim có chủ đích), method phụ `gh`/`gl`/`linear`/`jira`/`skills`.

## User Scenarios & Testing _(mandatory)_

### User Story 1 - Source control đầy đủ: diff, commit, worktree, branch (Priority: P1)

Người dùng mở diff, commit, tạo/xoá worktree, đổi branch; mọi thao tác phản ánh thật vào repo Git và UI cập nhật.

**Why this priority**: Source control là trục công việc của sản phẩm; sai ở đây có thể làm hỏng repo người dùng.

**Independent Test**: Trên repo tạm, tạo worktree, sửa file, commit, diff; kiểm tra bằng `git log`/`git status` bên ngoài khớp với UI.

**Acceptance Scenarios**:

1. **Given** repo có thay đổi, **When** commit qua UI, **Then** `git log` bên ngoài có commit đó với đúng message.
2. **Given** worktree được tạo, **When** kiểm tra, **Then** tồn tại trên đĩa với đúng branch/base.
3. **Given** huỷ `git.status` khi đang chạy, **When** cancel, **Then** child process bị kill và không trả kết quả dở dang.

---

### User Story 2 - Remote/SSH và runtime từ xa hoạt động như local (Priority: P2)

Người dùng kết nối SSH host, mở terminal từ xa, forward port; hoặc dùng `orcad` remote để chia sẻ workspace.

**Why this priority**: Remote là khác biệt cạnh tranh của Orca; thiếu nó là mất tính năng lớn.

**Independent Test**: Kết nối một SSH host thật, mở terminal, mở một port forward; xác nhận lệnh chạy trên host từ xa.

**Acceptance Scenarios**:

1. **Given** SSH target hợp lệ, **When** `ssh.connect`, **Then** kết nối mở và browse remote dir hoạt động.
2. **Given** SSH cần passphrase, **When** kết nối, **Then** có prompt askpass tương tác (không treo im lặng).
3. **Given** `orcad` remote chưa kết nối, **When** gọi RPC, **Then** nhận lỗi `not_connected` có cấu trúc, không treo.

---

### User Story 3 - Embedded browser và plugin chạy trong phạm vi ADR (Priority: P3)

Người dùng mở browser tích hợp để xem localhost/tài liệu; cài plugin và panel plugin render với CSP an toàn.

**Why this priority**: Cả hai vừa được mở khoá bởi ADR 0005/0006 (Accepted 2026-12-08); làm sai mô hình cô lập có thể tạo lỗ hổng (plugin escape origin).

**Independent Test**: Mở browser tới `http://localhost:<port>`, xác nhận render; cài một plugin local và mở panel, xác nhận `orca-plugin://` containment chặn path escape.

**Acceptance Scenarios**:

1. **Given** server localhost chạy, **When** mở trong embedded browser, **Then** trang render và điều hướng hoạt động.
2. **Given** plugin cố đọc `../../etc/passwd` qua `orca-plugin://`, **When** request, **Then** bị chặn (containment).
3. **Given** Chrome extension được yêu cầu, **When** gọi `extensions*`, **Then** trả `support-disabled` theo phạm vi v1 của ADR 0005 (Chrome Extensions ngoài scope v1).

---

### User Story 4 - Integration bên thứ ba trả dữ liệu thật (Priority: P2)

Người dùng xem PR/issue từ GitHub, GitLab, Linear, Jira; dữ liệu thật, lỗi mạng có thông báo đúng.

**Why this priority**: Tích hợp là lý do chính người dùng chọn Orca; trả rỗng giả làm hỏng niềm tin.

**Independent Test**: Với token hợp lệ, gọi `gh.prChecks` và `linear.customViews`; nhận dữ liệu thật hoặc lỗi 401 có cấu trúc.

**Acceptance Scenarios**:

1. **Given** token GitHub hợp lệ, **When** gọi `gh.prChecks`, **Then** nhận checks thật.
2. **Given** token hết hạn, **When** gọi API, **Then** nhận lỗi 401 có mã, không leak token trong message.
3. **Given** offline, **When** gọi API, **Then** nhận lỗi `transport` retryable, UI cho phép thử lại.

---

### User Story 5 - Agent account/usage và rate limit hiển thị đúng (Priority: P2)

Người dùng xem usage Claude/Codex/OpenCode/Muse và rate limit; số liệu thật; nút "dùng reset credit" tiêu credit thật.

**Why this priority**: Đây là tính năng vận hành chi phí agent — sai số liệu làm người dùng chạm giới hạn bất ngờ.

**Independent Test**: Với account đã đăng nhập, mở usage panel và so sánh với dashboard provider; thử `consumeCodexResetCredit` và xác nhận outcome đúng.

**Acceptance Scenarios**:

1. **Given** account Codex có credit, **When** gọi `rateLimits.consumeCodexResetCredit`, **Then** nhận `{outcome, state}` và ledger persist attempt trước khi gọi provider.
2. **Given** cùng idempotency key gọi lại, **When** retry, **Then** không tiêu thêm credit (replay settled outcome).
3. **Given** ledger hỏng, **When** đọc, **Then** từ chối với `Codex reset-credit attempt ledger is corrupt`, không reset âm thầm.

### Edge Cases

- Cookie decryption / DevTools docking cần CDP native — chưa có, phải gate (không giả lập).
- Plugin worker JS execution chưa có runtime worker — trả lỗi có cấu trúc.
- `legacyRelayBridge?` giữ `not-bridged` có chủ đích — ghi rõ trong parity.
- `mobile.getPairingQr` khi server chưa chạy → `mobile_server_not_started`; `getRuntimePairingUrl` → `network_exposure_failed`.
- Windows firewall repair trả `{supported:false}` ngoài Windows — không giả lập.
- `speech.downloadModel` hiện phát progress 100% ngay = fake; phải chuyển thật hoặc đánh dấu bỏ.
- Lỗi mạng (timeout, 401/403, rate limit, offline) phải có test và không rò credential.

## Requirements _(mandatory)_

### Functional Requirements

- **FR-001**: `git`/`worktrees`/`repos`/`projects` MUST hoạt động end-to-end trên repo thật với round-trip test.
- **FR-002**: Mọi lệnh Git chạy dài MUST hỗ trợ cancel qua `host_cancel` và kill child.
- **FR-003**: `ssh` MUST hỗ trợ target CRUD, parse `~/.ssh/config` + `ssh -G`, `importConfig`, connect/test/browse, port forward chống option injection.
- **FR-004**: SSH MUST có interactive askpass prompt (không treo im lặng).
- **FR-005**: `runtimeEnvironments` remote MUST có transport WebSocket E2EE thật hoặc lỗi `not_connected` có cấu trúc.
- **FR-006**: `browser` MUST hoạt động trong phạm vi ADR 0005 (core + localhost); CDP/DevTools/cookie ngoài scope v1 (có thể trả `unsupported` có cấu trúc).
- **FR-007**: `plugins` MUST giữ containment `orca-plugin://` và chặn symlink escape.
- **FR-008**: Plugin worker JS execution MUST có runtime worker hoặc lỗi có cấu trúc theo mô hình ADR 0006 (đã duyệt).
- **FR-009**: Integration (`gh`/`gl`/`linear`/`jira`) MUST trả dữ liệu thật hoặc lỗi HTTP có cấu trúc; KHÔNG leak token.
- **FR-010**: `rateLimits` MUST đọc 8+ provider thật và tiêu Codex reset credit đúng ledger (idempotent, persist-before-spend).
- **FR-011**: `mobile` MUST trả lý do có cấu trúc cho pairing/firewall thay vì giá trị giả.
- **FR-012**: `speech` MUST hoặc tải model/STT thật, hoặc đánh dấu bỏ có chủ đích.
- **FR-013**: `slackHandOff`/`avatarGeneration`/`backgroundWorker?` PHẢI chuyển thật hoặc ghi rõ bị bỏ trong parity matrix.
- **FR-014**: Lỗi mạng (timeout/401/403/offline) MUST có test và không rò credential.

### Key Entities

- **RemoteTarget**: kind (ssh/orcad/runtimeEnv), host, credentials ref, connection state.
- **WorktreeOperation**: repo, branch, base, sparse preset, trust hash, state.
- **PluginAssetRequest**: plugin id, path, containment result, symlink check.
- **RateLimitReading**: provider, account, limits, usageSource, reason.
- **ResetCreditAttempt**: idempotencyKey, scope, state (providerPending/settled), outcome.

## Success Criteria _(mandatory)_

### Measurable Outcomes

- **SC-001**: `git`/`worktrees` round-trip pass trên repo thật ở 3/3 OS với 0 lần làm hỏng repo.
- **SC-002**: Kết nối SSH + mở terminal remote thành công trong 3/3 lần với host chuẩn; askpass hiện khi cần.
- **SC-003**: 100% request `orca-plugin://` với `../` bị chặn (0 escape) trong bộ test containment.
- **SC-004**: 0 token xuất hiện trong log/IPC error khi gọi integration ở 5 tình huống lỗi (401, 403, 429, offline, timeout).
- **SC-005**: `consumeCodexResetCredit` idempotent: gọi lại cùng key 3 lần chỉ tiêu 1 credit.
- **SC-006**: 0 namespace WIRED(STUB) thuộc D4 còn lại mà không có quyết định (thật hoặc bỏ).

## Assumptions

ADR 0005 và 0006 đã duyệt; phần chưa quyết định (browser CDP/DevTools ngoài scope v1, plugin worker theo mô hình cô lập) phụ thuộc phạm vi v1 của ADR 0005.

- `gh`, `glab` CLI có mặt trên máy người dùng khi dùng integration tương ứng (hoặc có fallback curl).
- `Cargo.toml` không thêm `reqwest`; mọi HTTP đi qua subprocess `curl` (theo `crate::rate_limit_providers::request`).
- Mobile pairing server thật là phạm vi của `mobile` nâng cấp, không thuộc D1.
- `legacyRelayBridge?` được phép bỏ theo quyết định kiến trúc; ghi trong parity matrix.
