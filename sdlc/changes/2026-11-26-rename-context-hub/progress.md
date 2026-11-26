---
change: 2026-11-26-rename-context-hub
title: Đổi tên plugin medviet-context-hub thành context-hub
owner: Hai
stage: review
next: Hai cài lại plugin theo tên mới (claude plugin uninstall medviet-context-hub@context-hub; claude plugin install context-hub@context-hub; bun src/admin.ts init) → ai-native-sdlc:review
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-26 }
  spec: { by: Hai, at: 2026-11-26 }
  plan: { by: Hai, at: 2026-11-26 }
links: {}
---
## Design
- Tên plugin `context-hub` (kebab-case) trong `plugin/.claude-plugin/plugin.json` và `.claude-plugin/marketplace.json`; tiền tố tool thành `mcp__plugin_context-hub_context-hub__`.
- `src/allow-run-tool.ts`: `init` thêm 5 tool theo tên mới và bỏ đúng 5 luật allow mà init cũ đã thêm với tên `medviet-context-hub`. Các luật khác giữ nguyên, kể cả `hub_run` cũ.
- `hub_doctor` kiểm `enabledPlugins` theo `context-hub@`.
- Desktop: `name` `context-hub`, `display_name` "Context Hub", mô tả trung tính, file `context-hub.mcpb`.
- Tăng phiên bản 0.5.0 → 0.6.0 (đổi tên phá vỡ: phải cài lại plugin).

## Plan
- [x] Đổi tên trong manifest, hằng số tool, doctor, post-commit, README, desktop
- [x] Bỏ luật allow tên cũ trong allowRunTool, thêm test
- [x] Đổi khẳng định tên trong test
- [x] bunx tsc --noEmit, bun test
- [x] init đọc CLAUDE_CONFIG_DIR và chạy lại được khi hub đã khởi tạo

## Log
### 2026-11-26 — Hai + Claude
- Intent được Hai duyệt.
- Đổi tên plugin thành `context-hub` ở 19 file (manifest, hằng số tool, doctor, post-commit, README, desktop, test), lên 0.6.0. `allowRunTool` bỏ 5 luật allow tên cũ và giữ các luật khác; thêm 2 test.
- Kiểm tra: `bunx tsc --noEmit` đạt. `bun test` lần đầu 1494/1500 đạt; 6 ca đỏ đều do đo thời gian hoặc chập chờn (latency, ingest perf, read-caps, sessions 100 ms, ensureServer, FLUSH_MS race). Chạy lại 6 file đó: bản đổi 110/110 đạt; bản gốc (stash) 107/110, đỏ 3 ca latency và FLUSH_MS.
- Rủi ro: máy đã cài tên cũ phải cài lại plugin; phiên đang mở vẫn thấy tool tên cũ đến khi khởi động lại.
- Viết review.md (tự review, 2 Nit); chờ Hai xác nhận 0.6.0.
- Hai xác nhận lên 0.6.0; review.md cập nhật Verdict.
- approvals.spec và approvals.plan: change gọn, Design và Plan nằm trong progress.md, Hai bảo làm ngay khi duyệt intent.
- init: `claudeSettingsPath` (CLAUDE_SETTINGS_PATH → $CLAUDE_CONFIG_DIR/settings.json → ~/.claude/settings.json); chạy lại khi hub đã khởi tạo thì giữ hub, token và chỉ cập nhật quyền (`AlreadyInitialized`). Thêm 2 test; cập nhật AGENTS.md, docs/local-run.md.
- Kiểm tra: tsc đạt; `bun test` 1499/1502, 3 ca đỏ do máy bận (2 latency, 1 CLI subprocess vượt 5 s); chạy riêng tests/server-submissions.test.ts 6/6 đạt.
- Còn: hook plugin (bash-rules, sandbox-config, hub_doctor) vẫn chỉ đọc ~/.claude/settings.json, chưa theo CLAUDE_CONFIG_DIR.
