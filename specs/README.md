# Specs — Migration Electron → Tauri

Bộ 15 spec, mỗi work item một file riêng. Thứ tự đọc theo luồng phụ thuộc dưới đây; số trong `Depends on` là thứ tự đọc (không phải số file).

## Index

| Order | Spec                                                                                 | Status                         | Depends on |
| ----: | ------------------------------------------------------------------------------------ | ------------------------------ | ---------- |
|     1 | `001-a1-inventory` — A1 Inventory Electron surface                                   | Đang làm (parity matrix xong)  | —          |
|     2 | `002-a2-architecture` — A2 Target architecture (Tauri + Rust)                        | DONE                           | 1          |
|     3 | `003-b1-tauri-host` — B1 Tauri host                                                  | Đang làm                       | 2          |
|     4 | `004-b2-build-ci` — B2 Build & CI trên Tauri                                         | Đang làm                       | 2, 3       |
|     5 | `005-c1-renderer-api` — C1 Renderer API boundary                                     | Đang làm                       | 2, 3       |
|     6 | `006-c2-ipc-domains` — C2 IPC migration by domain                                    | Đang làm                       | 5          |
|     7 | `007-d1-os-shell` — D1 OS shell, window, menu, tray, clipboard & permissions         | Đang làm                       | 3, 6       |
|     8 | `008-d2-process-terminal` — D2 Process, terminal, PTY, shell & WSL                   | Đang làm                       | 3, 6, 15   |
|     9 | `009-d3-data-security` — D3 Data, storage, secrets & filesystem                      | Đang làm                       | 3, 6       |
|    10 | `010-d4-integrations` — D4 Git, SSH, remote runtime, browser, integrations & plugins | Đang làm                       | 6, 15      |
|    11 | `011-e1-packaging-updater` — E1 Packaging, signing, notarization & updater           | Đang làm                       | 3, 4       |
|    12 | `012-e2-data-upgrade` — E2 Upgrade data from Electron builds                         | Đang làm                       | 11         |
|    13 | `013-e3-qa-security-perf` — E3 QA, security & performance gate                       | TODO (0%)                      | 3–12       |
|    14 | `014-f1-cutover-removal` — F1 Cutover và xóa Electron hoàn toàn                      | TODO (0%)                      | 3–13       |
|    15 | `015-adr-ratification` — ADR ratification (0004, 0005, 0006)                         | **DONE** (Accepted 2026-12-08) | 2          |

## Ghi chú

- **Gate chặn F1 (spec 14):** B1, B2, C1, C2, D1–D4 hoàn tất; E1, E2, E3 DONE với 0 P0 blocker.
- **ADR 0004/0005/0006 (spec 15)** đã Accepted 2026-12-08 → D2 (Giai đoạn 2 PTY daemon trước F1) và D4 (browser core v1, plugin isolation) đã được mở khoá.
- **Parity gate:** `docs/tauri-migration/parity-matrix.md` (27 capability) là đầu vào bắt buộc của E3.5 và F1.
- Mỗi spec có checklist riêng tại `checklists/requirements.md`.
