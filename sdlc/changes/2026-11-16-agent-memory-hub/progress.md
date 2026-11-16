---
change: 2026-11-16-agent-memory-hub
title: Agent tự nhớ repo qua context hub
owner: Hai
stage: dropped
next: không còn; thay bằng change 2026-11-16-context-hub-rust
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-16 }
  spec: { by: Hai, at: 2026-11-16 }
  plan: { by: Hai, at: 2026-11-16, method: subagent-driven }
links: {}
---
## Log

### 2026-11-16 — Hai + Claude
Phỏng vấn 5 câu, viết intent.md bản draft. Hai duyệt. Chuyển sang spec. Trước đó đã tham khảo repo context-mode (mẫu hook tự đẩy context, bảng adapter nhiều agent) và thống nhất giữ SQLite, chưa dùng vector DB, Postgres hay Rust.

### 2026-11-16 — Hai + Claude (spec)
Hai chọn bỏ qua phỏng vấn spec. Viết spec.md bản draft (R1–R24) dựa trên code nhánh `change/shared-context-hub` tại f178350; đã thử hook git trên repo tạm (fetch + reset --hard không kích hoạt hook nào). Builder check một vòng: 5 câu hỏi, đều tự quyết và ghi nhãn "Claude quyết" trong spec. Hai duyệt spec, kèm mặc định: xử lý xong nhánh nền trước khi build. Chuyển sang plan. Rủi ro: nhánh nền chưa tích hợp; giả định về hook Claude Code chưa kiểm chứng.

### 2026-11-16 — Hai + Claude (plan)
Viết plan.md bản nháp: 15 task trên nền nhánh `change/shared-context-hub`. Task 1 kiểm chứng hook Claude Code trước khi viết code (tài liệu chính thức chỉ xác nhận được một phần). Hai duyệt plan, chọn Subagent-driven. Điểm cần Hai xác nhận: plugin cài từ bản checkout `context_hub` (cách hiểu R21); ba khẳng định test cũ phải đổi theo R18 và R21. Rủi ro: nhánh nền chưa tích hợp.

### 2026-11-16 — Hai + Claude (worktree)
Chưa tạo worktree: plan yêu cầu tách nhánh từ đầu `change/shared-context-hub` (f178350) sau khi change đó finish, mà nhánh đó chưa vào master (55 commit trước master, master trước nó 3 commit sdlc). Chờ Hai quyết: merge nhánh nền vào master rồi tách nhánh mới, hay tách chồng lên nhánh nền. Chưa viết dòng code nào cho change này.

### 2026-11-16 — Hai + Claude (dropped)
Hai quyết định bỏ change này: Context Hub được viết lại bằng Rust theo bộ đặc tả `context-hub-spec-rust-v1.1/` (change `2026-11-16-context-hub-rust`). Chưa có dòng code nào của change này; nhánh `change/agent-memory-hub` giữ nguyên, chưa xoá.
