---
change: 2026-11-16-agent-memory-hub
title: Agent tự nhớ repo qua context hub
owner: Hai
stage: plan
next: ai-native-sdlc:plan → plan.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-16 }
  spec: { by: Hai, at: 2026-11-16 }
links: {}
---
## Log

### 2026-11-16 — Hai + Claude
Phỏng vấn 5 câu, viết intent.md bản draft. Hai duyệt. Chuyển sang spec. Trước đó đã tham khảo repo context-mode (mẫu hook tự đẩy context, bảng adapter nhiều agent) và thống nhất giữ SQLite, chưa dùng vector DB, Postgres hay Rust.

### 2026-11-16 — Hai + Claude (spec)
Hai chọn bỏ qua phỏng vấn spec. Viết spec.md bản draft (R1–R24) dựa trên code nhánh `change/shared-context-hub` tại f178350; đã thử hook git trên repo tạm (fetch + reset --hard không kích hoạt hook nào). Builder check một vòng: 5 câu hỏi, đều tự quyết và ghi nhãn "Claude quyết" trong spec. Hai duyệt spec, kèm mặc định: xử lý xong nhánh nền trước khi build. Chuyển sang plan. Rủi ro: nhánh nền chưa tích hợp; giả định về hook Claude Code chưa kiểm chứng.
