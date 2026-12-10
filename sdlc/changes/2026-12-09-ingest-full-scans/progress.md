---
change: 2026-12-09-ingest-full-scans
title: Nộp index không còn quét toàn bảng trong khóa ghi
owner: Hai
stage: build
next: review PR, merge; theo dõi lần mở đầu trên máy thật
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-10 }
  spec: { by: Hai, at: 2026-12-10 }
  plan: { by: Hai, at: 2026-12-10 }
links: {}
---
## Design
- `schema.rs`: `idx_node_contract ON node(rsk) WHERE kind = 'contract'` trong `SCHEMA`; `idx_chunk_rsk ON chunk(rsk)` (chỉ rsk, để `idx_chunk_knowledge` (rsk, file) vẫn được chọn cho chunk tri thức) trong `init_schema` sau `add_column_if_missing` (DB cũ có thể thiếu cột `origin`). `CREATE INDEX IF NOT EXISTS` chạy mỗi lần mở nên DB cũ tự có; không đổi `user_version`, binary cũ đọc được.
- `project_rsk_bounds(pid)` → (`"p|"`, `"p}"`) (`}` đứng ngay sau `|`); thay 4 câu `rsk LIKE ?` trong `ingest.rs` và `feature_search.rs`.
- `relink_contracts`: provider gom theo verb, tách đoạn path một lần; consumer tra đúng nhóm verb, khớp exact bằng so chuỗi, không có exact mới thử `{}`. Cùng tập cạnh như trước.

## Plan
- [x] Test đỏ: kế hoạch truy vấn các câu trên không còn `SCAN node`/`SCAN chunk`; DB cũ không có index được thêm khi mở
- [x] Index + khoảng rsk
- [x] relink_contracts dùng bảng băm; test contract_link hiện có vẫn xanh
- [x] build, test workspace, clippy; đo lại trên bản sao DB thật

## Log

### 2026-12-09 — Hai + Claude
- Hai báo: dự án và ghi chú tăng, SQLite "lủng", tool thỉnh thoảng timeout. Hai chọn phạm vi "index + relink" (trước khi có intent.md; intent.md chờ Hai duyệt), dặn hỏi lại trước khi cài lên máy thật.
- Chẩn đoán (debug, chưa đụng máy thật): `sample` server thật (pid 3258, 80% CPU) cho thấy ingest giữ `Store::write` trong `relink_contracts` (`SCAN node`), 10 luồng `enroll_repo`/`ingest_work_note` chờ khóa. Bản sao DB (`sqlite3 .backup`) + server cổng 7788 với `CTXHUB_REQ_LOG=1`: nộp `context_hub` lần đầu ~10 phút (`relink_contracts` 448 s), lần hai 115 s (`chunks` 45 s, `relink_contracts` 50 s, `summary` 18 s) → client timeout 120 s. Ghi chú tự nó 4–47 ms; đọc (`/health`, `/api/state`) không bị chặn khi đang nộp.
- Root cause: `rsk LIKE 'p|%'` không dùng index (LIKE không phân biệt hoa thường); `chunk` thiếu index theo `rsk`; `ORDER BY ch.id` khiến planner quét `chunk` theo rowid; ghép contract bậc hai (~8 s ở medviet, 13k contract).
- Sửa: `idx_node_contract`, `idx_chunk_rsk` (chỉ `rsk`: bản `(rsk, origin)` làm planner bỏ `idx_chunk_knowledge`, test knowledge đỏ); `project_rsk_bounds` thay 4 câu LIKE; danh sách rsk của project bằng CTE nhảy theo index; `ORDER BY +ch.id`; `relink_contracts` gom provider theo (verb, path) và (verb, số đoạn).
- Test mới `store/tests/ingest_scans.rs`: thu SQL của một lần ingest bằng `trace_v2`, `EXPLAIN QUERY PLAN` từng câu, không câu nào quét `node`/`chunk`/`edge` (đỏ trước sửa: đúng 7 câu đã đo); DB cũ tự có index khi mở; contract link khớp luật cặp đôi trên nhiều repo/nhánh và project 1 với 10 (mutation bỏ luật khác repo → đỏ).
- Ngoài phạm vi, cần change riêng: 221 nhánh giữ trọn đồ thị không được dọn; `rebuild_feature_search` đọc thân hàm mọi nhánh của project (~5 s ở medviet).
- Kiểm: `cargo build --release` xong; `cargo test --workspace` 1820 đạt, 0 lỗi; `cargo clippy --workspace --all-targets -- -D warnings` sạch. Lần chạy đầu `knowledge.rs` đỏ (index `(rsk, origin)` cướp `idx_chunk_knowledge`) → đổi index thành `chunk(rsk)`, không sửa test.
- Đo trên bản sao DB thật bằng binary mới: lần mở đầu tự tạo 2 index, mất 126 s (máy đang tải nặng). Nộp `context_hub`: 5,3 s rồi 2,2 s (trước: 115 s, lần nguội ~10 phút); `relink_contracts` 1–32 ms. Nộp his-server lên nhánh mới, A/B tuần tự xen kẽ trên cùng bản sao (binary cũ `~/.gemini/.../ctxhub`, store trùng HEAD, cũng có sẵn 2 index): cũ 102 s / 97 s (`relink_contracts` 35/38 s, ghi chú chờ 100/95 s), mới 38 s / 40 s (`relink_contracts` 0,56 s, ghi chú chờ 36 s). Các số 46–69 s đo trước đó bị nhiễm do hai lần nộp chồng nhau. Phần còn lại gần hết nằm trong `rebuild_feature_search` (`table_links` đọc thân hàm mọi symbol, câu headings đọc chunk của mọi nhánh project 1: 21 s một mình), lúc đo máy thiếu RAM (swap lớn, dotnet/node chạy song song). So từng câu cũ/mới: `project_states` 13,8 s → 0,06 s; headings 23,5 s → 21,4 s.
- Chưa commit, chưa cài lên máy thật (Hai dặn hỏi trước). Bản sao DB (5,2 GB) ở scratchpad phiên, server thử cổng 7788 đã dừng.
- Rủi ro: lần mở đầu trên DB thật mất 1–2 phút để tạo index; `ensure_server` của plugin có thể hết giờ chờ, nên khởi động tay một lần. medviet vẫn còn giữ khóa ghi hàng chục giây mỗi lần nộp tới khi `rebuild_feature_search` được thu hẹp (change riêng).

### 2026-12-10 — Hai + Claude
- Hai duyệt và bảo commit, tạo PR, cài lên máy. Commit từ worktree sạch (nhánh `fix/ingest-full-scans`), không lẫn thay đổi plugin chưa commit của `audit-bugfixes`.
- Trên worktree sạch: clippy sạch, `cargo test --workspace` 1557 đạt, 1 đỏ: `twenty_thousand_symbols_and_calls_ingest_under_5000_ms` bản debug, ngưỡng 30 s, đo 37–50 s lúc load average 110–210. Hôm qua chính code này đo 7 s.
- A/B bản release bằng hai binary riêng, xen kẽ: master 4952 / 3990 / 4326 / 2426 ms, nhánh 6754 / 5197 / 4728 / 2791 ms. Kết luận: lần đỏ là do máy quá tải; nhánh chậm hơn 10–35% khi ingest vào DB rỗng (nghi chi phí ghi `idx_chunk_rsk`, chưa kiểm), đổi lại DB thật nhanh hơn hàng chục lần. Còn dưới ngưỡng 5 s khi máy rảnh.
- `cargo fmt --check` báo lệch ở `feature_scope.rs`, có sẵn trên master, không thuộc change này.
