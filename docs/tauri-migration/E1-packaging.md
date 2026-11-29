# E1 — Packaging, signing, updater (TODO)

## Việc cần làm

- [ ] Chốt installer/bundle cho macOS, Windows, Linux theo kênh phát hành hiện tại.
- [ ] Thiết lập ký code, notarization, entitlements, Windows signing và Linux package metadata.
- [ ] Tích hợp updater Tauri: ký metadata, rollout, rollback, delta/full update.
- [ ] Kiểm tra cài mới, update, downgrade policy, uninstall và repair.
- [ ] Cập nhật website/docs/CLI release metadata nếu cần.

## Hoàn tất khi

- Artifact phát hành ký hợp lệ trên từng OS mục tiêu.
- Update/rollback được thử trên phiên bản cũ và mới.
- Release pipeline không gọi Electron tooling.
