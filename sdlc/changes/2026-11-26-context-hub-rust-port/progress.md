---
change: 2026-11-26-context-hub-rust-port
title: Context Hub hiện tại viết lại bằng Rust
owner: Hai
stage: build
next: build tiếp Task 19 (WIP 603c0ad, chưa review) rồi Task 20–33 — ai-native-sdlc:build
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-26 }
  spec: { by: Hai, at: 2026-11-27 }
  plan: { by: Hai, at: 2026-11-27, method: subagent-driven }
links: {}
---
## Log

### 2026-11-26 — Hai + Claude (intent accepted)
- Đo nhanh bản Bun: server ~79 MB RSS (có 2 tiến trình server chạy song song), mcp-bridge ~18 MB × 6, khởi động bun 40–60 ms mỗi hook.
- Viết intent: port 1:1 sang Rust và giữ nguyên contract; index mọi ngôn ngữ qua tree-sitter, bộ trích framework chạy chồng lên; một đồ thị chung; index tăng dần; vẫn nhận graph.json của Graphify. Dùng cho cá nhân; tham khảo Graphify/GitNexus, không chép mã.
- Hai duyệt intent. Change 2026-11-16-context-hub-rust chuyển sang dropped.
- Giả định mang sang spec: giữ SQLite; macOS trước; hub_exec vẫn gọi bun/node; bench giữ TS; desktop không port. Còn mở: cách phân phối binary, ngôn ngữ ưu tiên, thứ tự các mốc.

### 2026-11-27 — Hai + Claude (spec accepted)
- Viết spec.md: R1–R35, mốc M0–M5. Builder check một vòng, 5 câu hỏi. Claude tự trả lời 3 câu (đường dẫn his-server; chuyển thẳng bảng fs_* khi migrate; test cũ thắng khi kết quả khác thiết kế mới) và hỏi Hai 2 câu.
- Hai: đồng ý viết lại 96 test hộp trắng thành cargo test, giữ ca và dữ liệu vào/ra, có bảng ánh xạ, xóa bản TS ở M5. Hiệu năng (R29) đo và báo cáo sau khi xong, không phải điều kiện chuyển; điều kiện chuyển chỉ còn R22.
- Hai duyệt spec. Tiếp theo: plan.
- Rủi ro: phạm vi lớn; rmcp HTTP + bearer, crate PDF, grammar tree-sitter chưa kiểm chứng.

### 2026-11-27 — Hai + Claude (plan accepted)
- Viết plan.md: 33 task theo M0–M5, bảng ánh xạ test (nhóm A giữ TS chạy với CTXHUB_BIN; nhóm B chuyển sang cargo test), Proof cho R1–R35, Review Focus 5 mục kèm test ghim.
- Đổi so với spec: giữ FORMAT_VERSION "1" (tests/data-format.test.ts khẳng định "1", test thắng); trường mới là tùy chọn. Hai không phản đối khi duyệt plan.
- Hai trả lời "subagents em nhé" cho câu hỏi duyệt plan + chọn cách thực thi; Claude hiểu là duyệt plan, cách thực thi Subagent-driven (implementer Sonnet như các change trước).
- Tiếp theo: worktree rồi build từ Task 1.

### 2026-11-27 — Hai + Claude (worktree)
- Worktree: `.claude/worktrees/context-hub-rust-port`, nhánh `change/2026-11-26-context-hub-rust-port` (tách từ `53dfe84`, master local đang đi trước origin 4 commit).
- Baseline `bun test`: 1484 pass, 15 fail / 1504 test, 111 file (661 s). 15 ca đỏ gần hết là ca giới hạn thời gian (p95 hook, latency, "dưới 2 s", resolve nhanh), lúc máy đang có tải khác; còn `a deny and a replace report their sizes` và `admin candidate CLI` chưa rõ có do thời gian không. Chờ Hai quyết đi tiếp hay xem trước.

### 2026-11-27 — Hai + Claude (build, Task 1–13)
- Subagent-driven (implementer Sonnet, reviewer Sonnet/Opus). Task 1–13 complete, review clean sau fix round; commit từ 171048e tới 9e3d557 trên nhánh change/2026-11-26-context-hub-rust-port.
- Ruling chính (đầy đủ trong ledger): test TS thắng; chunk thêm origin + submission_id; community thêm attrs; discovery key "discovery:"; Reingest có skip_discovery; code community là node kind community; FTS theo loại thay hệ số scale; helper thuần chuyển sang core; dùng crate cho sha1/hmac/base64/chrono; test giới hạn thời gian giữ ngưỡng TS ở --release.
- Đang dở: Task 14 đang chạy; còn Task 15–33.
- Rủi ro: máy tải rất cao (load avg ~400) làm test thời gian đỏ; thứ hạng search cần kiểm trên his-server (R22/R35).

### 2026-11-27 — Hai + Claude (build, Task 14)
- Task 14 complete (9ad5bbd..3c85db2): knowledge, notes, sessions, handoff, candidates, memory. Review Opus bắt lỗi tri thức migrate không tìm được; đã sửa và có test.
- Đang dở: Task 15 đang chạy; còn Task 16–33 (19 task tính cả 15).
- Rủi ro: như mục trước (tải máy, thứ hạng cần kiểm trên his-server).

### 2026-11-27 — Hai + Claude (build, Task 15–18, tạm dừng ở Task 19)
- Task 15–18 complete, review clean sau fix round: tool hub/fast_search/feature search/hint (51dcfec..2540cd7), REST + auth + body limits (7e0f1a7..f762804), /mcp viết tay trên axum với 15 tool khớp tools/list của Bun (1396d1b), admin/init/backup (7f0b208..baabb26).
- Ruling chính: thứ hạng search khớp Bun (FTS symbol chỉ name+text); synthetic fixture giữ dữ liệu TS, ingest gộp symbol đồ thị vào symbol index; mode feature vẫn tính từ đồ thị (test thắng R26); FORMAT_VERSION giữ "1"; giữ quyền file settings/token.
- Hai yêu cầu tạm dừng khi Task 19 (CLI indexer, post-commit) đang làm: đã dừng implementer, lưu phần dở vào commit WIP 603c0ad (chưa review, chưa chạy test).
- Còn lại: Task 19 (tiếp từ WIP), 20–33. Ledger: .ai-sdlc/sdd/2026-11-26-context-hub-rust-port/ledger.md.
- Rủi ro: máy tải rất cao; test giới hạn thời gian cần chạy lại --release lúc máy rảnh.
