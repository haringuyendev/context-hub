---
change: 2026-11-30-any-repo-any-language
title: Hub dùng được cho mọi repo, mọi ngôn ngữ
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-30 }
links: {}
---
## Log
### 2026-11-30 — Hai + Claude
- Kiểm tra hub Rust: build, test (1680 pass, 0 fail), clippy sạch. Đo độ trễ trên hub local: `fast_search` toàn project medviet 8–73 s; mode `symbol` trả rỗng trên repo không phải his-server.
- Khảo sát indexer, store, DB; viết intent.md bản nháp. Chưa commit, chờ Hai duyệt.
- Hai duyệt intent (giữ các giả định trong Open questions làm mặc định cho spec).
