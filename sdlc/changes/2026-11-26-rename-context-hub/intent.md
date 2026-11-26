# Intent: Đổi tên plugin medviet-context-hub thành context-hub
Author: Hai (owner). Status: accepted (Hai, 2026-11-26). Source: idea.

## Problem
Plugin Claude Code đang tên `medviet-context-hub`, "nhìn kỳ quá" (lời Hai). Hai muốn Context Hub phục vụ mọi repo, mọi ngôn ngữ, nên tên không nên gắn với MedViet. Tên cũ hiện ở lệnh cài đặt (`claude plugin install medviet-context-hub@context-hub`), tên tool MCP người dùng thấy (`mcp__plugin_medviet-context-hub_context-hub__*`) và tên skill (`medviet-context-hub:ask`, …).

## Proposed outcome
- Plugin tên `context-hub`: cài bằng `claude plugin install context-hub@context-hub`, skill hiện là `context-hub:ask`, `context-hub:index`, … và tool là `mcp__plugin_context-hub_context-hub__*`.
- Máy đã cài tên cũ chuyển sang tên mới mà không phải sửa tay `settings.json`: `bun src/admin.ts init` thêm luật allow theo tên mới và bỏ luật allow mang tên cũ.
- `hub_doctor` kiểm tra plugin theo tên mới.
- Build, test đều xanh.

## Affected users and systems
- Dev và BA đang dùng plugin trong Claude Code: phải cài lại plugin theo tên mới.
- `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, các hằng số tên tool ở `plugin/core/sandbox-policy.ts`, `plugin/core/events/sandbox.ts`, `plugin/core/tools/ops.ts`, `src/allow-run-tool.ts`, `plugin/bin/post-commit`, `README.md`.
- Gói Claude Desktop: `desktop/manifest.json` (name, display_name "MedViet Context Hub", description), `desktop/build.sh`, `desktop/README.md`.
- 7 file test khẳng định tên cũ.

## Current system
- Đã kiểm tra: tên cũ xuất hiện ở 24 file ngoài `sdlc/changes/` (rg `medviet-context-hub`). Marketplace đã tên `context-hub`, MCP server trong plugin đã tên `context-hub`; chỉ tên plugin là `medviet-context-hub`.
- `src/allow-run-tool.ts` đã có cơ chế bỏ một luật allow cũ (`hub_run` từ 0.3.0, xem `tests/server-admin-init.test.ts:12`). Có thể mở rộng cơ chế này cho tên plugin cũ.
- Code của hub (project `medviet`, repo của MedViet) là dữ liệu, không nằm trong phạm vi đổi tên.

## Constraints
- Tên plugin Claude Code phải ở dạng kebab-case, nên viết `context-hub` chứ không phải `context_hub` (giả định, cần kiểm lại với tài liệu Claude Code).
- `plugin/` không import gì ngoài `plugin/`.
- Các test đang khẳng định tên cũ phải đổi khẳng định sang tên mới. Đây là đổi khẳng định có chủ đích, khác với việc sửa test cho xanh, nên cần Hai đồng ý.

## Open questions
Đã chốt với Hai ngày 2026-11-26 ("oke, chốt á em"):
- Đổi `display_name` và mô tả của gói Desktop sang tên trung tính.
- Giữ `author: MedViet`.
- Không sửa tài liệu cũ trong `sdlc/changes/`; không đổi project `medviet` trên hub.
- Được đổi khẳng định tên cũ trong test sang tên mới.
