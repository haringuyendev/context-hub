---
change: 2026-11-29-hub-find-ranking
title: hub find nhanh hơn và xếp kết quả đúng hơn, vẫn trên FTS5
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-29 }
links: {}
---
## Log

### 2026-11-29 — Hai + Claude (intent accepted)
- Spike đo tìm kiếm trên DB thật (chỉ đọc): find qua MCP 600–1100 ms; symbol FTS lặp theo repo ~225 ms (gộp ~15 ms); snippet chunk_fts không giới hạn 138–221 ms; bước flow ~105 ms; chất lượng 15 câu: vị trí 1 đúng 1/15, top-5 đúng 6/15.
- Hai chốt giữ FTS5, không làm Tantivy (mục tri thức search-engine-direction). Hai duyệt intent kèm các giả định: mục tiêu p95 server ≤ 150 ms, top-5 ≥ 12/15 (chốt ở spec); hub_search chỉ nhận phần tăng tốc; đổi thứ tự items không phá agent.
