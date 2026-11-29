# E3 — QA, security, performance (TODO)

## Việc cần làm

- [ ] Chạy E2E các luồng bắt buộc đã nêu trong A2; có bằng chứng trên từng OS.
- [ ] Kiểm thử native: process crash, PTY leak, file lock, DB corruption, secrets access.
- [ ] Rà security: Tauri capabilities, command allowlist, renderer isolation, CSP, input validation, path traversal, command injection, credential leak.
- [ ] Benchmark startup, RAM, disk, installer size; so với ngưỡng đã chốt.
- [ ] Rà code review theo ma trận rủi ro và ADR.
- [ ] Ghi danh mục defect còn mở; chỉ cutover khi không còn blocker.

## Hoàn tất khi

- Checklist A2/E2/F1 được xác nhận bằng lệnh và bằng chứng.
- Defect được phân loại: blocker / non-blocker / follow-up.
- Không có vi phạm bảo mật chưa xử lý.
