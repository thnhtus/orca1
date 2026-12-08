# ADR 0005 — Kiến trúc Embedded Browser & Extensions trên Tauri (D4.3)

**Trạng thái:** Accepted · **Ngày:** 2026-12-03 · **Duyệt:** thnhtus (2026-12-08) · **Liên quan:** [A2](A2-architecture.md), [D4](D4-integrations.md), [`src/main/browser/browser-backend.ts`](../../src/main/browser/browser-backend.ts).

## Bối cảnh

`PreloadApi['browser']` là bề mặt lớn và gắn chặt Electron nhất toàn bộ ứng dụng:

- **~130+ methods** (`BrowserApi` 74 + 7 sub-API: `BrowserSessionCookieApi`, `BrowserGuestDiscardApi`, `BrowserAgentPresenceApi`, `BrowserTabAudioApi`, `BrowserExtensionToolbarApi`, `BrowserExtensionSidePanelApi`, `BrowserExtensionContextMenuApi`, `BrowserExtensionWebStoreApi`).
- **6 preload phụ** ngoài `src/preload/index.ts`: `browser-guest.ts`, `browser-extension-preload.ts`, `browser-extension-content-script-api.ts`, `browser-extension-worker-shim.ts`, `browser-offscreen-page.ts`, `browser-system-dialogs.ts`.
- Dựa trực tiếp vào Chromium/Electron internals: `WebContentsView`, `session.fromPartition`, Chromium DevTools docking, WebAuthn prompts, tab audio mute, element-grab, CDP (`src/main/browser/cdp/`) và Chrome Extensions (`src/main/browser/extensions/`).

Tauri v2 sử dụng webview gốc hệ điều hành (**WKWebView** trên macOS, **WebView2** trên Windows, **WebKitGTK** trên Linux). Các webview này **không** chạy Chrome Extension APIs (Manifest V3 service workers, `chrome.action`, `chrome.sidePanel`, Web Store CRX install) đồng nhất trên 3 OS.

## Quyết định: Kiến trúc 2 tầng (Tauri Child Webviews + CDP Engine tùy chọn)

### Phạm vi v1 (ScopeDecision)

- **Trong scope v1 (bắt buộc parity):** core browsing nhúng (navigate/back/forward/reload/title/favicon/zoom/find-in-page/history/download/site permissions/audio mute) + xem localhost dev server + profile `data_directory` tách biệt theo profileId. Đáp ứng ~85% nhu cầu duyệt web nhúng.
- **Ngoài scope v1 (cho phép bỏ ở v1):** Chrome Extensions (toolbar, side panel, Web Store, content-script shim — ~23 methods + 3 preload phụ) — chỉ bật khi dùng backend CDP/Chromium ngoài, feature-gated qua D4.3c.
- **Quyết định cụ thể cho CDP/DevTools (D4.3c):** agent automation & CDP kết nối trực tiếp tới Chrome/Chromium đã cài (hoặc headless Playwright/Chromium) — **không nhúng** CDP runtime vào boxed Tauri; dùng khi có nhu cầu agent browser rõ ràng.

### Tầng 1 — Core Embedded Browser trên Tauri v2 Multi-Webview (mặc định, nhẹ, không phụ thuộc Chromium)

1. Dùng `tauri::webview::WebviewBuilder` gắn child webview trực tiếp vào cửa sổ `main` theo hình chữ nhật bounds mà `BrowserPane` gửi lên (thay `WebContentsView`):
   - Điều hướng (back/forward/reload/URL/title/favicon/zoom/find-in-page/history), download handler, site permissions, audio mute (qua OS/webview API), và `data_directory` tách biệt theo `profileId` (thay `session.fromPartition`).
   - Thay `browser-guest.ts` bằng `initialization_script` tối thiểu chỉ giao tiếp qua postMessage/custom protocol với quyền capability riêng **không** cấp `host_call` của app chính (cô lập tuyệt đối origin ngoài).
   - Thay `browserPasswords` bằng `os_keychain.rs` (D3.2); dữ liệu `safeStorage` cũ xử lý theo luồng E2.
2. **Đáp ứng ~85% nhu cầu duyệt web nhúng & xem localhost dev server** với mức RAM thấp hơn rõ rệt so với Electron Chromium.

### Tầng 2 — Agent Browser / CDP & Chrome Extensions (ranh giới sản phẩm rõ ràng)

1. **Agent automation & CDP (`src/main/browser/cdp/`, `agent-browser/`):**
   - Kết nối trực tiếp qua CDP tới Chrome/Chromium đã cài trên máy người dùng (hoặc headless Playwright/Chromium quản lý theo yêu cầu) — không cần nhúng toàn bộ Electron để chạy CDP.
2. **Chrome Extensions (toolbar, side panel, Web Store, content-script shim — ~23 methods + 3 preload phụ):**
   - **Đề xuất:** tách ra ngoài phạm vi parity bắt buộc của bản Tauri v1 (hoặc chỉ bật khi dùng backend CDP/Chromium ngoài). Không cố tái tạo runtime Chrome Extension trên WKWebView/WebKitGTK vì chi phí bảo trì không bền vững và luôn vỡ parity giữa macOS/Windows/Linux.

## Phương án bị loại

- **Nhúng CEF (Chromium Embedded Framework) vào Rust binary:** phá mục tiêu giảm RAM & dung lượng installer của migration Tauri và kéo thêm gánh nặng vá lỗ hổng bảo mật Chromium định kỳ.
- **Mở mọi trang web bằng `<iframe>` trong renderer:** bị chặn bởi `X-Frame-Options` / `CSP frame-ancestors` trên phần lớn website thực tế (GitHub, Linear, OAuth, localhost có header bảo mật).

## Lộ trình triển khai sau khi duyệt

1. **D4.3a:** Tạo `domains/browser.rs` quản lý bảng child webview (`create`, `setBounds`, `navigate`, `goBack`/`goForward`, `reload`, `close`, `setVisible`) kèm capability cô lập tuyệt đối cho guest webview.
2. **D4.3b:** Chuyển `cookies`/profile `data_directory`, downloads, zoom, find-in-page, site display/color scheme và `linkPreview`.
3. **D4.3c:** Nối agent CDP automation & xử lý graceful feature-gate cho phần Chrome Extensions nếu không dùng Chromium ngoài.

## Revisions

- **r1 (2026-12-08):** Duyệt Accepted + thêm mục ScopeDecision (trong/ngoài scope v1, quyết định CDP/DevTools).
