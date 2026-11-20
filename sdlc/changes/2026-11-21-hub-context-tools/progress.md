---
change: 2026-11-21-hub-context-tools
title: Viết lại bộ tool, hook, skill kiểu context-mode trong Context Hub
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-21 }
---

## Log

### 2026-11-21 — Hai + Claude
Viết intent: viết lại tool/hook/skill kiểu context-mode trong hub (trừ ctx_upgrade; gộp ctx_search vào hub_find_output; tool chạy script thay hub_run; thêm tra từng dòng kiểu ctx_resume; file/URL vào kho output cục bộ; dùng index code để tìm kiếm khôn hơn). Hai duyệt. Còn mở cho spec: một tool tìm gộp hay hai tool + xếp hạng.
