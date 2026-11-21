---
change: 2026-11-21-hub-fewer-turns
title: Agent gom bước tra cứu vào một script để bớt lượt
owner: Hai
stage: done
next: không còn (merge vào master). Follow-up: depth1 lật trang thay vì 10 + tổng; files/commits kèm tổng.
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-21 }
  spec: { by: Hai, at: 2026-11-21 }
  plan: { by: Hai, at: 2026-11-21 }
  review: { by: Hai, at: 2026-11-21 }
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

### 2026-11-21 — Hai + Claude (Task 4: đo lại)
`~/.ctxhub/bench/2026-11-21-tools3` (hub chạy code nhánh b976342; plugin nhánh; real = hub + context-mode 2.2.0; claude-fable-5-2, cùng model với 2026-11-21-tools2; 5 lượt/ô + làm nóng, xen kẽ). Cả hai cấu hình đều có hub mới (real cũng gọi feature/overview).

| câu (chỉ hub) | trước (tools2) | sau (tools3) |
|---|---|---|
| anh-huong | 25 lượt, ~390k đọc lại, $0,77 | **12 lượt** (2–20), ~268k, $0,74 (0,35–0,93) |
| dang-do | 10 lượt, $0,29 | 7 lượt, $0,16 |
| api | 10 lượt, $0,27 | 11 lượt, $0,29 |
| lich-su | 8 lượt, $0,20 | 10 lượt, $0,29 |
| lock-dev / log-exception / git-hot-file | $0,03 / $0,02 / $0,15 | $0,02 / $0,02 / $0,10 |
| **tổng 8 câu** | **$1,86** | **$1,71 (1,21–2,26)** |

- Agent tự dùng mode mới: ở cấu hình hub, câu anh-huong gọi feature/overview 12 lần trên 6 lượt, api 20 lần trên 5 lượt.
- anh-huong giảm số lượt trung vị từ 25 xuống 12 và token đọc lại khoảng 31%; chi phí trung vị gần như không đổi vì câu trả lời của mode gộp dài hơn và dao động lớn (0,35–0,93).
- Tổng chỉ hub giảm $1,86 → $1,71 (~8%); hub + context-mode cũng $1,71 vì cấu hình real dùng chung hub mới.
- R8 chỉ báo cáo: số lượt giảm rõ ở câu mục tiêu; chi phí giảm nhẹ.

### 2026-11-21 — Hai + Claude (review)
- Review toàn nhánh (Opus): With fixes — F1 cắt im lặng 10 mục; 4 Nit. Suite khi load ~17: 1475 pass/1 fail thời gian.

#### Bảng đầy đủ theo câu (chỉ hub, trung vị 5 lượt; sửa review F5)
| câu | lượt trước → sau | token đọc lại trước → sau |
|---|---|---|
| api | 10 → 11 | 174k → 204k |
| anh-huong | 25 → 13 | 390k → 271k |
| dang-do | 10 → 7 | 134k → 132k |
| lich-su | 8 → 10 | 111k → 136k |
| ngoai-le | 1 → 1 | 21k → 21k |
| lock-dev | 2 → 2 | 43k → 43k |
| log-exception | 2 → 2 | 43k → 43k |
| git-hot-file | 7 → 6 | 124k → 102k |
(trung vị tính lại thẳng từ `num_turns` của từng lượt nên anh-huong ra 13, bảng trên ghi 12 theo cột "rounds" của báo cáo bộ đo.)
- 2026-11-21: vòng sửa review cb2ab2c (F1–F4) + c88358d (tra callees nhẹ; feature 0,58–0,96 s trên hub thật). tsc sạch, 129 test liên quan pass; suite đầy đủ khi load 100–260: 14 fail thời gian, chạy riêng pass. Chờ Hai chọn ở menu finish.

### 2026-11-21 — Hai + Claude (finish)
- Hai chọn merge vào master và cài 0.5.0.
- Rulings I made:
  - Ruling: plan approval taken from Hai's 'Duyệt spec, làm luôn nhé' — he asked to proceed end to end — cost if wrong: Hai reviews plan.md after the fact.
  - Task 1: Ruling: fold in Minors — vague "unknown feature" assertion, stray find lines in test 3, flows typed unknown/no flows test — cheap — cost: small.
  - Task 2: Ruling: fold in Minors — ambiguous vs absent impact flag in file mode; skip fileHistory unless q looks like a path; target gets ref — cost: small. My Design wording "chỉ tầng 1" was ambiguous; reviewer's reading (symbol list only) is the spec intent.
  - Task 3: review Needs fixes — Important: instructions trim dropped 'dev được nêu trực tiếp' and hub_state parenthetical (restored on purpose in 99ce47e); feature speed test asserts nothing. Ruling: raise INSTRUCTIONS cap deliberately (1024→1280) rather than drop rules; add tests guarding both phrases — cost: ~250 bytes more per session start.
- Minor đã hoãn:
  - Task 1: minor (deferred): duplicate import; handler-order callee crowding.
  - Task 2: minor (deferred): empty-epistemic lower bound; codeScope called twice.
  - Task 2: minor (deferred): mixed ambiguous/absent in file mode keeps first failure; SOURCE_EXT matches Settings.Config-like symbols (cost only); paths with spaces / extensionless files not treated as files; no test for ambiguous file case.
  - Task 1: minor (deferred): file narrowing compares handler to controller file (duplicates in one repo always skipped, reported); tests rewritten after red run.
- Merge vào master tại 049e03d; trên master (load ~3): tsc sạch, 1484 pass/0 fail. Worktree và nhánh đã xóa. Plugin 0.4.1 → 0.5.0; hub khởi động lại bằng code master.
