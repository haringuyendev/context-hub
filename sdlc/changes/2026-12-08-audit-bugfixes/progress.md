---
change: 2026-12-08-audit-bugfixes
title: Sửa cụm lỗi P0–P2 sau rà soát, đồng bộ schema MCP và vệ sinh repo
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-08 }
links: {}
---
## Log

### 2026-12-08 — Hai + Antigravity
- Khởi tạo change `2026-12-08-audit-bugfixes` từ kết quả rà soát toàn diện Context Hub trên commit `9d43bde`.
- Phạm vi Hai chọn: sửa cụm lỗi P0–P2 (Antigravity `bridge`/`sandbox`, phình `refs.files` ở tra cứu file, thiếu đuôi file trong `SOURCE_EXT`, dòng `:0` ở endpoint ngoài C#, số liệu `hub_stats` và chẩn đoán `hub_doctor`), đồng bộ schema/mô tả MCP và vệ sinh repo; giữ bài toán xếp hạng & tốc độ FTS5 ở change `2026-11-29-hub-find-ranking`.
- Hai duyệt `intent.md`; chuyển `stage: spec`, bước kế tiếp viết `spec.md`.
