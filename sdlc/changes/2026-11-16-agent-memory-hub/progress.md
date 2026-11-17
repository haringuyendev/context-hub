---
change: 2026-11-16-agent-memory-hub
title: Agent tự nhớ repo qua context hub
owner: Hai
stage: build
next: ai-native-sdlc:build — Task 9 fix round 1 (chờ implementer, rồi re-review từ dc38f3d), sau đó Task 10–15; chờ Hai quyết việc hỗ trợ thư mục không phải repo git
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

### 2026-11-16 — Hai + Claude (worktree sẵn sàng)
Hai quyết merge nhánh nền vào master (d32b619); change cũ đã done (0769120). Worktree `.claude/worktrees/agent-memory-hub`, nhánh `change/agent-memory-hub`, tách từ master 0769120. Baseline: 222 test pass, tsc sạch (đã `bun install` và `npm install --prefix desktop`). Chưa bắt đầu Task 1. Tiếp theo: ai-native-sdlc:build, Subagent-driven.

### 2026-11-16 — Hai + Claude (build, Task 1–6)
Build Subagent-driven, ledger tại `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md`.
- Xong và review sạch: Task 1 (9bc0e41, cả 9 mục hook đạt trên Claude Code 2.1.325), Task 2 (76770a7), Task 3 (7330fe1), Task 4 (3df5113 + sửa 203087e: tên repo duy nhất trong project), Task 5 (3e66a8d). Checkbox của 5 task này đã tick trong plan.md.
- Đang dở: Task 6 (4a60833) ở fix round 1, sửa 2 lỗi của `recall`: mã ticket/mã chức năng hub chưa biết làm tắt luật hai từ; gõ không dấu không khớp chữ `đ`. Sau khi sửa cần một lượt review lại.
- Số test hiện tại: 296 pass, tsc sạch (tại 4a60833).
- Còn lại: Task 7–15, rồi review toàn nhánh.
- Rủi ro: cách chạy "tắt hub" để đo token (Task 15) chưa được kiểm chứng riêng; hook cuối phiên chỉ có khoảng 1 giây nên Task 12 phải nộp ở tiến trình tách rời.

### 2026-11-16 — Hai + Claude (build tạm dừng ở Task 8)
- Xong và review sạch thêm: Task 6 (4a60833 + sửa 729f0be), Task 7 (5610c80 + sửa 06357b3; 5 khẳng định test cũ đổi theo R18/R19, plan chỉ nêu 3). Task 1–7 đã tick trong plan.md.
- Đang dở: Task 8 (9eac68b) ở fix round 1: `outboxFlush` vượt ngưỡng 2 giây, `startJournal` ghi đè nhật ký cũ, `dirtyFiles` đọc sai file đổi tên. Sửa xong cần một lượt review lại. Task 9–15 chưa bắt đầu.
- Số test: 336 pass, tsc sạch (tại 9eac68b).
- Dừng để hỏi Hai: Hai đưa bộ tài liệu `context-hub-spec-rust-v1.1/` (Rust + Axum + PostgreSQL + pgvector, đa tổ chức, agent đề xuất và người duyệt). Bộ này trái với spec đã duyệt của change này (SQLite, không Rust, không vector, một người dùng, ghi và đưa context tự động). Chưa dispatch task mới cho tới khi Hai chọn hướng.

### 2026-11-16 — Hai + Claude
- Đã làm: gửi Hai bảng đối chiếu giữa spec đang build và bộ tài liệu Rust v1.1, kèm 3 hướng đi; đang chờ Hai chọn.
- Commit: 2ee7eb7 (log tạm dừng). Không có commit code mới sau 9eac68b.
- Còn dở: subagent sửa Task 8 (fix round 1) đang chạy và có thay đổi chưa commit ở `plugin/core/journal.ts`, `tests/plugin-repo.test.ts`; không ai khác được đụng hai file này. Khi nó báo xong: chạy review lại rồi mới đánh dấu Task 8. Task 8 chưa tick trong plan.md vì chưa qua review.
- Rủi ro: nếu Hai chọn làm lại theo bộ Rust thì Task 9–15 không làm tiếp; nhánh `change/agent-memory-hub` giữ nguyên làm tham khảo.

### 2026-11-16 — Hai + Claude (dừng build)
- Hai yêu cầu "Dừng hẳn". Đã dừng lượt review lại của Task 8 đang chạy; không còn subagent nào chạy, cây làm việc sạch.
- Commit cuối: b02773c (sửa Task 8 fix round 1: ngưỡng 2 giây của `outboxFlush`, giữ nhật ký cũ, đọc đúng file đổi tên). 340 test pass, tsc sạch theo báo cáo của subagent; phần sửa này CHƯA qua review lại nên Task 8 chưa tick trong plan.md.
- Trạng thái: Task 1–7 xong và review sạch; Task 8 code xong, chưa review lại; Task 9–15 chưa bắt đầu. Chưa có review toàn nhánh. Nhánh `change/agent-memory-hub` và worktree giữ nguyên, chưa merge.
- Chưa rõ: "dừng hẳn" là bỏ change này để làm lại theo bộ tài liệu Rust v1.1, hay chỉ dừng làm việc. `stage` giữ `build` cho tới khi Hai nói rõ; nếu bỏ thì chuyển `dropped` qua ai-native-sdlc:finish.

### 2026-11-17 — Hai + Claude (làm tiếp)
- Hai quyết làm tiếp change này: "Anh muốn tiếp tục làm hướng cũ, mục tiêu là add vào bất cứ repo/folder nào cũng làm được!". Bỏ `blocked_by`. Change `2026-11-16-context-hub-rust` (bản Rust) đã build và review xong trên nhánh riêng, chưa merge; hai change không đụng file của nhau.
- Baseline tại c2ebe07: `bun test` 340 pass / 0 fail, `bunx tsc --noEmit` sạch.
- Điểm lệch với spec đã duyệt: R1/R3 phủ mọi repo git; thư mục không phải repo git hiện bị từ chối lúc ghi danh (mục lỗi trong spec). Mục tiêu "folder" của Hai cần sửa spec; chưa sửa, chờ Hai xác nhận.
- Tiếp theo: review lại Task 8 (9eac68b..b02773c), rồi Task 9.

### 2026-11-17 — Hai + Claude (build, Task 8–9)
- Task 8 qua review lại (fix round 1: cả 3 lỗi đã hết, không lỗi mới), đóng trong ledger và tick trong plan.md (e820904).
- Task 9 (khối context có giới hạn byte, việc của phiên): code ở dc38f3d, 353 test pass, tsc sạch. Review trả "Needs fixes" với 2 lỗi Important: gợi ý theo file thiếu mục "Quyết định và lý do" và ngày ghi (R15), lại thêm dòng commit không được yêu cầu; `dirtyFiles` ghi thư mục mới chưa track thành `dir/` thay vì từng file. Đã gửi lại implementer (fix round 1/5), đang chạy, chưa có kết quả. Task 9 chưa tick.
- Minor hoãn và điểm cần kiểm ở Task 10 ghi trong ledger (`.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md`).
- Còn dở: fix round 1 của Task 9 và re-review; Task 10–15; review cả nhánh.
- Rủi ro: mục tiêu "thư mục không phải repo git" của Hai chưa có trong spec, chưa được quyết; implementer Task 9 viết code trước test (đã ghi minor).
