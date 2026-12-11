# Plan: M4 Reliability (from spec.md 2026-12-10)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Memory OS quên được thật (forget có ledger), sao lưu và khôi phục an toàn, tự dọn session hết hạn, có metric và số đo tải theo R27.

**Architecture:** Forget là một job của Writer xóa vật lý memory và mọi dữ liệu riêng của nó, ghi `deletion_ledger` trong DB và một file ledger chỉ-nối ngoài DB. Khi mở DB, server áp file ledger trước khi `ready`, nên mọi bản DB cũ (restore tay hay bằng lệnh) đều bị quên lại trước khi phục vụ. Backup dùng Online Backup API kèm manifest; restore kiểm checksum, `integrity_check`, `foreign_key_check` rồi mới thay file. Một vòng nền trong `serve` làm backup hằng ngày, dọn session hết hạn và idempotency hết hạn.

**Tech Stack:** Rust (workspace hiện có), rusqlite `bundled`+`backup`, axum, sha2, serde_json. Không thêm crate runtime mới.

**Spec:** `sdlc/changes/2026-12-10-memory-os/spec.md` (mốc M4). Bắt đầu từ `main` của memory-os tại `dcbd835`.

## Global Constraints

- R18. Token chỉ lưu dạng hash. Log không ghi nội dung. Lỗi trả `{code, message, request_id}`. 404 dùng chung cho "không có" và "không được thấy".
- R24. SQLite chạy WAL, `busy_timeout=5000`, `synchronous=FULL`, `foreign_keys=ON`. Migration có version và tự backup trước khi chạy. Chỉ có một writer với hàng đợi giới hạn; hàng đợi đầy thì trả 503.
- R28. Server chạy local, nghe `127.0.0.1`, mỗi máy một server.
- `store` không phụ thuộc `server`; hook không mở SQLite và không tạo runtime nhiều luồng.
- Rủi ro mức critical: mỗi đường đọc mới đều phải có test không-grant.
- Session TTL 30 ngày, idempotency 24 giờ, backup hằng ngày giữ 7 bản. RPO 24h, RTO 1h.
- Kiểm tra mỗi task: `cargo test --workspace` và `cargo clippy --workspace --all-targets -- -D warnings` sạch. Không chạy `cargo fmt` cho cả crate (repo chưa fmt-sạch); chỉ fmt file mình sửa nếu cần.

## Review Focus

- Forget một memory đang có proposal chờ, link hai chiều, entity dùng chung với memory khác → proposal và link mất; entity dùng chung còn, entity chỉ của nó mất; không còn content trong bất kỳ bảng nào (kể cả `idempotency.response_json`, `sources.locator` không còn ai dùng).
- Restore một backup có memory đã bị forget sau thời điểm backup → `/health/ready` trả 503 cho tới khi ledger áp xong; sau đó get/search/history/traverse đều 404 hoặc rỗng.
- Backup file bị sửa một byte → restore từ chối (checksum), DB hiện tại giữ nguyên.
- Gọi forget hai lần, hoặc forget id không tồn tại hay không có quyền → cùng một 404, không tạo dòng ledger thừa, audit ghi `denied`.
- Principal không có `delete` → `tools/list` không có `memory_forget`, gọi thẳng tool hay REST đều 404.

## Files that change

| File | Việc |
|---|---|
| `crates/store/src/forget.rs` (mới) | Xóa vật lý một memory và dữ liệu riêng của nó, ghi ledger trong DB |
| `crates/store/src/ledger.rs` (mới) | File ledger chỉ-nối ngoài DB: ghi một dòng, đọc lại, áp vào DB |
| `crates/store/src/backup.rs` (mới) | Tạo backup kèm manifest, kiểm và khôi phục, giữ N bản |
| `crates/store/src/maintenance.rs` (mới) | Dọn session hết hạn và idempotency hết hạn |
| `crates/store/src/db.rs` | `open` áp file ledger trước khi `ready`; đường dẫn ledger cạnh DB |
| `crates/store/src/service.rs` | `forget`, `expire_sessions`, `purge_idempotency` qua Writer |
| `crates/store/src/lib.rs` | khai báo module mới |
| `crates/server/src/routes/memories.rs` | `POST /v1/memories/{id}/forget` |
| `crates/server/src/mcp/tools.rs` | tool `memory_forget`, chỉ liệt kê khi principal có `delete` |
| `crates/server/src/metrics.rs` (mới) | Bộ đếm latency, lỗi, SQLITE_BUSY; `GET /v1/admin/metrics` |
| `crates/server/src/app.rs` | route mới, middleware đo latency |
| `crates/mos/src/main.rs` | lệnh `backup`, `restore`, `bench`; vòng nền trong `serve` |
| `crates/mos/src/bench.rs` (mới) | Load test R27 |
| `docs/ops-m4.md` (mới) | Backup, restore, forget, metric cho người vận hành |
| tests: `crates/store/tests/forget.rs`, `crates/store/tests/backup.rs`, `crates/store/tests/maintenance.rs`, `crates/server/tests/http.rs`, `crates/mos/tests/acceptance_m4.rs` | |

## Order of work

### Task 1: Forget trong store

**Files:**
- Create: `crates/store/src/forget.rs`, `crates/store/src/ledger.rs`
- Modify: `crates/store/src/service.rs`, `crates/store/src/lib.rs`
- Test: `crates/store/tests/forget.rs`

**Interfaces:**
- Produces: `MemoryService::forget(&self, a: &Actor, id: &str) -> Result<ForgetOutcome>`; `pub struct ForgetOutcome { pub memory_id: String, pub deleted_at: String }`
- Produces: `forget::forget_tx(c: &Connection, a: &Actor, id: &str, now: &str) -> Result<Result<ForgetOutcome>>` (lỗi trong = từ chối, vẫn commit audit, như `remember_tx`)
- Produces: `forget::purge_tx(c: &Connection, tenant_id: &str, memory_id: &str, now: &str) -> Result<bool>`: phần xóa vật lý và chèn `deletion_ledger`, không kiểm quyền, không audit; `false` khi memory không còn. `forget_tx` gọi nó sau khi kiểm quyền. Task 2 và Task 5 dùng lại.
- Produces: `ledger::append(path: &Path, tenant_id: &str, memory_id: &str, deleted_at: &str) -> io::Result<()>` (một dòng JSON `{"tenant_id","memory_id","deleted_at"}`, fsync trước khi trả); `ledger::read(path: &Path) -> io::Result<Vec<LedgerEntry>>`; `ledger::path_for(db_path: &Path) -> PathBuf` = `<db>.deletions.jsonl`

Quy tắc (R19, BR6):
- Cần capability `delete` trên namespace của memory; thiếu quyền hay không tồn tại hay đã quên đều trả `NotFound` (R18), audit `memory.forget` outcome `denied`.
- Trong một transaction IMMEDIATE: xóa dòng `memory_fts` theo `rid`; xóa `idempotency` có `memory_id`; xóa `memories` (cascade versions, version_sources, proposals, memory_entities, memory_links); xóa `sources` không còn `version_sources` nào; xóa `entities` của namespace đó không còn `memory_entities` nào (cascade aliases, relations); tăng `namespaces.generation`, đặt `changed_at`; chèn `deletion_ledger`; ghi `events` kind `memory.forgotten` (chỉ id); audit `allowed`.
- Sau commit, `MemoryService::forget` gọi `ledger::append`. Lỗi ghi file trả `Internal` nhưng DB đã quên (file ledger chỉ để chống restore cũ; lần mở sau sẽ chép bù từ bảng — xem Task 2).

- [ ] **Step 1: Viết test đỏ** trong `crates/store/tests/forget.rs`:
  - `forget_removes_every_trace`: memory có 2 revision, source riêng, entity riêng "Redis", entity chung "SQLite" với memory khác, link tới memory khác, proposal pending, idempotency key. Sau forget: `SELECT count(*)` bằng 0 trên `memories`, `memory_versions`, `memory_fts` (MATCH theo title), `proposals`, `memory_links`, `idempotency` cho id đó; source riêng và entity "Redis" mất; entity "SQLite" còn; không bảng nào có chuỗi content (quét `instr` trên mọi cột TEXT của mọi bảng); `deletion_ledger` có đúng 1 dòng; file ledger có 1 dòng.
  - `forget_needs_delete_and_hides_existence`: agent có read+write nhận `NotFound`; id không tồn tại cũng `NotFound`; forget lần hai `NotFound`; audit có 3 dòng `denied`.
  - `forget_marks_summary_stale`: summary đã publish → `stale == true` sau forget.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-store --test forget` Expected: lỗi biên dịch, `forget` chưa có.
- [ ] **Step 3: Cài `forget.rs`, `ledger.rs`, `MemoryService::forget`** theo quy tắc trên.
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-store --test forget` Expected: 3 passed.
- [ ] **Step 5: Commit** `feat(store): forget with deletion ledger`.

### Task 2: Áp ledger khi mở DB

**Files:**
- Modify: `crates/store/src/db.rs` (`open`/`migrate` khoảng dòng 50–150), `crates/store/src/ledger.rs`
- Test: `crates/store/tests/forget.rs`

**Interfaces:**
- Consumes: `ledger::read`, `ledger::append`, `ledger::path_for`, `forget::purge_tx` (Task 1)
- Produces: `Db::apply_ledger(&self) -> Result<usize>` (số memory vừa quên bù); `Db::ready()` chỉ true sau migrate và `apply_ledger`.

Quy tắc (R19 "Restore áp dụng ledger trước khi phục vụ", S8): hợp hai nguồn: file ledger và bảng `deletion_ledger`. Id có trong file mà còn trong DB → `purge_tx` + chèn `deletion_ledger`. Id có trong bảng mà thiếu trong file → nối vào file. Chạy sau migrate, trước khi `ready`.

- [ ] **Step 1: Viết test đỏ** `stale_copy_is_forgotten_before_ready`: tạo memory, chép file DB (Online Backup) ra `old.db`, forget, thay `mos.db` bằng `old.db` (giữ file ledger), `Db::open` + `migrate`: trước `apply_ledger` thì `ready() == false`; sau đó `ready() == true`, memory không còn trong `memories` và `memory_fts`, `deletion_ledger` có dòng. Thêm `ledger_table_backfills_missing_file`: xóa file ledger, mở lại → file có lại đúng dòng.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-store --test forget stale_copy ledger_table` Expected: FAIL.
- [ ] **Step 3: Cài `Db::apply_ledger`, gọi trong đường khởi động của `serve` giữa migrate và ready.**
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-store --test forget` Expected: 5 passed.
- [ ] **Step 5: Commit** `feat(store): apply deletion ledger before ready`.

### Task 3: Forget qua REST và MCP

**Files:**
- Modify: `crates/server/src/routes/memories.rs`, `crates/server/src/app.rs`, `crates/server/src/mcp/tools.rs`, `docs/rest-m3.md`, `docs/mcp-m3.md`
- Test: `crates/server/tests/http.rs`, `crates/mos/tests/bridge.rs`

**Interfaces:**
- Consumes: `MemoryService::forget` (Task 1)
- Produces: `POST /v1/memories/{id}/forget` → 200 `{"outcome":"forgotten","memory_id","deleted_at"}`; lỗi theo envelope; hỗ trợ `Idempotency-Key` như các route ghi khác nhưng không lưu response có content.
- Produces: tool `memory_forget` `{ "id": string }` → cùng JSON; có trong `tools/list` chỉ khi principal có `delete` trên ít nhất một namespace (kiểm lại mỗi lần list).

- [ ] **Step 1: Viết test đỏ** `m4_forget_route_and_tool_require_delete` (http.rs): agent read+write nhận 404 ở REST; user nhận 200, sau đó GET, `/versions`, search, traverse đều 404 hoặc rỗng. MCP: agent không delete → `tools/list` không có `memory_forget`, `tools/call memory_forget` trả lỗi tool not found; principal có delete thấy tool và gọi được.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-server --test http m4_forget` Expected: FAIL 404 route.
- [ ] **Step 3: Cài route và tool.**
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-server --test http` Expected: all passed.
- [ ] **Step 5: Commit** `feat(server): forget over REST and MCP`.

### Task 4: Backup và restore

**Files:**
- Create: `crates/store/src/backup.rs`
- Modify: `crates/mos/src/main.rs`, `crates/store/src/lib.rs`
- Test: `crates/store/tests/backup.rs`, `crates/mos/tests/cli.rs`

**Interfaces:**
- Produces: `backup::create(db: &Db, dir: &Path, now: &str) -> Result<Manifest>`: ghi `mos-<YYYYMMDDTHHMMSSZ>.db` bằng Online Backup API và `mos-<…>.manifest.json` `{"file","schema_version","sha256","size","created_at"}`.
- Produces: `backup::prune(dir: &Path, keep: usize) -> Result<Vec<PathBuf>>` (xóa cặp db+manifest cũ nhất, giữ `keep`).
- Produces: `backup::restore(manifest: &Path, db_path: &Path) -> Result<PathBuf>`: kiểm `sha256` và `size`; chép sang file tạm cạnh DB; mở, `PRAGMA integrity_check` phải `ok`, `PRAGMA foreign_key_check` rỗng; `schema_version` không lớn hơn bản binary hỗ trợ; đổi tên DB hiện tại thành `<db>.pre-restore-<ts>.bak` (kèm `-wal`, `-shm` nếu có) rồi rename file tạm vào. Trả đường dẫn bản `.bak`. Không đụng file ledger.
- Produces CLI: `mos backup [--dir <path>]` (mặc định `<MOS_HOME>/backups`, chạy được khi server đang chạy), `mos restore <manifest>` (từ chối khi server đang chạy, dựa trên `mos.lock` như `admin init`).

- [ ] **Step 1: Viết test đỏ** trong `backup.rs`: `backup_restore_round_trip` (100 memory, restore, count bằng nhau, search được); `restore_rejects_tampered_file` (đổi 1 byte → lỗi, DB cũ nguyên); `restore_rejects_newer_schema`; `prune_keeps_seven` (10 bản → còn 7 mới nhất). Trong `cli.rs`: `restore_refuses_while_serving`.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-store --test backup` Expected: lỗi biên dịch.
- [ ] **Step 3: Cài `backup.rs` và hai lệnh CLI.**
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-store --test backup && cargo test -p mos --test cli` Expected: all passed.
- [ ] **Step 5: Commit** `feat: backup and restore with manifest`.

### Task 5: Vòng bảo trì nền

**Files:**
- Create: `crates/store/src/maintenance.rs`
- Modify: `crates/store/src/service.rs`, `crates/mos/src/main.rs` (`serve`)
- Test: `crates/store/tests/maintenance.rs`

**Interfaces:**
- Consumes: `forget::purge_tx` (Task 2), `backup::create`, `backup::prune` (Task 4)
- Produces: `MemoryService::expire_sessions(&self, now: &str, ttl_days: u32) -> Result<usize>`: memory trong namespace scope `session` có `namespaces.changed_at` cũ hơn `ttl_days` → `status='expired'` rồi `purge_tx` + `deletion_ledger` + file ledger (BR11). Mặc định `ttl_days = 30`.
- Produces: `MemoryService::purge_idempotency(&self, now: &str) -> Result<usize>` (xóa `expires_at <= now`).
- `serve` chạy một thread nền: lúc khởi động và mỗi giờ gọi hai hàm trên; nếu bản backup mới nhất trong `<MOS_HOME>/backups` cũ hơn 24 giờ thì `backup::create` rồi `prune(7)`. Lỗi chỉ log, không dừng server.

- [ ] **Step 1: Viết test đỏ** `session_memories_expire_after_ttl_and_leave_ledger` (clock giả: 31 ngày → hết, 29 ngày → còn; namespace `projects/x` không bị đụng); `expired_idempotency_rows_are_purged`.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-store --test maintenance` Expected: lỗi biên dịch.
- [ ] **Step 3: Cài `maintenance.rs`, hai hàm service và thread nền.**
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-store --test maintenance` Expected: 2 passed.
- [ ] **Step 5: Commit** `feat: session TTL, idempotency purge and daily backup`.

### Task 6: Metric

**Files:**
- Create: `crates/server/src/metrics.rs`
- Modify: `crates/server/src/app.rs`, `crates/store/src/writer.rs` (đọc độ dài hàng đợi), `crates/store/src/error.rs` (đếm SQLITE_BUSY)
- Test: `crates/server/tests/http.rs`

**Interfaces:**
- Produces: `GET /v1/admin/metrics` (cần principal kind `user`; agent nhận 404): JSON `{"requests":{"<route>":{"count","errors","p50_ms","p95_ms"}},"sqlite_busy":u64,"queue_len":usize,"error_rate":f64,"db_bytes":u64,"backup_age_s":u64|null}`. Latency giữ 1.024 mẫu gần nhất mỗi route (vòng tròn). Route lấy theo `MatchedPath`, không có id.

- [ ] **Step 1: Viết test đỏ** `m4_metrics_count_requests_and_hide_from_agents`: gọi 5 lần GET memory, 1 lần 404; metrics có `count >= 6`, `errors >= 1`, `p95_ms >= p50_ms`, `db_bytes > 0`; token agent → 404; body metrics không chứa id memory hay content.
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos-server --test http m4_metrics` Expected: FAIL 404.
- [ ] **Step 3: Cài middleware và route.**
- [ ] **Step 4: Chạy và thấy xanh.** Run: `cargo test -p mos-server --test http` Expected: all passed.
- [ ] **Step 5: Commit** `feat(server): metrics`.

### Task 7: Load test R27 và nghiệm thu M4

**Files:**
- Create: `crates/mos/src/bench.rs`, `crates/mos/tests/acceptance_m4.rs`, `docs/ops-m4.md`
- Modify: `crates/mos/src/main.rs`

**Interfaces:**
- Consumes: mọi thứ ở Task 1–6.
- Produces: `mos bench [--memories 100000] [--clients 10] [--writes-per-sec 5] [--seconds 60]`: dựng `MOS_HOME` tạm, nạp N memory qua store trực tiếp, bật server, chạy `clients` luồng trộn get/search/create/update qua REST với tổng ghi giới hạn `writes-per-sec`, in `p95 CRUD`, `p95 search`, số lỗi, số 503. Không tính là test; kết quả ghi vào progress.

- [ ] **Step 1: Viết test đỏ** `acceptance_m4.rs` chạy binary thật:
  - `j8_forget_survives_old_backup_restore`: user ghi memory, `mos backup`, forget qua REST, dừng server, `mos restore <manifest>`, bật server: `/health/ready` 200 chỉ sau khi ledger áp xong; get/versions/search/traverse đều 404 hoặc rỗng (J8, S8).
  - `s3_full_queue_returns_503_retry_after` bằng server thật với hàng đợi nhỏ (nếu đã phủ ở http.rs thì test này chỉ kiểm header qua binary).
- [ ] **Step 2: Chạy và thấy đỏ.** Run: `cargo test -p mos --test acceptance_m4` Expected: FAIL (lệnh hoặc route chưa có ở binary).
- [ ] **Step 3: Cài `bench.rs`, viết `docs/ops-m4.md`.**
- [ ] **Step 4: Chạy và thấy xanh, rồi đo.** Run: `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings && cargo build --release && target/release/mos bench` Expected: test 0 fail, clippy exit 0; bench in số đo (ghi lại, không phải điều kiện qua).
- [ ] **Step 5: Commit** `test: M4 acceptance and bench`.

## Risks

- Forget sót một bảng chứa content (đặc biệt `idempotency.response_json`, `proposals.payload_json`, `sources.locator`). Giới hạn: test Task 1 quét mọi cột TEXT của mọi bảng tìm chuỗi content.
- Restore thay file khi server vẫn chạy làm hỏng DB. Giới hạn: `restore` từ chối khi `mos.lock` bị giữ; thay file bằng rename sau khi đã kiểm.
- File ledger và bảng lệch nhau sau crash giữa commit và append. Giới hạn: Task 2 hợp hai chiều mỗi lần mở.
- Bench với 100.000 memory chậm trên máy dev. Giới hạn: tham số chỉnh được; số đo là mục tiêu, không chặn mốc.
- `secure_delete` đã bật từ M1 nhưng trang WAL cũ có thể còn dữ liệu tới checkpoint. Giới hạn: forget gọi `PRAGMA wal_checkpoint(TRUNCATE)` sau commit (không chặn nếu bận).

## Verification plan

| Mã | Lớp | Cách kiểm | Ai kiểm |
|---|---|---|---|
| R19 | integration | `store/tests/forget.rs` (forget_removes_every_trace, forget_needs_delete_and_hides_existence, stale_copy_is_forgotten_before_ready) | dev |
| R24 | integration | có sẵn: `db.rs` open_sets_pragmas, backup_before_migration_on_nonempty_db; `writer.rs` full_queue_returns_overloaded | dev |
| R25 | integration | `store/tests/backup.rs` 4 test, `cli.rs` restore_refuses_while_serving | dev |
| R26 | integration | `http.rs` m4_metrics_count_requests_and_hide_from_agents; log có request_id: có sẵn `logs.rs` | dev |
| R27 | lệnh | `mos bench` với mặc định; hook p95 đã đo ở M3 | dev |
| BR6 | integration | `http.rs` m4_forget_route_and_tool_require_delete | dev |
| BR11 | integration | `maintenance.rs` session_memories_expire_after_ttl_and_leave_ledger | dev |
| J8 | e2e | `acceptance_m4.rs` j8_forget_survives_old_backup_restore | dev |
| S1 | e2e | có sẵn: `acceptance_m1.rs` kill9_after_commit_keeps_revision_and_fts | dev |
| S2 | e2e | có sẵn: `acceptance_m1.rs` idempotency_retry_after_timeout_no_duplicate; hết hạn: `maintenance.rs` expired_idempotency_rows_are_purged | dev |
| S3 | integration | có sẵn: `http.rs` overloaded_maps_503_retry_after; `acceptance_m4.rs` s3_full_queue_returns_503_retry_after | dev |
| S4 | e2e | có sẵn từ M3: `acceptance_m1.rs` m3_claude_fixture_gets_context_and_revoke_applies_next_prompt | dev |
| S5 | integration | có sẵn từ M3: `plugin.rs` prompt_search_is_scoped_and_quotes_tag_breakouts | dev |
| S6 | integration | có sẵn: `proposals.rs` approve_stale_proposal_conflicts | dev |
| S7 | integration | có sẵn: `http.rs` ready_503_while_migrating; mở rộng ở Task 2 cho ledger | dev |
| S8 | e2e | `acceptance_m4.rs` j8_forget_survives_old_backup_restore | dev |
| Dữ liệu | integration | quét mọi cột TEXT sau forget (Task 1); audit có dòng cho forget allowed/denied | dev |
| Nghiệm thu | người | Hai chạy `mos backup`, forget một memory thật qua Claude Code, `mos restore`, xác nhận không còn thấy | người |

---
