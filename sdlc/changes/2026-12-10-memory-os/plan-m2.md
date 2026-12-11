# Plan M2 Retrieval

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Trạng thái** — Hai duyệt ngày 2026-12-11. Đã triển khai ở repo `memory-os` tại `b5d805d`. Kết quả ở [review M2](review-m2.md).

**Mục tiêu** — Tìm và khám phá memory qua FTS, entity và graph. Giữ chung policy với M1 và đo chất lượng trên dữ liệu Việt/Anh có nhãn.

## Global Constraints

- SQLite là nguồn dữ liệu. Ghi qua writer duy nhất. Giữ ID, revision, REST hiện có và mở được DB M1 qua migration có backup.
- Mọi truy vấn giới hạn theo tenant và quyền trước khi lấy top-k. Search áp thêm trạng thái, type và thời gian hiệu lực. Mỗi đầu cạnh phải đọc được.
- Server dùng metadata do agent cung cấp. Các chức năng MCP, hook và nghiệm thu Claude Code thuộc M3. Backup/restore vận hành, forget và TTL thuộc M4.

## Review Focus

- Đồ thị không đi qua nút ngoài quyền để tìm nút ở xa hơn. Cạnh ngoài quyền cũng không tạo cảnh báo mâu thuẫn.
- Migration có thể chạy lại. Entity gắn với revision hiện hành và cạnh supersedes từ DB M1 giữ đúng chiều.
- Các nguồn truy xuất cùng dùng snapshot và bộ lọc. RRF ổn định khi bằng điểm. Kiểm tra revoke trên request tiếp theo.
- Browse không suy ra số item ở namespace ngoài quyền. Context tính ngân sách trên toàn khối trả về, có citation và ranh giới dữ liệu rõ.

## Tasks

### Task 1: Migration và đồng bộ entity

`crates/store/src/migrations/0002_retrieval.sql`, `db.rs`, module entity mới và `write.rs`.

- [x] **Step 1: Test** nâng cấp DB M1 chứa entity trong revision và metadata supersede, kiểm tra FK theo tenant, backup và mở lại không tạo bản trùng.
- [x] **Step 2: Cài đặt** bảng entities, memory_entities, relations, memory_links. Entity duy nhất theo tenant, namespace và tên gập dấu. Backfill entity từ revision hiện hành bằng cùng hàm chuẩn hóa dùng khi ghi. Chuyển metadata `superseded_by` thành cạnh từ memory thay thế đến memory cũ.
- [x] **Step 3: Kiểm tra** tạo, cập nhật và duyệt proposal đồng bộ entity trong cùng transaction. Kiểm alias và tên tiếng Việt có dấu, không dấu, khác hoa thường với S9.

### Task 2: Entity, link và traverse qua application service

Module đồ thị, `policy.rs` và `service.rs`.

- [x] **Step 1: Test** J4 và S10 với vòng lặp, hai tenant, namespace bị thu hồi grant và đồ thị có đường qua nút ẩn.
- [x] **Step 2: Cài đặt** tra entity theo tên/alias, đọc relation, tạo link có kiểu, duyệt đồ thị bằng recursive CTE. Tái sử dụng policy ở cả hai đầu cạnh và từng bước duyệt. Dự kiến chặn ở độ sâu 3 và 100 nút. Lưu link contradicts cùng proposal khi agent báo mâu thuẫn.
- [x] **Step 3: Kiểm tra** cạnh trùng, cạnh cùng nút, cạnh bị thu hồi quyền, giới hạn duyệt và định danh sai tenant. Trả kết quả qua `MemoryService` để REST và MCP dùng chung.

### Task 3: Tìm kiếm qua ba nguồn và RRF

`crates/core` cung cấp trait `RetrievalProvider`. `crates/store` triển khai FTS, entity/alias, graph một bước và tổng hợp kết quả.

- [x] **Step 1: Test** S11 với từ đồng nghĩa từ alias/entity, lọc trước top-k, mâu thuẫn hai đầu cùng đọc được, cursor không lặp trên snapshot dữ liệu ổn định, và FTS tìm tiếng Việt như M1.
- [x] **Step 2: Cài đặt** ba danh sách theo cùng bộ lọc và snapshot. Gộp theo memory ID bằng `sum(1/(60+rank))`, rank bắt đầu từ 1. Dùng thứ tự phụ ổn định. Giữ trường phản hồi M1, thêm cảnh báo mâu thuẫn và giữ cursor mờ.
- [x] **Step 3: Kiểm tra** tập kết quả rỗng, nhiều tín hiệu cùng khớp và phép tìm sau revoke. Không dùng recency hoặc importance trong điểm M2.

### Task 4: Browse, summary và context

`crates/store` triển khai và `MemoryService` trả các kiểu dùng chung.

- [x] **Step 1: Test** browse theo cấp, đếm theo loại, summary hết hạn sau thay đổi, nội dung giống chỉ dẫn chỉ xuất hiện như dữ liệu trích dẫn, và ngân sách có văn bản UTF-8 nhiều byte.
- [x] **Step 2: Cài đặt** browse các namespace đọc được. Summary do agent viết qua quyền write và áp luồng duyệt ở global. Dùng dấu mốc thay đổi để kiểm stale, kể cả hai lần ghi trong cùng mili giây. Context ưu tiên summary, decision, preference rồi score. Trích dẫn `[mem:<id>@<rev>]` và tính toàn bộ khối theo 3 byte UTF-8 mỗi token.
- [x] **Step 3: Kiểm tra** J4, J7 và S5, gồm summary và context bị khóa ngay sau revoke. Hoãn các route REST mới sang M3 theo mốc Interfaces, giữ `POST /v1/search` hiện tại hoạt động với kết quả M2.

### Task 5: Bộ đánh giá và nghiệm thu M2

`tests/retrieval/golden.jsonl`, dữ liệu seed tương ứng và lệnh `mos eval`.

- [x] **Step 1: Chuẩn bị** khoảng 50 truy vấn Việt/Anh, có dấu, không dấu, alias/entity, dữ liệu stale và principal có tập quyền khác nhau. Ghi nhãn memory ID mong đợi và các kết quả bị cấm.
- [x] **Step 2: Cài đặt** eval trên DB fixture cô lập qua cùng application service. In Recall@10, nDCG@10, stale-hit và leakage.
- [x] **Step 3: Nghiệm thu** J2 và J4 qua application service, S9–S11, leakage bằng 0. Báo Recall@10 so với mục tiêu 0,85. Chạy `cargo build --release`, `cargo test --workspace` và `cargo clippy --workspace --all-targets -- -D warnings`.

## Proof

| Yêu cầu | Bằng chứng |
| --- | --- |
| R5, BR7 | Migration M1 → M2, FK tenant và test quyền ở cả hai đầu cạnh |
| R11, R12, R16 | Kiểm tra từng nguồn, thứ tự RRF, citation/source refs, conflict và cursor |
| R13, R14 | Browse, summary stale, entity/relation và traverse có vòng lặp |
| R15, S5 | Context có trích dẫn, nội dung là dữ liệu và ngân sách UTF-8 |
| BR12, J7 | Revoke có hiệu lực với search, browse, entity, traverse, summary và context |
| J2, J4, S9–S11 | Luồng nghiệm thu và kết quả `mos eval` |
