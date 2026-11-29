---
change: 2026-11-26-context-hub-rust-port
title: Context Hub hiện tại viết lại bằng Rust
owner: Hai
stage: done
next: — (xong). Hai cài lại plugin 1.0.0 trong Claude Code; quyết dòng 7 review.md (phiên bản)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-26 }
  spec: { by: Hai, at: 2026-11-27 }
  plan: { by: Hai, at: 2026-11-27, method: subagent-driven }
  review: { by: Hai, at: 2026-11-29 }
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

### 2026-11-29 — Hai + Claude (dọn ổ đĩa, không đổi code)
- Hai cho dọn ổ: đã chạy `cargo clean` trong `hub/` (xóa 49 GB `target/`). Không sửa code, không commit, không đổi tiến độ task.
- Rủi ro: lần `cargo build`/`test --release` kế tiếp ở Task 33 sẽ build lại từ đầu. `next` giữ nguyên.

### 2026-11-29 — Hai + Claude (build, Task 19–32; dừng trước Task 33)
- Task 19–32 complete, review clean sau fix round (commit baabb26..7880123): CLI indexer + post-commit (19), plugin lõi (20), hook 8 sự kiện + Stop (21, chia 2 lượt), ensure_server (22), sandbox + kho output (23), hub_exec/hub_batch + SDK (24), 7 tool cục bộ còn lại (25), cầu nối MCP stdio (26), nhóm A chạy với binary + test độ trễ (27), gói cài Codex/Antigravity/plugin (28), framework Python/Java/Rust (29–31), so his-server (32).
- **R22 đạt** trên his-server @3fff67109: `parity: ok`, endpoint 517/517, handler 132/132, entity 197/197, flow 3468/3468. Thông tin thêm: Rust 12,7 s, đỉnh 296 MB; Bun 16,7 s, đỉnh 992 MB. his-server không bị ghi gì (cache và output để ở scratchpad).
- Nhóm A với binary: 52 pass, 0 fail. Độ trễ hook p95 (bản --release, hub có index thật) từ 23 đến 94 ms, ngưỡng 300 ms.
- Ruling chính (đủ trong ledger): template post-commit của Rust tách riêng, `plugin/bin/post-commit` của Bun giữ nguyên tới Task 33; test plugin-tool chuyển sang Task 21; 4 file nhóm A chỉ đổi dòng khởi chạy qua `hubCommand`, không đổi khẳng định; một ca multi_repo đổi khẳng định vì bản Rust che secret ngay trong tiến trình (cần Hai xem); sync `hub.read`/`hub.search` chạy trong tiến trình (worker + Atomics); template ghi chú có bản dự phòng trong `CTXHUB_CONFIG_DIR/templates`; khóa cache parse gồm cả hash query tree-sitter; test RSS bridge chỉ ghi số đo (theo quyết định R29 của Hai).
- Còn lại: Task 33 (đổi bản, cần Hai có mặt), cargo fmt, chạy test thời gian bằng --release lúc máy rảnh, review cuối toàn nhánh, finish.
- Rủi ro: lần chạy thật đầu tiên của `codex app-server` và `agy` (lệnh MCP tương đối `./ctxhub`) chưa thử; `tests/bench-seed.test.ts` còn import `src/`, phải xử lý trước khi gỡ Bun.
- Kiểm toàn nhánh @8f0a8f5: build release + clippy sạch; `cargo test --workspace` 1625 pass, 9 đỏ khi load avg ~77 (bridge, codex_adapter, frame, server), chạy lại riêng đều xanh; nhóm A + data-format với `CTXHUB_BIN` 67 pass, 0 fail. Code Bun không bị đổi (`git diff 53dfe84..HEAD -- src engine plugin codex antigravity` rỗng). Ổ đĩa từng đầy, đã xóa `hub/target/debug/incremental`.

### 2026-11-29 — Hai + Claude (build, Task 33)
- Hai duyệt làm Task 33 ("oke, triển khai đi em"). Chia 2 phần, mỗi phần review clean sau fix round (3deed14..21eeb97), rồi `cargo fmt` (5e93d41).
- Phần A: sửa test để lại tiến trình `ctxhub serve` (đã tắt ~140 tiến trình thừa); bench-seed chạy với binary; data-format giữ 1 ca (các ca khác có bản Rust); fixture tools/list và tool cục bộ lấy lại từ Bun khớp từng byte; `bench/perf.ts`; số đo Bun (`perf-bun.json`). Migrate thử trên bản sao bắt được lỗi: ghi chú/tài liệu/tri thức sau migrate không tìm được (chunk thiếu `submission_id`) — đã sửa, diễn tập lại khớp Bun.
- Phần B: tag `v0.6.0-bun` (chỉ ở máy, trên e3bcad6); plugin 1.0.0 gọi `bin/ctxhub`; gỡ `src/`, `engine/`, TS của plugin, 2 trình cài TS, 94 test nhóm B; tài liệu và `sdlc/config.json` theo binary; `perf-report.md`. Sửa thêm: setup/enroll nhận đúng hook do Bun cài và đổi sang hook Rust (enroll chỉ khi có `--git-hooks`, hook trỏ `~/.local/bin/ctxhub`); session start treo 1,7 s do ingest giữ writer — handoff đọc qua read pool, log/usage ghi hoãn, summary nhanh hơn, thêm index `node` (p95 session start 1718 → ~400 ms; `hub` symbol 64 → 1,6 ms).
- Kiểm cuối @5e93d41: `cargo test --workspace` 1647 pass / 0 fail / 6 ignored, clippy sạch, build arm64 + x64, `bun test` nhóm A 124 pass.
- **Sự cố:** implementer chạy `ctxhub index enroll` mới lên repo his-server thật, ghi đè 3 hook (post-commit, post-merge, post-rewrite) sang bản Rust. Claude đã trả cả 3 về hook Bun (bun + `engine/cli.ts` của checkout chính). Hai nên xem lại 3 file trong `~/MedViet/Backend/his-server/.git/hooks/`.
- Ruling: migrate hub thật dời sang finish (plugin 0.6.0 đang cài sẽ bật lại server Bun trên DB đã đổi schema); `plugin/bin/ctxhub` không commit.
- Còn lại: R29 chưa đạt ở `hub` find 568 ms / impact 84 ms (mục tiêu 50), RSS server rảnh 47 MB (mục tiêu 40); ingest vẫn một transaction dài (ghi session record chờ 4–6 s trên his-server). Review cuối, finish.
- Đã ghi thêm: `~/.local/bin/ctxhub` (bản build này, Hai cho phép trong Task 33).

### 2026-11-29 — Hai + Claude (review cuối)
- Review toàn nhánh 53dfe84..d27cc7d (opus, một reviewer): With fixes. 3 Important (serve mở hub Bun chưa migrate; chạy lại migrate xóa discovery graph; luật Bash bỏ qua CLAUDE_CONFIG_DIR), 4 Nit. Chi tiết ở review.md.
- Tiếp: fix-review, rồi finish cùng Hai.
- Fix-review: sửa 6/7 dòng review.md (00ea0cc..f0f26de): serve và ensure_server từ chối hub Bun chưa migrate, migrate giữ server.lock + dò /health; chạy lại migrate giữ discovery graph; luật Bash đọc mọi file settings (kể cả CLAUDE_CONFIG_DIR); codex install trỏ ~/.local/bin/ctxhub; sửa chữ plan/spec. `cargo test --workspace` 1656 pass, `bun test` 124 pass. Dòng 7 (phiên bản) chờ Hai.

### 2026-11-29 — Hai + Claude (finish: merge local, đổi bản)
- Hai chọn merge vào master tại máy. Merge fast-forward (53dfe84..6b05629) trên checkout chính; test kết quả merge: `cargo test --workspace` 1655/1656 lần đầu — 1 ca đỏ vì đọc `.DS_Store` của Finder trong checkout chính; sửa helper test bỏ qua file ẩn (commit test(server)…), chạy lại ca đó xanh; `bun test` nhóm A 124 pass.
- Đổi bản trên máy thật: `ctxhub install plugin` (plugin/bin/ctxhub, ~/.local/bin/ctxhub); dừng server Bun (pid 3694, cổng 7777); `ctxhub admin backup ~/.ctxhub/backup-2026-11-29-rust-cutover.tar.gz` (173 MB, 0600); `ctxhub admin migrate`: giữ 14 bảng người dùng, chuyển 71.370 nút khám phá, nạp lại 70 submission; bản sao trước migrate ở `~/.ctxhub/data/backup-20261129T045200185Z`.
- config.json: `install_dir` → `~/.local/bin` (bản Rust chạy `<install_dir>/ctxhub` cho job index). Server Rust bật qua hook session start (pid 60353, ~60 MB RSS); `/health` ok, `hub_search` ghi chú, `hub` find, `hub_state` his-server trả lời đúng.
- Hook git của 20 repo medviet (post-commit, post-merge, post-rewrite) đổi sang mẫu Rust trỏ `~/.local/bin/ctxhub`; chỉ đổi file có dấu Context Hub; nhiều hook cũ trỏ worktree agent-memory-hub đã xóa (vốn đã hỏng).
- Còn cho Hai: cài lại/cập nhật plugin context-hub 1.0.0 trong Claude Code (marketplace thư mục `~/Workspace/context_hub`) rồi mở phiên mới; quyết dòng 7 review.md; xác nhận ca multi_repo đổi khẳng định; worktree `.claude/worktrees/context-hub-rust-port` và nhánh giữ lại (host quản lý), xóa khi không cần.
- Rulings I made và các minor để sau: đầy đủ trong `.ai-sdlc/sdd/2026-11-26-context-hub-rust-port/ledger.md` (worktree) và các mục Log ở trên; tóm tắt: R29 chưa đạt ở hub find/impact và RSS server; ingest còn một transaction dài; test luật Bash đọc CLAUDE_CONFIG_DIR thật; spec Design dòng ~139 còn ghi format "2"; install antigravity còn ghi current_exe().

