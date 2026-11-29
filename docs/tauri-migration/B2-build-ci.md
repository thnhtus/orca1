# B2 — Thay build/dev/CI bằng Tauri (TODO)

## Việc cần làm

- [ ] Thêm scripts dev/build/check/package Tauri, có thể chạy song song với build tooling trong lúc chuyển nhưng sản phẩm cuối chỉ còn Tauri.
- [ ] Phân định artifacts dùng chung (renderer, CLI, web, mobile) với artifacts desktop; không kéo Electron vào build Tauri.
- [ ] Cập nhật CI để cài Rust/toolchain và build Tauri trên macOS, Windows, Linux.
- [ ] Thêm cache Rust an toàn, pin toolchain và dependency; giữ build reproducible.
- [ ] Chuyển lint/typecheck/test jobs chỉ phụ thuộc Electron sang lệnh trung lập hoặc Tauri.
- [ ] Rà soát scripts release, signing, notarization và kiểm tra metadata.

## Hoàn tất khi

- CI build Tauri desktop cho mọi OS mục tiêu; pipeline còn lại không yêu cầu Electron để build/kiểm thử renderer và CLI.
- Build cục bộ sạch theo hướng dẫn; lockfile và toolchain được pin.
- F1 có thể xóa toàn bộ Electron dependency/scripts mà không làm gãy job còn lại.
