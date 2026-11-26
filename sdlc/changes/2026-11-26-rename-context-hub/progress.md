---
change: 2026-11-26-rename-context-hub
title: Đổi tên plugin medviet-context-hub thành context-hub
owner: Hai
stage: build
next: build theo kế hoạch ngắn bên dưới → verify → commit
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-26 }
links: {}
---
## Design
- Tên plugin `context-hub` (kebab-case) trong `plugin/.claude-plugin/plugin.json` và `.claude-plugin/marketplace.json`; tiền tố tool thành `mcp__plugin_context-hub_context-hub__`.
- `src/allow-run-tool.ts`: `init` thêm 5 tool theo tên mới và bỏ đúng 5 luật allow mà init cũ đã thêm với tên `medviet-context-hub`. Các luật khác giữ nguyên, kể cả `hub_run` cũ.
- `hub_doctor` kiểm `enabledPlugins` theo `context-hub@`.
- Desktop: `name` `context-hub`, `display_name` "Context Hub", mô tả trung tính, file `context-hub.mcpb`.
- Tăng phiên bản 0.5.0 → 0.6.0 (đổi tên phá vỡ: phải cài lại plugin).

## Plan
- [ ] Đổi tên trong manifest, hằng số tool, doctor, post-commit, README, desktop
- [ ] Bỏ luật allow tên cũ trong allowRunTool, thêm test
- [ ] Đổi khẳng định tên trong test
- [ ] bunx tsc --noEmit, bun test

## Log
### 2026-11-26 — Hai + Claude
- Intent được Hai duyệt.
