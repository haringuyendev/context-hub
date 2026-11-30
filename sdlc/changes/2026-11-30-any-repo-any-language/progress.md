---
change: 2026-11-30-any-repo-any-language
title: Hub dùng được cho mọi repo, mọi ngôn ngữ
owner: Hai
stage: build
next: build Task 2 → 8 (ledger .ai-sdlc/sdd/2026-11-30-any-repo-any-language/ledger.md)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-30 }
  spec: { by: Hai, at: 2026-11-30 }
  plan: { by: Hai, at: 2026-11-30 }
links: {}
---
## Log
### 2026-11-30 — Hai + Claude
- Kiểm tra hub Rust: build, test (1680 pass, 0 fail), clippy sạch. Đo độ trễ trên hub local: `fast_search` toàn project medviet 8–73 s; mode `symbol` trả rỗng trên repo không phải his-server.
- Khảo sát indexer, store, DB; viết intent.md bản nháp. Chưa commit, chờ Hai duyệt.
- Hai duyệt intent (giữ các giả định trong Open questions làm mặc định cho spec).
- Viết spec.md (R1–R14, R7b); builder check nêu 2 điểm (regex MedViet đã lưu tự động khi ghi danh; 5 chỗ dùng config() toàn cục), em tự quyết cả 2 (quyết định 6–7). Chưa commit, chờ Hai duyệt.
- Hai duyệt spec.
- Viết plan.md (8 task, thứ tự C → A → B → nghiệm thu). Phát hiện: fixture mini-his và langs/* không có ctxhub.json, đang dựa vào mặc định his-server; đề xuất nhận his-server theo bố cục HIS.API/ + HIS.Server/ (lệch R5, chờ Hai duyệt). Chưa commit.
- Hai duyệt plan, chọn subagent-driven; bỏ mọi ngoại lệ his-server (theo tên/thư mục): mặc định luôn generic, fixture mini-his tự khai báo ctxhub.json. Đã sửa spec R5 và plan Task 5 theo đó.
- Worktree: .claude/worktrees/any-repo-any-language, nhánh change/2026-11-30-any-repo-any-language (từ ca79512). Baseline cargo test: 142 binary, 1680 pass, 0 fail.
- Build (subagent-driven): Task 1 complete (8f8a01e, review clean): test đếm MATCH (đỏ: 48 lệnh cho 30 repo, #[ignore]) + bench/fast-search-real.ts. Mốc trước khi sửa trên bản copy DB (cổng 7790): p95 toàn project 5,8–36,5 s, có repo 37 ms. Task 2 (gộp truy vấn fast_search) đang chạy. Rủi ro: số đo trên bản copy có cache lạnh khác hub thật.
