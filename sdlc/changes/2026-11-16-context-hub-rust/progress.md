---
change: 2026-11-16-context-hub-rust
title: Context Hub bản Rust — phần core và plugin cho agent
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-16 }
links: {}
---
## Log

### 2026-11-16 — Hai + Claude
Đọc bộ đặc tả `context-hub-spec-rust-v1.1/` (README, 01, 02, 10). Hai chốt: bản Rust thay bản Bun, bỏ change `2026-11-16-agent-memory-hub`; làm phần core trước, chạy bằng plugin cho agent, dashboard làm sau. Viết intent.md bản draft, chưa duyệt. Chưa viết code, chưa commit. Chưa xong: Hai xác nhận giả định "phần core" = phase 0–4; change cũ chưa chuyển `dropped` (làm cùng commit duyệt intent). Rủi ro: phạm vi lớn (ước 4–7 tuần theo tài liệu 10), có thể cần tách tiếp ở bước spec.

### 2026-11-16 — Hai + Claude (intent accepted)
Hai duyệt intent với phạm vi phase 0–4 (foundation, core context, retrieval FTS + pgvector, MCP + skills + plugin Claude Code, proposal/approval); dashboard, ingestion file, hardening để sau. Chuyển change `2026-11-16-agent-memory-hub` sang `dropped`. Tiếp theo: spec. Rủi ro: phạm vi lớn, spec cần cân nhắc tách tiếp.
