---
change: 2026-11-30-any-repo-any-language
title: Hub dùng được cho mọi repo, mọi ngôn ngữ
owner: Hai
stage: review
next: ai-native-sdlc:fix-review (F1, F2 Important; F3–F5 Nit) → finish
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

### 2026-12-01 — Hai + Claude
- Build xong 8/8 task, mỗi task qua review riêng. Rulings và các minor hoãn nằm trong ledger `.ai-sdlc/sdd/2026-11-30-any-repo-any-language/ledger.md`; build log sẽ tổng hợp sau fix-review.
  - **fast_search** (Task 1–2: 8f8a01e, f6d16bc, f182e42, 265b6a0). Đo trên bản copy DB thật, cổng riêng, binary nhánh, cache lạnh:
    - p95 toàn project từ 5,8–36,5 s xuống 59–664 ms.
    - Khi có repo: 36 ms.
    - Seed trùng mốc gốc 3/3 mỗi truy vấn; 9/9 khi có repo.
    - Số lệnh MATCH cho 30 repo từ 48 còn 6.
  - **Symbol cho mọi convention** (Task 3: 12f75e2). Fixture mini-his giữ nguyên (29, 4, 3, 2, 1, 2, 8). Index context-hub gzip tăng từ 1.240.713 lên 1.422.566 byte (+14,7%).
  - **Task 4** (15a1d30, b167805): reason `index_without_signatures` kèm gợi ý chạy `ctxhub index run`.
  - **Task 5** (220813d): mặc định convention là generic, không còn ngoại lệ his-server; fixture mini-his tự khai báo his-server. 5 assert test mã hoá mặc định cũ được cập nhật theo R5, cần Hai xác nhận.
  - **Task 6** (61afb3f, 166a1da): feature_regex mặc định `""` (tắt), his-server là preset. Ghi danh lại mà không khai báo regex thì giữ regex đã lưu. 3 assert và dữ liệu test cập nhật theo R6, cần Hai xác nhận.
  - **Task 7** (6b5b715): server lấy regex theo repo/project, bỏ `common::config()`. Sửa setup của 19 test để khai báo his-server; không đổi assert nào.
  - **Task 8** (31466d8): nghiệm thu trên bản copy.
    - `ensure_server` → `server.rs:131`, có caller.
    - `M02F00720` → `no_feature_regex`.
    - `ctxhub.json` của repo tắt mã tính năng; tài liệu đã cập nhật.
    - `cargo test` 1715 pass, 0 fail; clippy sạch.
- Review toàn nhánh (Opus): With fixes.
  - 2 Important: ghi danh lại và `setup` ghi generic đè lên convention his-server đã lưu.
  - 3 Nit, cộng 1 nit chỉ ghi số đếm.
  - Đã ghi review.md.
