---
change: 2026-11-30-any-repo-any-language
title: Hub dùng được cho mọi repo, mọi ngôn ngữ
owner: Hai
stage: plan
next: ai-native-sdlc:plan → plan.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-30 }
  spec: { by: Hai, at: 2026-11-30 }
links: {}
---
## Log
### 2026-11-30 — Hai + Claude
- Kiểm tra hub Rust: build, test (1680 pass, 0 fail), clippy sạch. Đo độ trễ trên hub local: `fast_search` toàn project medviet 8–73 s; mode `symbol` trả rỗng trên repo không phải his-server.
- Khảo sát indexer, store, DB; viết intent.md bản nháp. Chưa commit, chờ Hai duyệt.
- Hai duyệt intent (giữ các giả định trong Open questions làm mặc định cho spec).
- Viết spec.md (R1–R14, R7b); builder check nêu 2 điểm (regex MedViet đã lưu tự động khi ghi danh; 5 chỗ dùng config() toàn cục), em tự quyết cả 2 (quyết định 6–7). Chưa commit, chờ Hai duyệt.
- Hai duyệt spec.
