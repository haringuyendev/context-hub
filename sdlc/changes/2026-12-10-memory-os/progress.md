---
change: 2026-12-10-memory-os
title: Memory OS thay cho Context Hub (repo mới, Rust)
owner: Hai
stage: spec
risk:
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-10 }
links: {}
---
## Log

### 2026-12-10 — Hai + Claude
- Đã làm: đọc đặc tả Memory OS v1.0 và đề xuất v1.1 embedding-free, đối chiếu với `hub/crates/store`, viết intent.md. Hai duyệt intent.
- Quyết định của Hai: thay toàn bộ ctxhub; viết bằng Rust, một binary; làm trong repo mới với DB mới; không phụ thuộc embedding.
- Còn mở (mang sang spec): tên và vị trí repo mới; LLM nằm ở agent hay server; cách đo chất lượng tìm kiếm; danh sách tool MCP; xử lý các change đang mở của hub cũ.
