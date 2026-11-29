---
change: 2026-11-29-hub-batch-fast
title: hub_batch trả lỗi ngay và chạy song song lệnh độc lập
owner: Hai
stage: spec
next: ai-native-sdlc:spec → Design trong progress.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-29 }
links: {}
---
## Log

### 2026-11-29 — Hai + Claude (intent accepted)
- Mở change sau khi so hub_batch với agy-fast run_checks: thiếu đoạn trích lỗi, chỉ chạy lần lượt.
- Hai duyệt intent kèm các giả định: mặc định vẫn chạy lần lượt, song song khi agent yêu cầu; quỹ thời gian chung khi song song; 4/8 lệnh cùng lúc (chốt ở spec); lệnh chạy được chỉ trả exit_code; không thêm dependency.
