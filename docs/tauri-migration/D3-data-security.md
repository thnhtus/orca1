# D3 — Dữ liệu, secrets, storage (TODO)

## Việc cần làm

- [ ] Port database/storage hiện có (SQLite hoặc tương đương) sang Rust/OS storage, giữ format hoặc migration an toàn.
- [ ] Port credential/secret: keychain (macOS/Windows/Linux), encryption at rest, access audit.
- [ ] Port file storage, workspaces, cache và dữ liệu người dùng.
- [ ] Kiểm tra dữ liệu nâng cấp: cài mới, nâng cấp từ Electron, backup/restore.
- [ ] Xóa quyền file không còn dùng; thêm đường phục hồi khi migration lỗi.

## Hoàn tất khi

- Dữ liệu người dùng không mất sau nâng cấp.
- Secrets chỉ đọc được bởi process có quyền; không leak trong log.
- Có kiểm chứng migration trên từng OS.
