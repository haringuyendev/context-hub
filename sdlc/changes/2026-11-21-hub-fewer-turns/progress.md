---
change: 2026-11-21-hub-fewer-turns
title: Agent gom bước tra cứu vào một script để bớt lượt
owner: Hai
stage: build
next: ai-native-sdlc:build — vòng sửa 1 Task 3; rồi Task 4 đo lại; review toàn nhánh; finish
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-21 }
  spec: { by: Hai, at: 2026-11-21 }
  plan: { by: Hai, at: 2026-11-21 }
---

## Log

### 2026-11-21 — Hai + Claude
Viết intent: agent gom bước tra cứu vào một hub_exec dùng hub.* để bớt lượt (số đo: chi phí ~ số lượt; hub_exec 1/40 lượt). Hai chốt giữ hỏi quyền như context-mode. Hai duyệt. Còn mở cho spec: lệnh gộp sẵn (mode hub mới hay script mẫu), hook nhắc khi gọi hub lần 2.

### 2026-11-21 — Hai + Claude (spec)
spec.md R1–R9: hub mode feature + overview, mô tả/instructions/skill ask, không hook nhắc, đo lại theo số lượt. Builder check 8 câu, Claude tự quyết hết (ghi trong Design). Hai duyệt ("Duyệt spec, làm luôn nhé").

### 2026-11-21 — Hai + Claude (plan)
plan.md 4 task. Hai đã nói "làm luôn" khi duyệt spec, nên ghi duyệt plan và vào build (subagent-driven, implementer Sonnet như các change trước).

### 2026-11-21 — Hai + Claude (build)
- Worktree .claude/worktrees/hub-fewer-turns, nhánh change/hub-fewer-turns.
- Task 1 code fcd8075 (mode feature); review cần sửa: handler trùng tên làm mất callees không báo, test callees lỏng. Chờ Task 2 xong mới sửa.
- Task 2 (mode overview) đang chạy.
- 2026-11-21: Task 2 complete sau vòng sửa 1 (2bd5d20, fe58b58: overview lấy ảnh hưởng đủ tầng, chỉ danh sách hàm tầng 1; khớp risk với mode impact; suite 1470/0). Task 1 vòng sửa 1 đang chạy.
- 2026-11-21: Task 1 complete sau vòng sửa 1 (2ab31ef: handler trùng tên chọn theo repo hoặc báo bỏ qua; luồng tra theo mã tính năng). Task 3 đang chạy.
- 2026-11-21: Task 3 code c781a18 (mô tả/instructions/skill/AGENTS.md, test tốc độ, 0.5.0); review cần sửa: rút gọn instructions làm mất "dev được nêu trực tiếp" và giải thích hub_state, test tốc độ feature không kiểm kết quả. Ruling: nới giới hạn instructions 1024→1280. Vòng sửa 1 đang chạy.
