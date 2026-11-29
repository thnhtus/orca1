# F1 — Cutover và xóa Electron hoàn toàn (TODO)

Điều kiện tiên quyết: B, C, D bắt buộc hoàn tất; E1/E2/E3 đã xác nhận.

## Việc cần làm

- [ ] Chuyển phát hành mặc định sang Tauri trên các kênh đã định.
- [ ] Theo dõi crash, lỗi native và phản hồi trong cửa sổ đã chốt.
- [ ] Xóa `electron`, `electron-vite`, `electron-builder`/`electron-updater` khỏi dependency và lockfile.
- [ ] Xóa `electron.vite.config.ts`, build scripts/config chỉ dùng Electron và entry `out/main/index.js` liên quan.
- [ ] Xóa `src/preload` Electron và mọi nhánh tương thích; xóa import Electron trong `src/main`.
- [ ] Xóa tài liệu, CI job, script dev, test harness và native addon không còn dùng.
- [ ] Cập nhật README, hướng dẫn dev, release và docs nội bộ.
- [ ] Kiểm tra lần cuối: build, test, package và chạy smoke từ repo sạch.

## Hoàn tất khi

- `rg "electron"` không còn kết quả trong source, config, CI và script phát hành (trừ ghi chú lịch sử đã chủ đích giữ).
- Không còn preload/IPC/Electron runtime trong sản phẩm.
- Bản phát hành Tauri là bản duy nhất và không có fallback Electron.
- Có evidence lệnh kiểm tra đã chạy cho từng mục trên.
