# E2 — Nâng cấp dữ liệu từ bản Electron (TODO)

## Việc cần làm

- [ ] Xác định mọi vị trí dữ liệu Electron đang dùng: profile, DB, config, cache, credential, logs, workspaces.
- [ ] Viết migration một chiều có kiểm chứng; không sửa dữ liệu gốc trước khi backup.
- [ ] Thử nâng cấp từ nhiều phiên bản cũ, dữ liệu lớn, profile nhiều workspace và tài khoản.
- [ ] Thử hỏng giữa migration; phục hồi về trạng thái dùng được.
- [ ] Ghi rõ hành vi khi người dùng quay lại bản cũ (không hứa downgrade nếu không hỗ trợ).

## Hoàn tất khi

- Nâng cấp không mất dữ liệu trên toàn bộ OS mục tiêu.
- Có test cho các lỗi migration đã biết.
- Tài liệu hỗ trợ có hướng dẫn phục hồi.
