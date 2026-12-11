---
change: 2026-12-10-memory-os
title: Memory OS thay cho Context Hub (repo mới, Rust)
owner: Hai
stage: build
risk: critical
next: ai-native-sdlc:worktree → build (Subagent-driven) plan-m4.md trên memory-os
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-10 }
  spec: { by: Hai, at: 2026-12-10 }
  plan: { by: Hai, at: 2026-12-10 }
  plan_m2: { by: Hai, at: 2026-12-11 }
  plan_m3: { by: Hai, at: 2026-12-11 }
  plan_m4: { by: Hai, at: 2026-12-11 }
links: {}
---
## Log

### 2026-12-11 — Hai + Claude (đóng M3, soạn M4)
- Hai đồng ý: push nhánh sdlc này; fast-forward `main` memory-os lên 9ee0cec và push; xử lý hai điểm mở.
- Nit #3 review-m3 sửa ở memory-os dcbd835: installer ghi file tạm, fsync, rồi chỉ thay khi file vẫn đúng bản đã đọc, thử lại tối đa 5 lần. Thêm test summary namespace đứng đầu context (hành vi đã có, chỉ thiếu test). macOS: build release exit 0, test 117 pass 0 fail, Clippy exit 0.
- Soạn `plan-m4.md` (7 task) cho M4 Reliability, chờ Hai duyệt.

### 2026-12-11 — Hai + Claude (nghiệm thu M3)
- Push từ window-woker theo yêu cầu Hai: memory-os `change/memory-os-m3` = 9ee0cec (nhánh mới trên origin); context_hub `master` 9231bad (fast-forward, chỉ tài liệu sdlc memory-os).
- Trên macOS: `cargo build --release` exit 0, `cargo test --workspace` 114 pass 0 fail, Clippy `-D warnings` exit 0 ở 9ee0cec.
- Chạy J1–J3 với Claude Code 2.1.345 thật, hai profile installer (agent-A, agent-B, token và principal riêng), MOS_HOME và CLAUDE_CONFIG_DIR tạm; cấu hình Claude thật không bị đổi. Cả ba đạt, chi tiết ở `acceptance-m3.md`. Tick Task 4 Step 1 plan-m3; M3 xong cả 9 bước.
- Nhận xét mở: context đầu phiên chưa có dòng summary namespace như J3 bước 2 của spec. Nit #3 review-m3 vẫn open.
- Chưa làm: merge vào main memory-os, M4. Rủi ro: main trên origin vẫn ở 3247152, các commit ed1d15b..9ee0cec chỉ nằm trên nhánh m3.

### 2026-12-11 — Hai + Codex (M3)
- Triển khai REST M2, MCP Streamable HTTP và stdio, hook và installer Claude Code tại `9ee0cec` trên nhánh `change/memory-os-m3` của Memory OS.
- REST và MCP dùng chung MemoryService. Bridge có thể bật server lúc khởi tạo, giới hạn chờ 2 giây. Hook dùng thời hạn HTTP 160 ms.
- Review độc lập ở `review-m3.md`. Installer phát hiện mục MCP trùng tên do người dùng quản lý và đọc lại cấu hình sau khi cấp principal.
- WSL `kiri`: release build và Clippy exit 0, cả 114 test pass. Test tạm xác nhận J7, S4, S5 và S12. Bản release đo p95 33,6 ms cho SessionStart và 40,4 ms cho UserPromptSubmit, mỗi sự kiện 30 lần.
- Còn mở Task 4 bước 1. Fixture tự động đã kiểm tra hai token, đọc sau restart và các payload hook. `claude auth status` trả `loggedIn: false`, nên J1–J3 với hai phiên Claude Code thật vẫn đang chờ.

### 2026-12-11 — Hai + Codex
- Hai duyệt kế hoạch M3 và yêu cầu dùng subagent. Triển khai tại E:/Workspace/memory-os trên nhánh change/memory-os-m3, bắt đầu từ b5d805d. Baseline cargo test --workspace qua WSL kiri pass.
- Claude Code 2.1.302 trên máy hiện chưa đăng nhập. Kiểm tra tự động dùng MOS_HOME tạm.

### 2026-12-11 — Hai + Codex
- M2 Retrieval đã triển khai tại `b5d805d` trên `main` của Memory OS. Migration sao lưu DB M1 trước khi chuyển entity và cạnh supersedes. Search dùng FTS, entity và graph qua RRF. Browse, summary, traverse và context dùng chung `MemoryService`.
- Review M2 ở `review-m2.md`. Sửa thứ tự ưu tiên context trước khi giới hạn kết quả và race writer khi không có chỗ chờ. Giữ các revision và metadata supersede của M1, đồng thời ghi cạnh từ memory thay thế đến memory cũ.
- Trên WSL, `cargo test --workspace` có 99 test pass. `cargo clippy --workspace --all-targets -- -D warnings` sạch. `cargo build --release` pass. `mos eval` có 50 câu, Recall@10 1,000, nDCG@10 0,984, Stale-hit@10 0 và Leakage@10 0.
- Soạn `plan-m3.md` cho giao diện và adapter. M3 chờ Hai duyệt plan.

### 2026-12-11 — Hai + Codex (bàn giao M1)
- Review M1 và sửa các phát hiện tại commit `ed1d15b` trên `main` của Memory OS. Giữ code trên checkout hiện tại. Kết quả review ở `review.md`.
- Kiểm tra M1 trong WSL `kiri` trên máy Windows. Dùng Alpine Rust 1.96.1. Native Windows đang thiếu linker MSVC và CLI M1 dùng quyền file/tín hiệu POSIX.
- Hai duyệt `plan-m2.md`. Triển khai M2 từ cùng checkout. M2 chuyển metadata `superseded_by` sang bảng link, giữ API search M1 và kiểm tra quyền trước khi xếp hạng.

### 2026-12-10 — Hai + Claude
- Đã làm: đọc đặc tả Memory OS v1.0 và đề xuất v1.1 embedding-free, đối chiếu với `hub/crates/store`, viết intent.md. Hai duyệt intent.
- Quyết định của Hai: thay toàn bộ ctxhub; viết bằng Rust, một binary; làm trong repo mới với DB mới; không phụ thuộc embedding.
- Còn mở (mang sang spec): tên và vị trí repo mới; LLM nằm ở agent hay server; cách đo chất lượng tìm kiếm; danh sách tool MCP; xử lý các change đang mở của hub cũ.

### 2026-12-10 — Hai + Claude (spec)
- Viết spec.md (architectural, risk critical), builder check 9 câu: 7 câu Claude tự quyết (session là scope; episode nằm trong namespace dự án; API event để M5; cấp grant khi cài; candidate chỉ tác giả và người duyệt thấy; DELETE là retract, forget là xóa vật lý), 2 câu Hai quyết.
- Hai quyết: thay hẳn ctxhub, hệ thống riêng, không mang thiết kế ctxhub sang; server local 127.0.0.1; nghiệm thu bằng Claude Code nhưng thiết kế cho mọi agent (lõi hook và adapter, MCP chung).
- A1–A6 và RPO 24h/RTO 1h: Hai xác nhận khi duyệt spec. Spec accepted.
- Tiếp theo: plan.md; repo mới `~/Workspace/memory-os` chưa tạo.

### 2026-12-10 — Hai + Claude (plan)
- Viết plan.md cho M1 Core (11 task); M2–M4 có plan riêng sau. Hai duyệt, đồng ý để change folder ở context_hub tới hết M1, code ở `~/Workspace/memory-os`, build chạy thẳng trên repo mới. Cách làm: Native (Claude làm trong phiên).
- Workspace: repo mới `~/Workspace/memory-os` (git init, nhánh `main`, chưa có commit). Không dùng worktree: repo mới đã tách biệt, Hai đồng ý. Baseline: chưa có test (repo rỗng). Toolchain: rustc 1.94.1.

### 2026-12-11 — Hai + Claude (build M1, bàn giao)
- M1 Core xong cả 11 task ở repo memory-os (nhánh `main`, commit b1f5734..3247152): `cargo build --release`, `cargo test --workspace` (21 bộ test, đều pass), `cargo clippy --workspace --all-targets -- -D warnings` sạch. Test nghiệm thu lộ và đã sửa lỗi: dòng audit "denied" bị rollback (nay commit qua `Result<Result<_>>`, test `denied_write_keeps_its_audit_line`).
- Chưa xong: review cuối toàn nhánh (reviewer bị dừng khi phiên tắt, chưa có review.md), một lượt fix, build log, finish.
- Bàn giao cho agent trên máy window-woker (Hai yêu cầu 2026-12-11). Code memory-os đẩy lên GitHub riêng (private) để clone. Ledger (`.ai-sdlc/`, bị gitignore) không đi theo; các dòng Ruling chép nguyên dưới đây.
- Rulings trong ledger (Task: quyết định — lý do — giá nếu sai):
  - Ruling: commit rỗng làm BASE cho Task 1 — task-start cần HEAD — không tốn gì nếu sai
  - Task 3: Ruling: brief nói cả 'open áp migration' lẫn 'open chỉ mở DB, migrate riêng' — theo dòng sau (thứ tự khởi động S7) — nếu sai chỉ đổi nơi gọi migrate. Thêm Db::connect() trả connection ghi có pragma cho writer và test — plan không nêu tên — đổi tên rẻ
  - Task 4: Ruling: các hàm nhận &Connection thay vì &Db/&Tx (Transaction deref sang Connection) để chạy được trong job của Writer — đúng ý plan 'chạy qua Writer' — đổi chữ ký rẻ. Thêm bootstrap() cho đường admin init; namespaces/policy re-export qua identity. Thêm store::Error {Mos, Db} có code(); lỗi DB ra ngoài là 'storage error' không lộ SQL
  - Task 5: Ruling: capacity đếm job đang chờ, không tính job đang chạy; test capacity 1: job 2 vào hàng đợi, job 3 bị Overloaded (plan ghi job 2 và 3 đều bị) — sync_channel(1) cho đúng nghĩa 'hàng đợi 256' — chỉ khác số lượng. submit trả store::Error (có code()) thay vì MosError; Writer::spawn nhận &Db — đổi rẻ. submit sau shutdown trả Overloaded
  - Task 6: Ruling: retract() làm ngay ở Task 6 vì test duplicate_of_retracted cần (quy tắc của retract vẫn được test ở Task 7). MemoryView/VersionView/ProposalView đặt ở mos-core::model; WriteOutcome thêm biến thể Updated cho update/retract; to_json() = {outcome, memory|proposal}. Retract xóa dòng FTS (memory không còn tìm thấy). Secret kiểm mọi trường văn bản kể cả keywords/aliases/locator — chặt hơn 'content' trong message nhưng đúng BR8
  - Task 7: Ruling: denied() trả Forbidden khi actor có bất kỳ capability read/propose/write/curate trên namespace, NotFound khi không có gì — trước chỉ xét read nên người chỉ có propose nhận 404 khi duyệt candidate của mình; BR1 vẫn giữ (không quyền gì → 404) — sai thì lộ sự tồn tại namespace cho người có propose
  - Task 8: Ruling: unicode61 không gập đ (test single_token_folding đỏ) → thêm cột FTS 'folded' = fold() của mọi trường, sửa thẳng 0001_core.sql vì chưa có DB nào phát hành. namespace_ids lọc cả namespace con. as_of mặc định = now; valid_from/valid_until/as_of chuẩn hóa về UTC có mili giây để so chuỗi đúng thứ tự thời gian, sai định dạng → 400. request_id do server gắn, không ở store. Query rỗng hoặc chỉ dấu câu → trả rỗng
  - Task 9: Ruling: test log tách sang tests/logs.rs với subscriber toàn cục — subscriber theo luồng bị cache interest của tracing khi các test chạy song song nên không bắt được dòng nào. GET /v1/memories/{id} trả view trực tiếp; POST/PATCH/DELETE trả {outcome, memory|proposal} với 201/202/200, replay giữ status gốc. Thêm list_pending + resolve_principal (grant theo tên hoặc id). Route không tồn tại → 404 JSON
  - Task 10: Ruling: admin dùng reqwest blocking (không TLS) để gọi REST; init từ chối nếu server đang trả /health/live; admin khi server tắt báo 'mos serve chưa chạy'. Thêm test admin_without_server_says_so. Log server ra stderr, mức qua MOS_LOG
  - Task 11: Ruling: acceptance_m1 lộ bug thật — dòng audit 'denied' bị rollback cùng transaction lỗi. Sửa: remember_tx/update_tx/retract_tx trả Result<Result<_>> (lỗi trong = từ chối, vẫn commit dòng audit), giống approve; thêm test store denied_write_keeps_its_audit_line (RED khi stash fix, GREEN sau). Dùng lệnh 'kill' của hệ thống để gửi TERM/KILL trong test.
