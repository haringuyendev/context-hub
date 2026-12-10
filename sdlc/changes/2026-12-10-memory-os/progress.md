---
change: 2026-12-10-memory-os
title: Memory OS thay cho Context Hub (repo mới, Rust)
owner: Hai
stage: plan
risk: critical
next: ai-native-sdlc:plan → plan.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-10 }
  spec: { by: Hai, at: 2026-12-10 }
links: {}
---
## Log

### 2026-12-10 — Hai + Claude
- Đã làm: đọc đặc tả Memory OS v1.0 và đề xuất v1.1 embedding-free, đối chiếu với `hub/crates/store`, viết intent.md. Hai duyệt intent.
- Quyết định của Hai: thay toàn bộ ctxhub; viết bằng Rust, một binary; làm trong repo mới với DB mới; không phụ thuộc embedding.
- Còn mở (mang sang spec): tên và vị trí repo mới; LLM nằm ở agent hay server; cách đo chất lượng tìm kiếm; danh sách tool MCP; xử lý các change đang mở của hub cũ.

### 2026-12-10 — Hai + Claude (spec)
- Viết spec.md (architectural, risk critical), builder check 9 câu: 7 câu Claude tự quyết (session là scope; episode nằm trong namespace dự án; API event để M5; cấp grant khi cài; candidate chỉ tác giả và người duyệt thấy; DELETE là retract, forget là xóa vật lý), 2 câu Hai quyết.
- Hai quyết: thay hẳn ctxhub, hệ thống riêng, không mang thiết kế ctxhub sang; server local 127.0.0.1; nghiệm thu bằng Claude Code nhưng thiết kế cho mọi agent (lõi hook và adapter, MCP chung).
- A1–A6 và RPO 24h/RTO 1h: Hai xác nhận khi duyệt spec. Spec accepted.
- Tiếp theo: plan.md; repo mới `~/Workspace/memory-os` chưa tạo.
