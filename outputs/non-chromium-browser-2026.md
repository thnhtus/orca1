# Browser không dùng Chromium (macOS 27.2.1, M5, 16 GB) — 2026-12-04

Bối cảnh: `ego lite` (Chromium fork, `com.citrolabs.ego.lite` 0.6.4.28) ngốn **~2.6 GB / 31 process**, GPU+network+NodeService phụ trợ, profiling bật mặc định (`--subproc-heap-profiling`, `--start-stack-profiler`). Máy 16 GB lag. Máy hiện chỉ có Safari 27.2 + ego lite; chưa cài Firefox / Orion / Ladybird.

Cập nhật: máy **đã có `agent-browser` 0.41.2** (`~/.local/bin/agent-browser`, Chrome for Testing 157 tại `~/.agent-browser/browsers/`) — xem mục 9.

## Kết luận ngắn (đọc dòng này là đủ)

1. **Cho bạn (người dùng thật trên Mac):** cài **Firefox** (Gecko) hoặc **Orion** (WebKit). Firefox = chuẩn mực, extension đầy đủ, không Chromium. Orion = WebKit native macOS, chạy extension Chrome+Firefox, telemetry = 0, nhẹ memory sau khi đóng tab (Kagi claim 2–3× ít hơn).
2. **Cho agent (thay ego lite khi chạy automation):** **Safari MCP server** có sẵn trong Safari 27 (`/usr/bin/safaridriver --mcp`, đã có trên máy bạn) — 17 tool, WebKit, không Chromium, không cloud. Hoặc Playwright WebKit (`--browser=webkit`) thay vì Chromium. Nếu cần browser riêng headless cực nhẹ: **Lightpanda** (Zig, no V8) / **Sweef** (Go, ~15 MB RAM) / **h5i-browser** (Rust, có render screenshot).
3. **`agent-browser` (Vercel Labs) — CÓ, đổi engine được:** nó là CLI Rust + CDP, mặc định Chrome nhưng hỗ trợ `--engine firefox` (Gecko/BiDi), `--engine lightpanda` (Zig, không Chromium), `--engine obscura` (Rust+V8). Giữ nguyên UX một-lệnh-một-bước + snapshot dạng ref (`@e1`), token ~200–400/snapshot. Đây là câu trả lời đúng cho automation: **giữ agent-browser, đổi engine**. Chi tiết mục 9.
4. **Đừng kỳ vọng "đổi engine = hết nặng":** benchmark thực tế cho thấy engine chỉ quyết ~20% chênh lệch; pattern tab (site isolation mỗi tab = 1 process, web app 200–500 MB/tab) là yếu tố chính. Ladybird alpha: 4 tab = **2.86 GB / 19 process** trên M1 Pro.

---

## Bảng engine — ai dùng engine gì

| Engine               | Trình duyệt                                                                                     | Ghi chú macOS                                                               |
| -------------------- | ----------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| Blink (Chromium)     | Chrome, Brave, Edge, Vivaldi, Opera, **ego lite**, Arc (sắp tắt 22/12/2026), Dia, Helium, Sigma | Nặng nhất; mỗi tab 1 renderer process + site isolation                      |
| Gecko                | **Firefox**, Zen, Floorp, LibreWolf, Waterfox, Mullvad, Tor                                     | Nhẹ hơn Chromium; Firefox 145+ có **Unload Tab** thủ công (menu chuột phải) |
| WebKit               | **Safari**, **Orion**, SigmaOS, Yab, Tarn, Firn, Lilo, Nook, Agweb                              | Nhẹ nhất theo process model; macOS native                                   |
| Riêng (from scratch) | **Ladybird** (alpha 23/11/2026), Servo demo                                                     | Alpha — thiếu extension, crash, chưa dùng daily được                        |

## Chi tiết từng lựa chọn

### 1. Firefox (Gecko) — lựa chọn an toàn nhất ✅

- Không Chromium, mã nguồn mở (MPL-2.0), extension đầy đủ (uBlock Origin, v.v.).
- **Cạm bẫy 2026:** Firefox trên **macOS/Linux KHÔNG tự unload tab** khi hết RAM. Lý do: `browser.lowMemoryResponseMask = 0` trên bản release (chỉ = 3 trên Nightly). Chỉ Windows tự unload.
- Cách xử lý trên Mac: chuột phải tab → **"Unload Tab"** (có từ Firefox 140), hoặc mở `about:unloads`.
- Pref liên quan: `browser.tabs.unloadOnLowMemory` (true trên macOS), `browser.lowMemoryResponseMask` (0 = tắt).
- Benchmark 20 tab (sigmabrowser, M3/16GB, macOS 26.6.2): **Firefox 7.00 GB** vs Chrome 8.25 GB vs Safari 8.30 GB. Firefox nhẹ hơn Chrome ~15%.

### 2. Orion (Kagi, WebKit) — thay Safari nếu cần extension ✅

- WebKit + chạy được extension từ **cả Chrome Web Store và Firefox Add-ons** (đã ổn định từ 2025).
- Không telemetry; ad/tracker blocker mặc định; free.
- Kagi claim: "**2–3× ít memory hơn browser mainstream sau khi đóng tab**" (docs chính thức). Có issue memory leak trên forum, nhưng RC 1.1.4 (24/11/2026) đã "closed windows/tabs release memory including GPU memory".
- Điểm trừ: một số extension Chrome chưa hoàn hảo; sync hạn chế ngoài Apple ecosystem.

### 3. Safari + Safari MCP server (đã có sẵn) 🎯 — dùng cho agent

- Safari 27+ có **MCP server tích hợp**: `/usr/bin/safaridriver --mcp` (đã có trên máy, Safari 27.2).
- Bật: Safari → Settings → Advanced → "Show features for web developers"; Settings → Developer → "**Allow remote automation and external agents**".
- 17 tool: `create_tab`, `navigate_to_url`, `get_page_content` (Markdown/HTML/JSON), `screenshot`, `page_interactions` (click/type/scroll/hover), `evaluate_javascript`, `list_network_requests`, `browser_console_messages`, v.v.
- Cấu hình pi MCP (`~/.pi/agent/mcp.json`):

```json
{ "mcpServers": { "safari-mcp": { "command": "/usr/bin/safaridriver", "args": ["--mcp"] } } }
```

- Ưu: WebKit (không Chromium), không phụ service cloud, agent hiển thị banner trên window. Nhược: không extension-aware, chạy cửa sổ automation isolated.

### 4. Playwright WebKit thay Chromium (cho automation)

- Playwright đã hỗ trợ `--browser=webkit` (bundle sẵn). Thay `--browser=chromium`.
- Benchmark headless (Chromium 151 vs Firefox 153 vs WebKit 26.5): **base memory WebKit ~50% Chromium**, mỗi tab thêm 150–300 MB (Chromium) vs thấp hơn với WebKit/Firefox.
- Cross-engine: Chromium 100/100, Firefox 100/100, WebKit 100/100 test task pass — WebKit median thấp nhất (1), Chromium cao nhất (7).
- Đổi trong `pi-playwright` skill: `PI_PLAYWRIGHT_BROWSER=webkit`.
- ⚠️ WebKit bundle Chromium-based Playwright trên Linux hay leak (issue #977 đã fix v1.0.0); macOS ổn hơn.

### 5. Headless-only, siêu nhẹ (thay ego-browser headless)

| Tool            | Stack                        | RAM claim                                           | Dùng khi                                            |
| --------------- | ---------------------------- | --------------------------------------------------- | --------------------------------------------------- |
| **Lightpanda**  | Zig, from scratch, không V8  | "100× nhanh hơn Chromium" (vendor claim)            | Crawl/scrape đơn giản, không cần render JS phức tạp |
| **Sweef**       | Go, engine riêng + ES2023 JS | **~15 MB**                                          | AI agent đọc/act trên page, MCP server sẵn          |
| **h5i-browser** | Rust (Blitz+Stylo+Vello+Boa) | Thấp                                                | Cần screenshot/video stream, không Chromium/V8      |
| **OxiBrowser**  | Rust                         | ~44 MB binary, ~50 ms cold start                    | Automation/scrape Rust                              |
| **Inbrowse**    | Rust + V8 + CDP              | Nhẹ hơn Chrome "drop-in"                            | Drop-in thay Puppeteer/headless Chrome              |
| **Browsy**      | Zero-render parser           | 6 MB binary                                         | Chỉ cần parse HTML → action recipe                  |
| **Agweb**       | Swift + WebKit (macOS 26+)   | **590 MB idle** (5 tab) vs Playwright Chrome 1.6 GB | Coding agent cần browser không steal focus          |

Khuyến nghị: **Sweef** nếu cần riêng cho agent headless (15 MB), **Agweb** nếu cần WebKit window với diff snapshot tiết kiệm token.

### 6. Ladybird (engine riêng, alpha) ⚠️

- Released 23/11/2026, alpha rolling, **WebDriver + Firefox DevTools protocol** đã có.
- macOS + Linux only; chưa Windows.
- Test thực tế: **4 tab = 2.86 GB / 19 process** (bitdoze, M1 Pro); 7 tab = 2.1 GB / 16 process (Simon Willison).
- **Không extension**, chỉ built-in content blocker (EasyList, tắt mặc định).
- Web Platform Tests đạt 97.3% Chrome (~tháng 10/2026) — nhưng vẫn là alpha, crash có thể xảy ra.
- → Chỉ nên **test website của bạn** trong engine thứ 4, không làm daily driver.

### 7. Servo (Rust engine, Linux Foundation) — chưa dùng

- v0.8.0 (09/11/2026), servo demo shell, chưa có UI polish.
- Focus vào **engine embedding**, không phải browser cạnh tranh.
- HN: 57 recommend, 19 mixed, 28 criticism — chưa daily driver.

### 8. Firefox forks (nếu bạn thích tinh chỉnh)

- **Zen** (Firefox 161): đẹp, nhưng tab unloader "không bao giờ chạy" — phải dùng extension tab suspender; GPU helper từng lên 2.38 GB với 24 GB RAM (issue #14087).
- **Floorp**: tab spaces, không có nổi bật memory.
- **LibreWolf**: privacy tối đa, không telemetry.
- **Waterfox**: 6.7.9 (22/11/2026), block ads + private DNS out of box.

---

### 9. agent-browser (Vercel Labs) — CLI agent, đổi engine được ⭐

Trang bạn đưa: https://agent-browser.dev/ — repo `vercel-labs/agent-browser`, Apache-2.0, ~4.8 万 sao (11/2026).

**Bản chất:** KHÔNG phải browser, KHÔNG phải engine — là **Rust CLI + daemon nói thẳng CDP/BiDi**, browser giữ mở giữa các lệnh. Agent chạy 1 lệnh shell mỗi bước:

```bash
agent-browser open example.com
agent-browser snapshot -i        # trả ref @e1, @e2... (~200-400 token, vs 3000-5000 token DOM)
agent-browser click @e1
agent-browser get url            # agent tự verify kết quả → tự sửa
agent-browser close
```

**Engine hỗ trợ (`--engine` / `AGENT_BROWSER_ENGINE` / `~/.agent-browser/config.json`):**

| Engine                   | Nền tảng                            | Chromium? | Ghi chú                                                                                                                                                                                                                            |
| ------------------------ | ----------------------------------- | --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `chrome` (mặc định)      | Chrome/Chromium + CDP               | ✅ Blink  | Full feature: extension, profile, screencast, a11y audit, react_*                                                                                                                                                                  |
| `firefox`                | Firefox 150+ qua **WebDriver BiDi** | ❌ Gecko  | Snapshot từ DevTools a11y tree, ref giống Chrome; **thiếu**: trace/profiler, WebMCP, screencast/recording/video, a11y audit, react_*, `get cdp-url`. Zen Browser chạy được (fallback). Không hỗ trợ `--extension/--args/--profile` |
| `lightpanda`             | Zig, headless-only, không V8        | ❌        | "10× ít RAM, 10× nhanh hơn Chrome" (vendor claim). Không extension/profile/state/headed. Screenshot tuỳ mức CDP                                                                                                                    |
| `obscura` (experimental) | Rust + V8 + CDP, stealth mode       | ❌        | Có known gaps: a11y naming, hidden-element, iframe, screenshot fidelity. v0.2.2                                                                                                                                                    |

**Điểm mạnh (đáng dùng):**

- Không Node trong hot path (từ 0.23.0 bỏ Playwright/Node daemon) → parse sub-millisecond.
- Snapshot ref-based tiết kiệm token; click fail thật (hidden/disabled/covered) chứ không báo success giả.
- `skills get core` nhúng SKILL.md vào binary → doc luôn khớp version (chống drift).
- MCP server sẵn trong CLI (`cli/src/mcp.rs`) → dùng được như MCP tool.
- `doctor` kiểm tra môi trường (đã chạy trên máy bạn: pass hết, Chrome for Testing 157 OK).

**Điểm yếu / cần biết:**

- Mỗi session Chrome = footprint Chrome thật: đo được **~497 MB PSS / 19 process** cho daemon + Chrome (Fedora VM, 0.43.0) → không nhẹ hơn Chrome, chỉ nhẹ hơn Playwright Node.
- Muốn "không Chromium" thì phải đổi engine: `firefox` cần **cài Firefox 150+** (máy bạn chưa có), `lightpanda`/`obscura` phải tải binary riêng.
- Firefox engine không có extension → không dùng cho site cần adblock/extension hay Chrome-only.

**So với Safari MCP (mục 3):** Safari MCP = WebKit, zero-install, chạy trong Safari thật (có login/cookie). agent-browser = đa engine, script/CLI-first, phù hợp loop agent tự động nhiều bước, nhưng mặc định vẫn Chromium.

**Klaus về máy bạn:** `agent-browser` đã cài (0.41.2), Chrome for Testing 157 đã có. Nếu muốn bỏ Chromium mà vẫn dùng agent-browser:

1. Cài Firefox 150+ (`brew install --cask firefox`) → `agent-browser --engine firefox open ...`
2. Hoặc tải Lightpanda → `AGENT_BROWSER_ENGINE=lightpanda agent-browser open ...`
3. Hoặc ở lại Safari MCP cho WebKit zero-install.

## Vì sao memory cao ở MỌI engine

Từ hands-on Ladybird (bitdoze) — đúng cho Chrome, Safari, Ladybird:

1. **Mỗi modern browser đều trả giá cho isolation** (site isolation): tab ≠ process, mà process = overhead. Không engine nào tránh được nếu muốn bảo mật.
2. **Web app giờ = app nặng:** Gmail + YouTube dễ 200–500 MB/tab.
3. **Memory giữ lại không nhả:** reload page giữ document cũ; Ladybird dính Politico lên 11 GB / 4h, sau đó fix.
4. **RAM đã dùng:** máy 83% memory pressure thì bất kỳ browser cũng "nặng".

→ **Chiến lược đúng:**

- **Đóng tab nặng** (đo Activity Monitor group, không nhìn 1 dòng).
- **Bật Memory Saver** (Chrome, Brave) / **Unload Tab** (Firefox >140).
- **Tách agent khỏi browser UI** (Safari MCP / WebKit / headless riêng).
- **Nếu RAM thiếu:** bỏ `ego lite` (2500 MB → 0) đã làm hôm nay, và **thay Chrome (1359 MB) bằng Orion/Firefox**.

---

## Nguồn (đã truy cập hôm nay 2026-12-04)

1. Ladybird alpha (Andreas Kling, 23/11/2026) — https://ladybird.org/posts/alpha/
2. Ladybird memory measured 4-tab (bitdoze, 24/11/2026) — https://www.bitdoze.com/ladybird-browser-alpha-review/
3. Safari MCP server (Apple Dev, Safari 27+) — https://developer.apple.com/documentation/safari-developer-tools/connecting-an-ai-agent-to-safari.md
4. Safari MCP intro (WebKit Blog, 01/07/2026) — https://webkit.org/blog/18136/introducing-the-safari-mcp-server-for-web-developers/
5. 20-tab RAM benchmark (sigmabrowser, M3 16GB, 11/09/2026) — https://sigmabrowser.com/blog/browser-ram-benchmark-20-tabs
6. Chromium/Firefox/WebKit headless memory (browserspin, 29/10/2026) — https://browserspin.com/posts/chromium-vs-firefox-vs-webkit-in-headless-mode-latency-and-memory-compared
7. Firefox tab unloading macOS mask (thetabextension, 23/08/2026) — https://thetabextension.com/blog/firefox-tab-management
8. Orion memory docs (Kagi) — https://help.kagi.com/orion/why-orion/memory-usage.html
9. Orion RC release notes (24/11/2026) — https://orionbrowser.com/updates/orion-rc-release-notes.html
10. Agweb WebKit agent browser (Stack Futures, 14/11/2026) — https://stackfutures.com/blog/agweb-webkit-browser-for-coding-agents-590mb-vs-1-6gb-playwright-nov-2026/
11. Ladybird HN + Simon Willison process tree (23/11/2026) — https://simonwillison.net/2026/nov/23/ladybird/
12. Servo v0.8.0 (09/11/2026) — https://github.com/servo/servo/releases/tag/v0.8.0
13. Zen tab unloader dead (danieljohnmorris, 30/11/2026) — https://danieljohnmorris.com/writing/zen-tab-suspender-idle-tabs/
14. Firefox forks comparison (openreplay, 09/11/2026) — https://blog.openreplay.com/firefox-forks-2026/
15. Sweef Go browser (15 MB) — https://github.com/sweefbrowser/sweef
16. Ladybird Web Platform Tests 97.3% (Newsletter 10/2026) — https://ladybird.org/newsletter/2026-10-31/
17. Chrome alternatives 2026 (flaviocopes, 27/10/2026) — https://flaviocopes.com/alternative-browsers/
18. 54 browsers by engine (findmybrowser, 2026) — https://www.findmybrowser.com/browsers
