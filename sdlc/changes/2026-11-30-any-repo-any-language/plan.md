# Plan: Hub dùng được cho mọi repo, mọi ngôn ngữ (from spec.md 2026-11-30)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** `symbol`/`impact` chạy đúng trên mọi repo; mặc định không còn gắn MedViet; `fast_search` toàn project nhanh.

**Architecture:** Thay đổi đi theo ba phần, cùng một hướng là giữ nguyên định dạng index và schema:
- `fast_search` gom các truy vấn FTS/trigram đang chạy riêng cho từng repo thành một truy vấn duy nhất cho mọi `rsk`.
- Indexer luôn ghi `symbols` cấp gốc kèm `signature`. Store đã gộp danh sách này với `graph.symbols` theo id.
- Mặc định convention và `feature_regex` gom về một hàm trong `core`. Server lấy `feature_regex` theo repo/project của từng lời gọi thay vì dùng một mặc định chung.

**Tech Stack:** Rust (Cargo workspace `hub/`), rusqlite (FTS5, trace), tree-sitter, bun (script đo trên DB thật).

**Spec:** `sdlc/changes/2026-11-30-any-repo-any-language/spec.md`

## Global Constraints
- Test hiện có (1680) không được sửa để cho qua; test đỏ thì sửa code.
- Độ trễ hook p95 < 300 ms (`hub/crates/plugin/tests/latency.rs`) giữ nguyên.
- Hub mới nạp được `index.json.gz` cũ.
- Không tích hợp hệ thống ngoài; dữ liệu chỉ dưới `CTXHUB_DATA`; test dùng thư mục tạm.
- `index` không phụ thuộc `store`; hook/bridge không mở SQLite khi không cần.
- Đổi schema SQLite thì có migrate tự chạy; DB thật 1,3 GB không phải xóa hay nạp lại.
- Không đổi định dạng trả về và quỹ 6.144 byte của `fast_search`.
- Mỗi task kết thúc bằng `cd hub && cargo test --workspace` xanh và `cargo clippy --workspace --all-targets -- -D warnings` sạch.

## Review Focus
1. `feature_regex` rỗng → không sinh mã nào. Regex `""` khớp chuỗi rỗng ở mọi vị trí, nên phải chặn trước khi biên dịch.
2. Project có repo index mới (có chữ ký) lẫn repo index cũ (không chữ ký) → `symbol` tìm thấy ở repo mới, không trả `index_without_signatures` sai.
3. `fast_search` toàn project mà không repo nào có `discovery` meta → nhánh symbol gộp vẫn trả kết quả của từng repo, đúng giới hạn `limit` mỗi repo.
4. Cửa sổ `ROW_NUMBER()` có kết quả bằng điểm nhau → thứ tự phải tất định (`ORDER BY rank, n.id`), nếu không R10 dao động giữa các lần chạy.
5. `ctxhub.json` có `"feature_regex": ""` → được hiểu là tắt, không báo lỗi "must be a non-empty string" như `string_field` strict hiện nay (`core/src/config.rs:82-83`).

## Files that change
| File | Việc |
|---|---|
| `hub/crates/store/src/queries/fast_search.rs` | Gom các truy vấn MATCH theo repo thành truy vấn gộp theo `rsk`; fallback LIKE chỉ chạy một lần cho cả project |
| `hub/crates/store/tests/fast_search_scale.rs` (mới) | Đếm số câu lệnh MATCH bằng trace; so số lệnh giữa project 10 và 30 repo |
| `bench/fast-search-real.ts` (mới) | Đo p95 và lưu top-12 seed trên hub thật (chỉ đọc), so trước/sau |
| `hub/crates/index/src/build.rs` | Gom `c.symbols` cho mọi convention |
| `hub/crates/index/tests/symbols_any_lang.rs` (mới) | Symbol có chữ ký cho các fixture ngôn ngữ; số liệu mini-his không đổi |
| `hub/crates/store/src/queries/symbols.rs` | Lý do `index_without_signatures` cho `get_symbol` và `impact`; regex theo `rsk` ở dòng 97 |
| `hub/crates/store/tests/symbols_any_lang.rs` (mới) | Mode `symbol`/`impact` trên index generic có và không có chữ ký |
| `hub/crates/core/src/config.rs` | `impl Default for Conventions` (Generic), `feature_regex` mặc định theo convention, `""` nghĩa là tắt, đổi tên `HIS_SERVER_FEATURE_REGEX` |
| `hub/crates/core/src/features.rs` | `codes_in(text, patterns)`; regex rỗng → không mã |
| `hub/crates/plugin/src/repo.rs:95-120` | Dùng `Conventions::default()` và mặc định regex mới |
| `tests/fixtures/mini-his/ctxhub.json` (mới) | `{"conventions":"his-server"}`: fixture tự khai báo preset |
| `hub/crates/index/src/setup.rs:200`, `index/src/enroll.rs:224-292` | Ghi convention và regex theo mặc định mới |
| `hub/crates/store/src/repos.rs:205` | Lưu `""` là tắt (trừ his-server) |
| `hub/crates/store/src/feature_scope.rs` (mới) | `feature_patterns(c, project_id, repo)`: regex theo phạm vi lời gọi |
| `hub/crates/store/src/queries/{common,search,memory,history}.rs`, `store/src/notes.rs` | Thay `common::config()` bằng regex theo phạm vi |
| `hub/crates/store/tests/feature_scope.rs` (mới) | Regex theo repo, project, nhiều project; ghi chú |
| `hub/crates/core/tests/config.rs` | Thêm test mặc định (chỉ thêm, không sửa test cũ) |
| `ctxhub.json` (gốc repo) | `"feature_regex": ""` cho chính context-hub |
| `AGENTS.md`, `README.md`, `README.vi.md` | Mặc định convention, preset his-server, số ngôn ngữ |

## Order of work
C (Task 1–2) → A (Task 3–4) → B (Task 5–7) → nghiệm thu trên hub thật (Task 8).

### Task 1: Đo và khóa hành vi `fast_search` trước khi sửa

**Files:**
- Create: `hub/crates/store/tests/fast_search_scale.rs`
- Create: `bench/fast-search-real.ts`

**Interfaces:**
- Consumes: `ctxhub_store::queries::fast_search::{fast_search, FastSearchArgs}`, helper `common::{store_with_projects, ingest, mini_his, mini_ts}`
- Produces: test `match_statements_do_not_grow_with_repo_count`; script `bun bench/fast-search-real.ts --save <file>` / `--compare <file>`

- [x] **Step 1: Viết test đếm câu lệnh**

```rust
// Dựng project "p" gồm N repo: mini_ts() ingest dưới tên r0..rN-1. Một nửa số repo có discovery meta, nửa kia không có, để chạy cả hai nhánh.
// Bật trace_v2 SQLITE_TRACE_STMT, đếm sql chứa "MATCH". Gọi fast_search { query: "order", project: "p", depth: 1 }.
#[test]
fn match_statements_do_not_grow_with_repo_count() {
    let m10 = match_count(10);
    let m30 = match_count(30);
    assert!(m30 <= 6, "MATCH statements for 30 repos: {m30}");
    assert_eq!(m10, m30);
}
```

- [x] **Step 2: Chạy và thấy test đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test fast_search_scale`
Expected: FAIL, `MATCH statements for 30 repos: <số ≥ 30>`

- [x] **Step 3: Viết `bench/fast-search-real.ts`**

Script mở rộng từ `probe.ts`/`fs.ts` của phiên khảo sát. Đọc token ở `~/.config/ctxhub/token`, gọi `/mcp` trên `127.0.0.1:7777`, chỉ đọc. Bộ truy vấn:
- `đơn thuốc` depth 0 và depth 1,
- `prescription` depth 1,
- `PrescriptionService` depth 1,

tất cả trên project `medviet`, không truyền `repo`. Thêm `đơn thuốc` với `repo: "his-server"`. Mỗi truy vấn chạy 5 lần, in p50/p95.
- `--save <file>`: ghi JSON top-12 seed (`repo` + `id`) của từng truy vấn.
- `--compare <file>`: in số seed trùng trên 12.

- [x] **Step 4: Ghi mốc trước khi sửa**

Run: `bun bench/fast-search-real.ts --save /private/tmp/claude-503/fast-search-before.json`
Expected: in p95 mỗi truy vấn (mốc khoảng 8–73 s). Chép bảng số đo và thời gian từng phần (FTS, trigram, LIKE, symbol MATCH) vào Log của progress.md. Thời gian từng phần đo bằng `eprintln!` tạm, không commit.

- [x] **Step 5: Commit test đỏ đánh dấu `#[ignore]` và script**

Run: `git add hub/crates/store/tests/fast_search_scale.rs bench/fast-search-real.ts && git commit -m "test(store): fast_search MATCH count per project; real-hub probe"`
Expected: một commit. Test mang `#[ignore = "red until Task 2"]`; Task 2 gỡ dòng này.

### Task 2: `fast_search` gộp truy vấn theo `rsk`

**Files:**
- Modify: `hub/crates/store/src/queries/fast_search.rs:379-430` (seed FTS/trigram/LIKE), `:650-665` (nhánh symbol khi không có discovery)
- Test: `hub/crates/store/tests/fast_search_scale.rs`

**Interfaces:**
- Consumes: test của Task 1
- Produces:
  - `fn discovery_candidates(c: &Connection, rsks: &[String], fts: Option<&str>, trigram: Option<&str>, terms: &[String], limit_n: usize) -> Result<HashMap<String, Vec<DNode>>>`
  - `fn symbol_candidates(c: &Connection, rsks: &[String], fts: &str, limit: i64) -> Result<HashMap<String, Vec<DNode>>>`

- [x] **Step 1: Gỡ `#[ignore]` ở test Task 1, chạy và thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test fast_search_scale`
Expected: FAIL như Task 1 Step 2

- [x] **Step 2: Cài `discovery_candidates` và `symbol_candidates`**

- Mỗi nguồn chạy một câu lệnh cho mọi `rsk`: `n.rsk IN (SELECT value FROM json_each(?))`.
- Giới hạn mỗi repo bằng `ROW_NUMBER() OVER (PARTITION BY n.rsk ORDER BY rank, n.id)`, giữ đúng LIMIT 80 (FTS), 60 (trigram), `limit` (symbol).
- Trigram chỉ chạy cho các `rsk` có ít hơn `limit_n * 3` kết quả FTS, giữ đúng điều kiện ở dòng 400.
- LIKE chỉ chạy khi FTS và trigram rỗng trên **cả project**, với `LIMIT 60` cho cả câu lệnh.
- Vòng `for state in &states` đọc kết quả từ map thay vì tự truy vấn. Phần mở rộng đồ thị, chấm điểm và định dạng giữ nguyên.

- [x] **Step 3: Chạy test scale và toàn bộ test fast_search**

Run: `cd hub && cargo test -p ctxhub-store --test fast_search_scale && cargo test -p ctxhub-server --test fast_search && cargo test -p ctxhub-store --test fast_search_ingest`
Expected: PASS cả ba

- [x] **Step 4: Đo trên hub thật**

Run: `cd hub && cargo build --release && cp target/release/ctxhub ~/.local/bin/ctxhub`, khởi động lại server local (`ctxhub stop` rồi để plugin tự bật, hoặc `ctxhub serve`), rồi `bun bench/fast-search-real.ts --compare /private/tmp/claude-503/fast-search-before.json`
Expected:
- p95 ≤ 1,5 s cho mỗi truy vấn toàn project;
- p95 ≤ 100 ms cho truy vấn có `repo`;
- ≥ 10/12 seed trùng mỗi truy vấn.

Ghi bảng số đo vào Log của progress.md. Không đạt thì dừng và báo lại, không nới ngưỡng.

- [x] **Step 5: Commit**

Run: `git add hub/crates/store/src/queries/fast_search.rs hub/crates/store/tests/fast_search_scale.rs && git commit -m "perf(store): fast_search queries all repos of a project at once"`
Expected: một commit

### Task 3: Indexer ghi symbol có chữ ký cho mọi convention

**Files:**
- Modify: `hub/crates/index/src/build.rs:329-356`
- Create: `hub/crates/index/tests/symbols_any_lang.rs`

**Interfaces:**
- Consumes: `build_with_cache`, `BuildOptions`, `ParseCache` (như `index/tests/build_rust.rs:10-23`), `common::fixture_repo`
- Produces: `IndexJson.symbols` khác rỗng, mọi phần tử có `signature` khác rỗng, với mọi convention

- [x] **Step 1: Ghi mốc mini-his trước khi sửa**

Chạy build trên `mini-his` ở code hiện tại và ghi các con số dưới đây làm hằng trong test:
- `symbols.len()`, `calls.len()`, `endpoints.len()`, `handlers.len()`, `entities.len()`, `features.len()`,
- `graph.edges` có kind `calls`.

- [x] **Step 2: Viết test**

```rust
#[test]
fn every_language_fixture_lists_symbols_with_signatures() {
    for lang in ["rust", "typescript", "tsx", "python", "java", "go", "kotlin", "php", "ruby", "c", "swift", "scala", "bash", "csharp"] {
        let idx = build(fixture_repo(&format!("langs/{lang}")).path());
        assert!(!idx.symbols.is_empty(), "{lang}: no symbols");
        assert!(idx.symbols.iter().all(|s| !s.signature.is_empty()), "{lang}: symbol without signature");
    }
}
#[test]
fn a_generic_repo_symbol_matches_its_graph_symbol() {
    // langs/rust: mọi id trong idx.symbols có trong graph.symbols với cùng file và line
}
#[test]
fn mini_his_counts_are_unchanged() {
    // so với các hằng ghi ở Step 1, assert_eq! từng con số
}
```

- [x] **Step 3: Chạy và thấy 2 test đầu đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test symbols_any_lang`
Expected:
- FAIL `every_language_fixture_lists_symbols_with_signatures` và `a_generic_repo_symbol_matches_its_graph_symbol`. Fixture không có `ctxhub.json` hiện mặc định là his-server, nên nếu test đầu xanh sẵn thì phải viết fixture tạm có `ctxhub.json` `{"conventions":"generic"}` trong thư mục tạm của test.
- PASS `mini_his_counts_are_unchanged`.

- [x] **Step 4: Sửa `build.rs`**

- Gom `c.symbols` (dòng 341–353) ra ngoài `if cfg.conventions == Conventions::HisServer`.
- Phần gán feature/module theo đường dẫn (dòng 330–338), `collect_his_server` và `c.calls = resolve_calls(&files.cs)` ở lại trong nhánh his-server.

- [x] **Step 5: Chạy test, đo kích thước, commit**

Run: `cd hub && cargo test -p ctxhub-index && cargo run --release -p ctxhub -- index run --repo .. --dry-run` (hoặc lệnh build index ra file của `cli.rs` nếu không có `--dry-run`). So kích thước `index.json.gz` của context-hub với submission 682 (1.222.607 byte).
Expected: test PASS. Ghi kích thước trước/sau vào Log. Tăng quá 50% thì dừng và báo lại.
Commit: `git commit -m "feat(index): symbols with signatures for every convention"`

### Task 4: `symbol`/`impact` trên repo generic và lý do `index_without_signatures`

**Files:**
- Modify: `hub/crates/store/src/queries/symbols.rs:131-145` (`get_symbol`), `:329-343` (`impact`)
- Create: `hub/crates/store/tests/symbols_any_lang.rs`

**Interfaces:**
- Consumes: `IndexJson` do `ctxhub_index` dựng từ `tests/fixtures/langs/rust` (store đã có dev-dep `ctxhub-index`), hoặc helper `make_index`
- Produces: `fn unsigned_symbol_named(c: &Connection, scope: &Scope, name: &str) -> Result<bool>`; lý do mới `"index_without_signatures"`

- [x] **Step 1: Viết test**

```rust
#[test]
fn symbol_and_impact_find_a_function_of_a_generic_repo() {
    // ingest index build từ langs/rust (generic) vào project "p"; get_symbol(c, "p", <tên hàm có caller trong fixture>, None)
    // → SymbolResult::One, callers hoặc callees khác rỗng; impact(...) không rỗng
}
#[test]
fn an_old_index_without_signatures_says_so() {
    // cùng index nhưng xóa idx.symbols (chỉ còn graph.symbols) → get_symbol Empty reason "index_without_signatures"; impact cùng lý do
}
#[test]
fn a_name_that_exists_nowhere_is_still_symbol_not_found() {
    // reason "symbol_not_found"
}
#[test]
fn mixed_old_and_new_repos_find_the_new_one() {
    // repo A index cũ, repo B index mới cùng có hàm `run` → One (ở B), không phải index_without_signatures
}
```

- [x] **Step 2: Chạy và thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test symbols_any_lang`
Expected:
- FAIL `an_old_index_without_signatures_says_so` (đang trả `symbol_not_found`);
- PASS các test còn lại sau Task 3.

- [x] **Step 3: Cài `unsigned_symbol_named`**

- Chỉ chạy khi `find_symbols` rỗng.
- Truy vấn `node` có `kind = 'symbol'`, cùng tên, `rsk` trong scope, `json_extract(attrs,'$.signature') IS NULL`, `LIMIT 1`.

- [x] **Step 4: Chạy test store và server**

Run: `cd hub && cargo test -p ctxhub-store && cargo test -p ctxhub-server --test hub_tool --test hub_overview`
Expected: PASS

- [x] **Step 5: Commit**

Run: `git commit -am "feat(store): symbol and impact explain an index without signatures"` (kèm file test mới)
Expected: một commit

### Task 5: Mặc định convention trung lập

**Files:**
- Modify: `hub/crates/core/src/config.rs:157-190` (`load_repo_config`)
- Modify: `hub/crates/plugin/src/repo.rs:95-102`, `hub/crates/index/src/setup.rs:195-202`, `hub/crates/index/src/enroll.rs:277-281`
- Test: `hub/crates/core/tests/config.rs` (thêm test cuối file)

**Interfaces:**
- Produces: `impl Default for Conventions` trả `Conventions::Generic` trong `ctxhub_core::config`. Không có ngoại lệ theo tên repo hay thư mục (anh Hai chốt).
- Create: `tests/fixtures/mini-his/ctxhub.json` = `{"conventions":"his-server"}`

- [x] **Step 1: Viết test**

```rust
#[test]
fn a_repo_without_config_is_generic() { /* thư mục tạm "shop-api" → Conventions::Generic */ }
#[test]
fn a_repo_named_his_server_without_config_is_generic() { /* thư mục tên his-server, không cấu hình → Generic */ }
#[test]
fn a_his_layout_without_config_is_generic() { /* có HIS.API/ và HIS.Server/, không cấu hình → Generic */ }
#[test]
fn a_declared_convention_wins() { /* ctxhub.json {"conventions":"generic"} trong thư mục his-server → Generic */ }
```

- [x] **Step 2: Chạy và thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-core --test config`
Expected: FAIL `a_repo_without_config_is_generic` (đang trả HisServer)

- [x] **Step 3: Đặt mặc định `Generic` ở 4 chỗ, thêm fixture config**

- `load_repo_config`, `plugin/src/repo.rs::to_config` dùng `Conventions::default()`.
- `enroll.rs:277` bỏ nhánh so tên `his-server`, dùng `Conventions::default()`.
- `setup.rs:200` ghi `"generic"` (theo `Conventions::default()`) thay cho chuỗi cứng `"his-server"`.
- Tạo `tests/fixtures/mini-his/ctxhub.json`.
- `store/src/queries/common.rs:92` được xử lý ở Task 7.

- [x] **Step 4: Chạy toàn bộ test**

Run: `cd hub && cargo test --workspace`
Expected: PASS. Test đỏ vì fixture mini-his giờ có `ctxhub.json` (ví dụ test kiểm "chưa có ctxhub.json", `index/tests/cli_tool.rs:206,221`) thì sửa code nếu đó là lỗi thật. Nếu test cần đúng một fixture không có `ctxhub.json` thì dừng, ghi tên test vào progress.md và báo anh Hai; không sửa assert.

- [x] **Step 5: Commit**

Run: `git add tests/fixtures/mini-his/ctxhub.json && git commit -am "feat(core): generic is the default convention"`
Expected: một commit

### Task 6: `feature_regex` mặc định tắt, `""` nghĩa là tắt

**Files:**
- Modify: `hub/crates/core/src/config.rs:35` (đổi tên `HIS_SERVER_FEATURE_REGEX`), `:74-86` (`string_field`: cho phép `""` riêng với `feature_regex`), `:180-183`
- Modify: `hub/crates/core/src/features.rs:18-60`
- Modify: `hub/crates/store/src/repos.rs:205-209`, `hub/crates/index/src/enroll.rs:228,290`, `hub/crates/plugin/src/repo.rs` (regex mặc định)
- Test: `hub/crates/core/tests/config.rs`, `hub/crates/store/tests/repos.rs` (thêm test)

**Interfaces:**
- Consumes: `Conventions::default()` (Task 5)
- Produces:
  - `pub fn default_feature_regex(c: Conventions) -> &'static str`: `HIS_SERVER_FEATURE_REGEX` cho HisServer, `""` cho loại khác;
  - `pub fn codes_in(text: &str, patterns: &[&str]) -> Vec<String>` trong `ctxhub_core::features`: bỏ qua pattern rỗng hoặc không hợp lệ, giữ thứ tự xuất hiện, không trùng;
  - `extract_feature_codes(text, cfg)` gọi `codes_in(text, &[&cfg.feature_regex])`.

- [x] **Step 1: Viết test**

```rust
#[test]
fn empty_feature_regex_finds_no_codes() {
    assert!(codes_in("M02F00720 abc", &[""]).is_empty());
    assert_eq!(codes_in("x M02F00720 y", &[HIS_SERVER_FEATURE_REGEX]), vec!["M02F00720"]);
}
#[test]
fn generic_repo_defaults_to_no_feature_regex() { /* load_repo_config thư mục "shop-api" → feature_regex == "" */ }
#[test]
fn ctxhub_json_empty_feature_regex_turns_codes_off() { /* ctxhub.json {"conventions":"his-server","feature_regex":""} → Ok, feature_regex == "" */ }
#[test]
fn feature_of_path_without_regex_is_empty() { /* cfg regex "" → PathFeature::default() cho "HIS.Server/M02/M02F00720Service.cs" */ }
// store/tests/repos.rs
#[test]
fn enrolling_a_generic_repo_with_empty_regex_stores_empty() { /* đọc lại cột feature_regex == "" */ }
#[test]
fn enrolling_his_server_with_empty_regex_stores_the_his_server_regex() { /* giữ hành vi cũ cho his-server */ }
```

- [x] **Step 2: Chạy và thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-core --test config && cargo test -p ctxhub-store --test repos`
Expected: FAIL các test mới

- [x] **Step 3: Cài đặt**

- `string_field` vẫn strict cho các khóa khác.
- `feature_regex` dùng hàm đọc riêng: `""` → `Some("")`.
- Trong `load_repo_config`: `user.feature_regex.or(cached.feature_regex).unwrap_or_else(|| default_feature_regex(conventions).into())`.

- [x] **Step 4: Chạy toàn bộ test**

Run: `cd hub && cargo test --workspace`
Expected: PASS. Quy tắc với test đỏ như Task 5 Step 4.

- [x] **Step 5: Commit**

Run: `git commit -am "feat(core): feature codes only where a repo asks for them"`
Expected: một commit

### Task 7: Server lấy `feature_regex` theo phạm vi lời gọi

**Files:**
- Create: `hub/crates/store/src/feature_scope.rs`, `hub/crates/store/tests/feature_scope.rs`
- Modify:
  - `hub/crates/store/src/queries/common.rs:86-100` (xóa `config()`),
  - `queries/search.rs:92`, `queries/memory.rs:876`, `queries/history.rs:354`, `queries/symbols.rs:97`,
  - `hub/crates/store/src/notes.rs:289-296`.

**Interfaces:**
- Consumes: `codes_in` (Task 6)
- Produces: `pub fn feature_patterns(c: &Connection, project: Option<i64>, repo: Option<&str>) -> Result<Vec<String>>`. Trả các `feature_regex` khác rỗng, không trùng, trong phạm vi:
  - project và repo → regex của repo đó;
  - chỉ project → regex của mọi repo trong project;
  - không có project → regex của mọi repo.

  Kết quả lấy từ bảng `repos`. Cache theo `prepare_cached`.

- [x] **Step 1: Viết test**

```rust
#[test]
fn patterns_follow_the_scope() {
    // project p: repo a regex HIS_SERVER_FEATURE_REGEX, repo b regex ""; project q: repo c regex "(?<![A-Z])TK-[0-9]+"
    // (Some(p), Some("b")) → []; (Some(p), Some("a")) → [his]; (Some(p), None) → [his]; (None, None) → [his, tk]
}
#[test]
fn a_note_on_a_repo_without_regex_stores_no_feature_codes() {
    // ghi chú body "sửa M02F00720" trên repo b → note.features rỗng; trên repo a → ["M02F00720"]
}
#[test]
fn search_codes_use_the_project_patterns() {
    // search q "TK-12" trong project q → mã "TK-12" được nhận (quan sát qua kết quả feature của search); trong project p → không
}
```

- [x] **Step 2: Chạy và thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test feature_scope`
Expected: FAIL (chưa có `feature_scope`)

- [x] **Step 3: Cài `feature_patterns`, thay 5 chỗ dùng `config()`**

- `symbols.rs:97` dùng regex của repo chứa symbol (từ `state.repo` của `rsk`).
- `notes.rs` dùng repo của ghi chú; ghi chú không có repo thì dùng regex của cả project.
- Ghi chú cũ không tính lại.

- [x] **Step 4: Chạy toàn bộ test và đo độ trễ hook**

Run: `cd hub && cargo test --workspace && cargo test --release -p ctxhub-plugin --test latency`
Expected: PASS, p95 < 300 ms

- [x] **Step 5: Commit**

Run: `git commit -am "feat(store): feature codes follow the repo or project in scope"` (kèm file mới)
Expected: một commit

### Task 8: Nghiệm thu trên hub thật và tài liệu

**Files:**
- Create: `ctxhub.json` (gốc repo) với `{"project":"context-hub","repo":"context-hub","conventions":"generic","feature_regex":""}`. Nếu file đã có thì chỉ thêm `feature_regex`.
- Modify:
  - `AGENTS.md`: mục Architecture; sửa "16 ngôn ngữ" thành số đếm được trong `lang.rs`; thêm mặc định convention và preset his-server.
  - `README.md`, `README.vi.md`: mục cấu hình `ctxhub.json`.

**Interfaces:**
- Consumes: binary release từ Task 2–7

- [x] **Step 1: Build, cài binary, index lại context-hub**

Run: `cd hub && cargo build --release && cp target/release/ctxhub ~/.local/bin/ctxhub && cd .. && ctxhub index run --repo .`
Expected: submission mới cho `context-hub@master`

- [x] **Step 2: Kiểm R2 và R6 qua MCP**

Gọi tool `hub` với `{mode:"symbol", q:"ensure_server", project:"context-hub"}`.
Expected: `server.rs:131`, có caller hoặc callee.

Gọi `hub` với `{mode:"feature", q:"M02F00720", project:"context-hub", repo:"context-hub"}`.
Expected: không trả tính năng nhiễu. Spec R6 đặt tên lý do `no_feature_regex`; nếu đường `feature` hiện tại không trả được lý do này thì thêm vào `hub_tool.rs` kèm test trong `server/tests/hub_tool.rs`.

- [x] **Step 3: Kiểm R3 trên dữ liệu MedViet**

Nếu máy có checkout his-server: index lại ở cùng commit với submission 719 và so số symbol, `calls`, endpoint, handler, entity, feature với 719. Nếu không có checkout: ghi rõ "chỉ kiểm trên fixture mini-his (Task 3)".
Chạy `bun bench/fast-search-real.ts --compare /private/tmp/claude-503/fast-search-before.json` lần cuối.

- [x] **Step 4: Sửa tài liệu**

Run: `grep -n "16 ngôn ngữ" AGENTS.md README*.md`
Expected: không còn dòng nào sai số.

- [x] **Step 5: Kiểm toàn bộ, commit**

Run: `cd hub && cargo build --release && cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`
Expected: build xong, test PASS, clippy sạch. Dán output vào Log.
Commit: `git commit -am "docs: default convention, his-server preset, language count; context-hub turns feature codes off"` (kèm `ctxhub.json`)

## Risks
- **Chỗ chậm của `fast_search` không phải số lệnh MATCH.** Task 1 Step 4 đo từng phần trước khi sửa. Nếu không đạt R9, Task 2 Step 4 dừng và báo lại, không nới ngưỡng.
- **Đổi mặc định convention làm đỏ test dựa vào mặc định his-server.** `tests/fixtures/mini-his` không có `ctxhub.json` và 23 file test dùng nó. Task 5 thêm `ctxhub.json` khai báo his-server vào fixture (anh Hai duyệt); không có ngoại lệ his-server trong code. Các fixture `langs/*` chuyển sang generic, đúng ý định. Task 5 Step 4 chạy toàn bộ test và dừng nếu phải sửa assert.
- **Index phình to.** Task 3 Step 5 đo và dừng khi tăng quá 50%.
- **Đụng với change `hub-find-ranking`** trong `store/src/queries/`. Change này làm trước; change kia rebase sau.
- **Index lại context-hub ghi lên hub thật.** Đây là hub local của anh, cùng luồng với hook `post-commit` thường ngày. Chỉ thêm một submission, không xóa gì.

## Proof
| R | Chứng minh |
|---|---|
| R1 | `index/tests/symbols_any_lang.rs::every_language_fixture_lists_symbols_with_signatures`, `a_generic_repo_symbol_matches_its_graph_symbol` |
| R2 | `store/tests/symbols_any_lang.rs::symbol_and_impact_find_a_function_of_a_generic_repo`; Task 8 Step 2 (`ensure_server` trên hub thật) |
| R3 | `index/tests/symbols_any_lang.rs::mini_his_counts_are_unchanged`; Task 8 Step 3; `cargo test --workspace` xanh |
| R4 | `store/tests/symbols_any_lang.rs::an_old_index_without_signatures_says_so`, `mixed_old_and_new_repos_find_the_new_one` |
| R5 | `core/tests/config.rs::a_repo_without_config_is_generic`, `a_repo_named_his_server_without_config_is_generic`, `a_his_layout_without_config_is_generic`, `a_declared_convention_wins` |
| R6 | `core/tests/config.rs::empty_feature_regex_finds_no_codes`, `generic_repo_defaults_to_no_feature_regex`, `feature_of_path_without_regex_is_empty`; Task 8 Step 2 |
| R7 | `store/tests/repos.rs::enrolling_a_generic_repo_with_empty_regex_stores_empty`, `enrolling_his_server_with_empty_regex_stores_the_his_server_regex`; `core/tests/config.rs::ctxhub_json_empty_feature_regex_turns_codes_off` |
| R7b | `store/tests/feature_scope.rs` (3 test) |
| R8 | `mini_his_counts_are_unchanged` (his-server vẫn chạy); `every_language_fixture_lists_symbols_with_signatures` chạy dưới generic không sinh mã tính năng |
| R9 | Task 2 Step 4, Task 8 Step 3: `bench/fast-search-real.ts` p95 ≤ 1,5 s toàn project, ≤ 100 ms có repo |
| R10 | `bench/fast-search-real.ts --compare`: ≥ 10/12 seed trùng; `server/tests/fast_search.rs` xanh |
| R11 | `store/tests/fast_search_scale.rs::match_statements_do_not_grow_with_repo_count` (đỏ ở Task 1, xanh ở Task 2) |
| R12 | `cargo test --release -p ctxhub-plugin --test latency` (Task 7 Step 4) |
| R13 | Không đổi schema. Nếu Task 2 phải đổi thì dừng và báo theo spec |
| R14 | Task 8 Step 4 |
