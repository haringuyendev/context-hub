# Plan: Context Hub bản Rust: viết lại bản hiện tại, index mọi ngôn ngữ, một đồ thị chung (from spec.md 2026-11-27)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Một binary Rust `ctxhub` thay toàn bộ bản Bun (server, indexer, plugin, gói cài) mà giữ contract, index được mọi ngôn ngữ có grammar tree-sitter và trả lời trên một đồ thị chung trong SQLite.

**Architecture:** Cargo workspace `hub/` gồm 6 crate (`core`, `store`, `index`, `server`, `plugin`, `ctxhub`). `index` parse song song bằng tree-sitter native, xuất `IndexJson`. `store` ingest vào bảng `node`/`edge`, tính cụm Leiden và phần tổng hợp. `server` (Axum) phục vụ REST và `/mcp`. `plugin` chạy hook, bridge và sandbox mà không mở runtime nặng. Test TS hộp trắng được chuyển sang `cargo test` theo bảng ánh xạ; test TS hộp đen chạy với binary qua `CTXHUB_BIN`.

**Tech Stack:** Rust stable (cargo 1.94.1), tokio, axum, rmcp, rusqlite (`bundled`), tree-sitter + crate grammar, rayon, serde/serde_json, flate2, reqwest (rustls), clap, zip + quick-xml, crate PDF thuần Rust, sha2, regex, fs2 (flock); bun chỉ còn cho test hộp đen và bench.

**Spec:** `sdlc/changes/2026-11-26-context-hub-rust-port/spec.md`

## Global Constraints
- Bản Rust thay bản Bun một lần khi đủ chức năng, không chạy lẫn hai bản trong thời gian chuyển **(Hai)**.
- Dữ liệu runtime chỉ nằm dưới `CTXHUB_DATA` và `CTXHUB_CONFIG_DIR`. Test dùng thư mục tạm. Code không tích hợp hệ thống ngoài (GitLab, Lark, Drive, Jira).
- Token vẫn lưu dạng SHA-256 hex. Log tool chỉ ghi kích thước payload, không ghi nội dung. Secret được che trước khi ghi index, với cùng bộ mẫu như `engine/secrets.ts`.
- Khi thiết kế mới (R25–R27) cho kết quả khác điều một test hiện có khẳng định, test thắng. Độ trung tâm chỉ dùng để phá thế hòa khi thứ hạng bản Bun bằng nhau.
- Chỉ build cho macOS arm64 và x64; không dùng API chỉ có trên macOS khi đã có cách đa nền tảng.
- `store` không phụ thuộc `server`, `index` không phụ thuộc `store`. Hook và bridge không khởi tạo tokio runtime nhiều luồng hay mở SQLite khi không cần.
- Mỗi test Rust chuyển từ TS giữ cùng ca, cùng dữ liệu vào/ra (Hai, 2026-11-27). Không sửa test TS còn giữ (nhóm A) ngoài cách khởi chạy trong helper.
- Không chép mã Graphify hay GitNexus.
- Tên package Cargo có tiền tố `ctxhub-` (`ctxhub-core`, `ctxhub-store`, `ctxhub-index`, `ctxhub-server`, `ctxhub-plugin`) vì `core` trùng crate chuẩn của Rust; thư mục vẫn là `hub/crates/<tên ngắn>/`. Trong plan, `core::x` nghĩa là `ctxhub_core::x`, tương tự cho các crate khác.
- Mọi lệnh kiểm chạy kèm tiền tố `CTXHUB_RAW=1` khi chạy trong phiên Claude Code có plugin (hook sandbox chặn build/test).

## Review Focus
- Hub thật có dữ liệu bản Bun, server Bun còn chạy hoặc WAL còn mở khi `admin migrate` → lệnh từ chối và báo cần dừng server; khi chạy được thì sao lưu trước, và `users`, ghi chú, tri thức, phiên, `fs_*` còn nguyên sau migrate (Task 3).
- Nhiều hook cùng lúc khi hub tắt → chỉ một server được bật, các hook khác chờ `/health` rồi dùng chung (Task 23).
- File nguồn lỗi cú pháp, không phải UTF-8 hoặc rất lớn (> 1 MB, minified) → indexer bỏ qua, ghi vào `warnings` với lý do, không panic, phần còn lại của repo vẫn được index (Task 4).
- Token tạo bởi bản Bun đăng nhập được với server Rust; token sai hoặc đã thu hồi → 401 với cùng thân lỗi như bản Bun (Task 2, Task 17).
- `hub_exec` khi máy không có bun/node → lỗi rõ ràng nêu runtime thiếu; script chạy quá timeout → cả nhóm tiến trình bị kill và kết quả trả `exit_code` 124 (Task 25).

## Files that change

| File | Việc |
|---|---|
| `hub/Cargo.toml` | khai báo workspace, phiên bản dependency dùng chung, profile release (`lto = "thin"`, `codegen-units = 1`, `strip = true`) |
| `hub/crates/core/src/config.rs` | đọc `ctxhub.json`, `config.json`, `token`, biến môi trường (R7) |
| `hub/crates/core/src/secrets.rs` | che secret theo bộ mẫu của `engine/secrets.ts` (R8) |
| `hub/crates/core/src/format.rs` | kiểu `IndexJson` (+ `Graph`, `DiscoveryGraph`) khớp từng trường JSON với `engine/types.ts`, `engine/graph/types.ts`, `engine/graph/discovery-types.ts`; `FORMAT_VERSION`, `FIELDS`, kiểm hợp lệ (R9) |
| `hub/crates/core/src/text.rs` | hàm văn bản dùng chung của `src/text.ts` |
| `hub/crates/store/src/schema.rs` | DDL: bảng người dùng giữ nguyên + đồ thị chung (R23) |
| `hub/crates/store/src/migrate.rs` | chuyển hub Bun sang schema mới (Design › Schema) |
| `hub/crates/store/src/{auth,repos,submissions,usage,toollog}.rs` | bản Rust của file `src/` cùng tên |
| `hub/crates/store/src/ingest.rs` | ghi `IndexJson` vào `node`/`edge`/`chunk`/`commit`, tăng dần theo hash file (R28) |
| `hub/crates/store/src/ingest_discovery.rs` | nạp DiscoveryGraph / Graphify `graph.json` (R10) |
| `hub/crates/store/src/community.rs` | Leiden có seed (R25) |
| `hub/crates/store/src/summary.rs` | tổng hợp cụm và tính năng lúc ingest (R26) |
| `hub/crates/store/src/{knowledge,notes,sessions,handoff,candidates,documents,session_mask}.rs` | bản Rust của file `src/` cùng tên |
| `hub/crates/store/src/queries/*.rs` | mỗi file `src/queries/*.ts`, `src/feature-search.ts`, `src/hint.ts` thành một file cùng tên, đọc đồ thị chung (R24, R27) |
| `hub/crates/store/src/backup.rs` | `backup`/`restore` của `src/local.ts` |
| `hub/crates/index/src/lang.rs` | bảng ngôn ngữ: đuôi file → grammar + query (R18, R19) |
| `hub/crates/index/queries/<lang>/tags.scm` | query định nghĩa/tham chiếu/import/gọi cho từng ngôn ngữ |
| `hub/crates/index/src/tags.rs` | chạy query trên cây cú pháp → `FileFacts` (R17) |
| `hub/crates/index/src/{csharp,typescript}.rs` | phần riêng C#/TS mà `engine/csharp.ts`, `engine/typescript.ts` đang làm (thuộc tính, chữ ký, body) trên cùng cây |
| `hub/crates/index/src/resolve.rs` | phân giải lời gọi như `engine/graph/resolve.ts`, `engine/calls.ts` |
| `hub/crates/index/src/conventions.rs` | quy ước his-server của `engine/extract/*` |
| `hub/crates/index/src/frameworks/{aspnet,hisserver,mediatr,di,express,nest,next,fastapi,flask,django,spring,axum,actix}.rs` | mỗi file một framework (R20) |
| `hub/crates/index/src/{entities,route_path,contracts,flows}.rs` | bản Rust của `engine/graph/` cùng tên |
| `hub/crates/index/src/{walk,git,cache,docs,features,folder,generic,assemble,build}.rs` | bản Rust của `engine/` cùng tên |
| `hub/crates/index/src/discovery.rs` | `normalizeGraphifyJson` và dựng DiscoveryGraph từ đồ thị code |
| `hub/crates/index/src/{enroll,setup,submit}.rs` | lệnh CLI của `engine/` cùng tên |
| `hub/crates/server/src/app.rs` | `Router` với 16 route (R3) |
| `hub/crates/server/src/{api,auth_mw,rate}.rs` | handler REST, xác thực bearer + vai, giới hạn tần suất |
| `hub/crates/server/src/mcp/{mod,tools,hub_tool,instructions,reply}.rs` | `/mcp`: transport, 15 tool, tool `hub` 8 mode, `instructions` theo vai, khuôn trả lời có trần |
| `hub/crates/server/src/{admin,local,allow_run_tool}.rs` | lệnh admin (R5), `init` + settings Claude |
| `hub/crates/plugin/src/{hub_client,config,repo,adapters,render,frame,journal,work,usage}.rs` | bản Rust của `plugin/core/` cùng tên |
| `hub/crates/plugin/src/events/*.rs` | mỗi file `plugin/core/events/*.ts` thành một file cùng tên |
| `hub/crates/plugin/src/{session_log,session_index,session_track}.rs` | nhật ký phiên |
| `hub/crates/plugin/src/server.rs` | `ensure_server` có file khóa (R12) |
| `hub/crates/plugin/src/{sandbox_policy,sandbox_config,bash_rules,output_store}.rs` | sandbox và kho output (R13, R14) |
| `hub/crates/plugin/src/tools/*.rs` + `local_tools.rs` | 9 tool cục bộ |
| `hub/crates/plugin/src/{script_run,sdk_server}.rs`, `hub/crates/plugin/assets/sdk-prelude.js` | chạy script `hub_exec` và endpoint loopback cho SDK (R15) |
| `hub/crates/plugin/src/bridge.rs` | cầu nối MCP stdio ↔ `/mcp` + tool cục bộ |
| `hub/crates/plugin/src/install/{codex,antigravity,plugin}.rs` | gói cài (R16) |
| `hub/crates/ctxhub/src/main.rs` | clap: `serve`, `admin`, `index`, `hook`, `stop`, `bridge`, `install` (R31) |
| `tests/plugin-hook-harness.ts`, `tests/hub-synthetic.ts` | helper: chỉ đổi cách khởi chạy sang binary (`CTXHUB_BIN`) và cách nạp dữ liệu sang lệnh của binary |
| `tests/fixtures/langs/<lang>/` | repo mẫu nhỏ cho từng ngôn ngữ R18 và framework R20 |
| `bench/compare.ts` | đo hai bản và so his-server (R22, R29, R35) |
| `plugin/hooks/hooks.json`, `plugin/.claude-plugin/plugin.json`, `plugin/.mcp.json`, `.gitignore`, `AGENTS.md`, `README.md`, `package.json` | đổi bản ở Task 33 |

### Ánh xạ test (Hai yêu cầu)
**Nhóm A — giữ TS, chạy với binary:** `plugin-bridge`, `plugin-folder`, `plugin-handoff`, `plugin-latency-session`, `plugin-prompt`, `plugin-session-log-off`, `plugin-session-start`, `server-tools-size`, `bench-*` (6 file). Chỉ helper đổi (Task 27).

**Nhóm B — chuyển sang `cargo test`, bản TS xóa ở Task 33:** mỗi dòng là file TS → crate/tests file Rust → task.

| TS | Rust | Task |
|---|---|---|
| engine-secrets, engine-config, server-text | core/tests/{secrets,config,text}.rs | 1 |
| server-db, server-auth, server-log-scrub | store/tests/{db,auth,log_scrub}.rs | 2 |
| (mới) migrate | store/tests/migrate.rs | 3 |
| (mới) langs | index/tests/langs.rs | 4 |
| engine-csharp, engine-csharp-init, engine-calls | index/tests/{csharp,csharp_init,calls}.rs | 5 |
| engine-typescript, engine-graph-resolve | index/tests/{typescript,graph_resolve}.rs | 6 |
| engine-extract, engine-docs | index/tests/{extract,docs}.rs | 7 |
| engine-graph-entry, engine-graph-contracts | index/tests/{graph_entry,graph_contracts}.rs | 8 |
| engine-graph-flows | index/tests/graph_flows.rs | 9 |
| engine-build, engine-generic, engine-git, engine-discovery | index/tests/{build,generic,git,discovery}.rs | 10 |
| server-ingest, server-submissions, server-graph-ingest, server-documents, server-memory-ingest, server-fast-search-ingest, engine-graph-build | store/tests/{ingest,submissions,graph_ingest,documents,memory_ingest,fast_search_ingest,graph_build}.rs | 11 |
| (mới) community, summary | store/tests/{community,summary}.rs | 12 |
| server-queries, server-ref, server-flows, server-graph-impact | store/tests/{queries,ref,flows,graph_impact}.rs | 13 |
| server-knowledge, server-notes, server-memory-queries, server-candidates, server-sessions, server-handoff, server-usage | store/tests/{knowledge,notes,memory_queries,candidates,sessions,handoff,usage}.rs | 14 |
| server-hub-tool, server-hub-overview, server-fast-search, server-feature-search, server-features-tool, server-read-caps, server-reply, server-hint | server/tests/{hub_tool,hub_overview,fast_search,feature_search,features_tool,read_caps,reply,hint}.rs | 15 |
| server-http, server-usage-route, server-memory-http, server-repos, desktop-bridge, server-tool-annotations, data-format | server/tests/{http,usage_route,memory_http,repos,desktop_bridge,tool_annotations,data_format}.rs | 16 |
| server-instructions | server/tests/instructions.rs | 17 |
| server-admin-init, local-backup, bench-seed | server/tests/{admin_init,local_backup,bench_seed}.rs | 18 |
| engine-enroll, engine-folder, plugin-tool | index/tests/{enroll,folder,cli_tool}.rs | 19 |
| plugin-config, plugin-repo, plugin-render, plugin-knowledge, plugin-adapters, plugin-multi-repo, plugin-frame, plugin-work, plugin-action-line | plugin/tests/{config,repo,render,knowledge,adapters,multi_repo,frame,work,action_line}.rs | 20 |
| plugin-session-log, plugin-stop, plugin-search-hint, plugin-hooks | plugin/tests/{session_log,stop,search_hint,hooks}.rs | 21 |
| plugin-server | plugin/tests/server.rs | 22 |
| plugin-sandbox-policy, plugin-sandbox-config, plugin-bash-rules, plugin-sandbox-hook, plugin-sandbox-store, plugin-store-v2 | plugin/tests/{sandbox_policy,sandbox_config,bash_rules,sandbox_hook,sandbox_store,store_v2}.rs | 23 |
| plugin-sandbox-run, plugin-script-run, plugin-script-sdk, plugin-tool-exec, plugin-tool-batch, plugin-final-fixes | plugin/tests/{sandbox_run,script_run,script_sdk,tool_exec,tool_batch,final_fixes}.rs | 24 |
| plugin-tool-fetch, plugin-tool-find, plugin-tool-index, plugin-tool-ops, plugin-tool-resume, plugin-sandbox-tools, plugin-review-fixes | plugin/tests/{tool_fetch,tool_find,tool_index,tool_ops,tool_resume,sandbox_tools,review_fixes}.rs | 25 |
| plugin-latency | plugin/tests/latency.rs | 27 |
| codex-adapter, antigravity-adapter | plugin/tests/{codex_adapter,antigravity_adapter}.rs | 28 |

Khẳng định nào nêu chính cách khởi chạy Bun (ví dụ `plugin-hooks` kiểm `mcpServers.context-hub.command == "bun"` và đường dẫn `.ts`) thì bản Rust kiểm đường dẫn binary tương ứng. Đây là phần của việc viết lại test mà Hai đã cho phép; mỗi chỗ như vậy ghi chú `// launch: was bun …` ngay trên khẳng định.

## Order of work
Task 1–3 (M0) → 4–10 (M1) → 11–19 (M2) → 20–28 (M3) → 29–31 (M4) → 32–33 (M5). Trong M1, Task 5–9 phụ thuộc Task 4; trong M3, Task 21–26 phụ thuộc Task 20.

## Risks
- **rmcp không hỗ trợ bearer theo user hoặc `instructions` theo vai.** Task 17 Step 1 kiểm trước; nếu không được thì tự viết JSON-RPC Streamable HTTP trên axum, và test `server-instructions` + `server-http` là chốt.
- **Grammar tree-sitter lệch phiên bản ABI.** Task 4 Step 1 chốt một phiên bản `tree-sitter` dùng được cho cả 16 grammar trước khi viết query; grammar nào không khớp thì ghi vào Log và đưa ngôn ngữ đó về `generic` (R21), không chặn task.
- **Crate PDF cho văn bản khác `unpdf`.** Task 11 chạy test `server-documents` với fixture PDF hiện có; nếu lệch thì thử crate thứ hai rồi mới hỏi Hai.
- **Test chuyển sai nghĩa.** Mỗi file Rust ghi tên file TS gốc, review đối chiếu theo bảng ánh xạ và đếm số ca hai bên.
- **Đổi R9 do test:** `tests/data-format.test.ts` khẳng định `format_version` là `"1"`. Vì test thắng, bản Rust giữ `FORMAT_VERSION = "1"`; trường mới (ngôn ngữ, symbol/cạnh tổng quát) là trường tùy chọn thêm vào, như `graph` và `discovery_graph` đã từng thêm. Thay cho câu "báo `"2"`" của R9 (Claude quyết trước đó); cần Hai xác nhận khi duyệt plan.
- **Dữ liệu thật.** Không task nào trước Task 33 đụng `~/.ctxhub`. Task 3 test trên bản sao tạo trong thư mục tạm.

## Proof
| R | Chứng minh |
|---|---|
| R1 | Task 33: plugin 1.0.0 gọi binary; trước Task 33 `git grep -n "hub/target" plugin` rỗng |
| R2 | Task 33: `git ls-files src engine 'plugin/**/*.ts' codex/install.ts antigravity/install.ts` rỗng |
| R3 | server/tests/http.rs, repos.rs, usage_route.rs, memory_http.rs, desktop_bridge.rs (Task 16) |
| R4 | server/tests/hub_tool.rs, fast_search.rs, instructions.rs, tool_annotations.rs + nhóm A `server-tools-size` (Task 15–17, 27) |
| R5 | server/tests/admin_init.rs, local_backup.rs, store/tests/log_scrub.rs (Task 2, 18) |
| R6 | index/tests/enroll.rs, folder.rs, cli_tool.rs, plugin/tests/hooks.rs (post-commit) (Task 19, 21) |
| R7 | core/tests/config.rs, plugin/tests/config.rs, sandbox_config.rs (Task 1, 20, 23) |
| R8 | core/tests/secrets.rs, store/tests/auth.rs (token Bun), tool log chỉ có `bytes` trong http.rs (Task 1, 2, 16) |
| R9 | server/tests/data_format.rs; store/tests/ingest.rs nạp submission v1 cũ và index Rust có trường mới (Task 11, 16) |
| R10 | index/tests/discovery.rs, store/tests/fast_search_ingest.rs (Task 10, 11) |
| R11 | plugin/tests/hooks.rs, session_log.rs, stop.rs + nhóm A `plugin-session-start`, `plugin-prompt` (Task 21, 27) |
| R12 | plugin/tests/server.rs, ca `concurrent_hooks_start_one_server` (Task 22) |
| R13 | plugin/tests/sandbox_*.rs, tool_*.rs, bash_rules.rs (Task 23–25) |
| R14 | plugin/tests/store_v2.rs, ca `reads_store_written_by_bun` (Task 23) |
| R15 | plugin/tests/script_sdk.rs, tool_exec.rs, ca `no_runtime_gives_clear_error` (Task 24) |
| R16 | plugin/tests/codex_adapter.rs, antigravity_adapter.rs (Task 28) |
| R17 | index/tests/langs.rs (Task 4) |
| R18 | index/tests/langs.rs: một ca cho mỗi ngôn ngữ trong 16 ngôn ngữ (Task 4) |
| R19 | index/tests/langs.rs, ca `registry_lists_query_dir_for_every_language` (Task 4) |
| R20 | index/tests/graph_entry.rs (C#/TS), index/tests/frameworks_python.rs, frameworks_java.rs, frameworks_rust.rs (Task 8, 29–31) |
| R21 | index/tests/generic.rs (Task 10) |
| R22 | `bun bench/compare.ts parity --repo ~/MedViet/Backend/his-server` in `parity: ok` (Task 32) |
| R23 | store/tests/graph_ingest.rs, migrate.rs (Task 3, 11) |
| R24 | store/tests/queries.rs, server/tests/hub_tool.rs, hub_overview.rs (Task 13, 15) |
| R25 | store/tests/community.rs (Task 12) |
| R26 | store/tests/summary.rs, server/tests/hub_overview.rs (Task 12, 15) |
| R27 | store/tests/queries.rs, server/tests/fast_search.rs (Task 13, 15) |
| R28 | index/tests/build.rs ca `unchanged_files_are_not_reparsed`, store/tests/ingest.rs ca `resubmit_replaces_only_changed_files` (Task 10, 11) |
| R29 | `bun bench/compare.ts perf` ghi `sdlc/changes/2026-11-26-context-hub-rust-port/perf-report.md` (Task 33) |
| R30 | `cargo build --release --target aarch64-apple-darwin` và `x86_64-apple-darwin` (Task 33) |
| R31 | `ctxhub --help` liệt kê đủ 7 lệnh con; ca `help_lists_subcommands` trong ctxhub/tests/cli.rs (Task 1) |
| R32 | Global Constraints; review |
| R33 | bảng ánh xạ; `CTXHUB_BIN=hub/target/release/ctxhub bun test` nhóm A xanh (Task 27) |
| R34 | index/tests/langs.rs, frameworks_*.rs, store/tests/migrate.rs, community.rs, plugin/tests/server.rs (Task 3, 4, 12, 22, 29–31) |
| R35 | `bench/compare.ts` (Task 32, 33) |

---

### Task 1: Workspace, `core` và khung binary

**Files:**
- Create: `hub/Cargo.toml`, `hub/crates/core/{Cargo.toml,src/lib.rs,src/config.rs,src/secrets.rs,src/format.rs,src/text.rs}`, `hub/crates/ctxhub/{Cargo.toml,src/main.rs}`, `hub/crates/{store,index,server,plugin}/{Cargo.toml,src/lib.rs}` (rỗng)
- Modify: `.gitignore` (thêm `hub/target/`, `plugin/bin/ctxhub`)
- Test: `hub/crates/core/tests/{secrets,config,text,format}.rs`, `hub/crates/ctxhub/tests/cli.rs`

**Interfaces:**
- Consumes: —
- Produces:
  - `core::config::CtxhubConfig` (trường và mặc định như `engine/config.ts`: `exclude`, `feature_regex`, `conventions`, …), `core::config::load_repo_config(root: &Path) -> Result<CtxhubConfig>`
  - `core::config::ClientConfig { server: String, token: String, fetch_allow: Vec<String>, sandbox: Option<bool> }`, `core::config::load_client_config(dir: &Path) -> Result<ClientConfig>`, `core::config::config_dir() -> PathBuf` (theo `CTXHUB_CONFIG_DIR`)
  - `core::secrets::redact(text: &str) -> Redacted { text: String, count: usize }`, `core::secrets::contains_secret(text: &str) -> bool`
  - `core::format::{IndexJson, Graph, DiscoveryGraph, Symbol, Loc, …}` (serde, tên trường JSON y hệt TS; trường tùy chọn `#[serde(default, skip_serializing_if)]`), `FORMAT_VERSION: &str = "1"`, `fields() -> &'static [(&'static str, &'static [Field])]`, `is_valid_index(v: &serde_json::Value) -> bool`
  - binary `ctxhub` với lệnh con rỗng `serve|admin|index|hook|stop|bridge|install`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-secrets.test.ts`, `tests/engine-config.test.ts`, `tests/server-text.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm:
- `format.rs`: `index_json_roundtrips_fixture`: đọc mọi `tests/fixtures/**/index*.json*` có sẵn (nếu có) hoặc một `IndexJson` dựng tay đủ mọi trường, serialize rồi deserialize, so bằng `serde_json::Value`.
- `cli.rs`: `help_lists_subcommands`: `ctxhub --help` chứa đủ `serve`, `admin`, `index`, `hook`, `stop`, `bridge`, `install`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-core -p ctxhub `
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Viết các kiểu và hàm ở Produces. Bộ regex của `redact` chép đúng mẫu từ `engine/secrets.ts` (cùng thứ tự). Dependency của workspace khai báo một lần ở `[workspace.dependencies]`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-core -p ctxhub  && cargo clippy -p ctxhub-core -p ctxhub -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub .gitignore && git commit -m "feat(hub): workspace, core types and ctxhub skeleton"`
Expected: một commit cho task này
### Task 2: `store`: schema, người dùng, token

**Files:**
- Create: `hub/crates/store/src/{schema.rs,db.rs,auth.rs,repos.rs,submissions.rs,toollog.rs,usage.rs}`
- Test: `hub/crates/store/tests/{db,auth,log_scrub}.rs`

**Interfaces:**
- Consumes: `core::config`
- Produces:
  - `store::Store` (`open(path: &Path) -> Result<Store>`, WAL, một kết nối ghi `Mutex<Connection>` + pool đọc 4 kết nối), `Store::open_memory() -> Result<Store>` cho test
  - schema đồ thị chung (`schema.rs`, hằng `SCHEMA_VERSION: i64 = 2` ghi ở `PRAGMA user_version`):
    - giữ nguyên DDL từ `src/db.ts`, `src/sessions.ts`, `src/knowledge.ts`, `src/candidates.ts` cho `users, projects, submissions, repo_state, knowledge, work_notes, note_refs, session, session_record(+_fts), usage, tool_log, candidate, repos`
    - `node(id INTEGER PK, rsk TEXT, kind TEXT, key TEXT, name TEXT, qualified TEXT, file TEXT, line INTEGER, end_line INTEGER, lang TEXT, feature TEXT, module TEXT, attrs TEXT /*json*/, file_hash TEXT, UNIQUE(rsk, kind, key))`; `kind` ∈ `file, symbol, route, endpoint, handler, service, entity, migration, report, test, flow, contract, feature, community, doc, commit`
    - `edge(src INTEGER, dst INTEGER, kind TEXT, confidence TEXT, reason TEXT, weight REAL, PRIMARY KEY(src, dst, kind))` + index `(dst, kind)`
    - `community(id INTEGER PK, rsk TEXT, level INTEGER, label TEXT, size INTEGER)`, `summary(rsk TEXT, scope_kind TEXT, scope_key TEXT, body TEXT, PRIMARY KEY(rsk, scope_kind, scope_key))`
    - `node_fts` (unicode61 remove_diacritics 2, cột `name, qualified, text`), `node_trigram` (trigram, cột `name, file`), `chunk(id, rsk, file, heading, text, features, line)` + `chunk_fts`, `commit_fts`
    - `rsk` = `"<project_id>|<repo>|<branch>"` như `repo_state_key` hiện tại
  - `store::auth::{hash_token(token: &str) -> String /*sha256 hex*/, create_user(&Store, name: &str, role: Role) -> Result<String /*token*/>, user_by_token(&Store, token: &str) -> Result<Option<User>>, revoke_user(&Store, name: &str) -> Result<bool>}`, `Role { Ba, Dev, Admin }`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-db.test.ts`, `tests/server-auth.test.ts`, `tests/server-log-scrub.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm vào `auth.rs`: `bun_token_still_authenticates` — chèn thẳng một dòng `users` với `token_hash` = sha256 hex của `"tok-from-bun"` rồi `user_by_token("tok-from-bun")` trả user đó; `revoked_or_wrong_token_is_none`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store `
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Viết `Store` và `auth.rs`, `repos.rs`, `submissions.rs`, `toollog.rs`, `usage.rs` theo hành vi của file `src/` cùng tên (hàm cùng tên, snake_case). `tool_log` chỉ có cột kích thước, không có cột nội dung.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store  && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): unified schema, users and tokens"`
Expected: một commit cho task này
### Task 3: Migration hub Bun → schema mới

**Files:**
- Create: `hub/crates/store/src/migrate.rs`, `hub/crates/store/tests/fixtures/bun-schema.sql` (DDL lấy từ `src/db.ts`, `src/graph-db.ts`, `src/fast-search-db.ts`, `src/feature-search.ts`, `src/sessions.ts`, `src/knowledge.ts`, `src/candidates.ts` tại commit `efc215b`)
- Test: `hub/crates/store/tests/migrate.rs`

**Interfaces:**
- Consumes: `Store`, schema (Task 2); `store::ingest::ingest_index` (Task 11) — task này viết bước ingest lại sau cùng, sau Task 11, nên Step 3 chia hai phần: phần chuyển bảng làm ngay, phần ingest lại gọi qua trait `Reingest` để Task 11 cắm vào
- Produces: `store::migrate::migrate_from_bun(data_dir: &Path, reingest: &dyn Reingest) -> Result<MigrateReport { kept_tables: Vec<String>, discovery_nodes: usize, reingested: usize, backup: PathBuf }>`, `trait Reingest { fn reingest(&self, store: &Store, submission_id: i64, payload: &Path) -> Result<()>; }`

- [x] **Step 1: Viết test thất bại**

Viết trong `migrate.rs`:
- `refuses_while_bun_server_holds_db`: mở DB bằng một kết nối khác giữ `BEGIN EXCLUSIVE` → `migrate_from_bun` trả lỗi chứa `"dừng server"`.
- `backs_up_before_changing`: sau migrate có `<data>/backup-<timestamp>/hub.sqlite` bằng byte với bản trước.
- `keeps_user_tables`: tạo DB từ `bun-schema.sql`, chèn 2 user, 1 project, 3 knowledge, 2 work_notes, 1 session + 2 session_record; sau migrate các bảng này có cùng số dòng và cùng nội dung; `PRAGMA user_version` = 2.
- `converts_fs_rows_directly`: chèn 5 `fs_node`, 4 `fs_edge`, 2 `fs_community`; sau migrate có 5 node từ discovery (giữ `label`, `community`), 4 edge, 2 community; `reingest` giả không được gọi cho chúng.
- `reingests_latest_submission_per_repo_state`: 2 repo_state, mỗi cái 2 submission → `Reingest` giả được gọi đúng 2 lần với submission mới nhất.
- `second_run_is_noop`: chạy lại khi `user_version` = 2 → `MigrateReport` rỗng, không tạo backup mới.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test migrate`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Kiểm khóa bằng `BEGIN IMMEDIATE` có `busy_timeout` 0. Sao lưu bằng `VACUUM INTO`. Chuyển `fs_*` sang `node`/`edge`/`community` trong một transaction, rồi xóa bảng dẫn xuất cũ (danh sách ở spec › Schema).

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store --test migrate && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): migrate Bun hub to unified schema"`
Expected: một commit cho task này
### Task 4: Bảng ngôn ngữ và trích chung bằng tree-sitter

**Files:**
- Create: `hub/crates/index/src/{lang.rs,tags.rs,walk.rs}`, `hub/crates/index/queries/{csharp,typescript,tsx,javascript,python,java,rust,go,kotlin,php,ruby,c,cpp,swift,scala,bash}/tags.scm`, `tests/fixtures/langs/<lang>/` (một file nguồn nhỏ mỗi ngôn ngữ: 1 class/struct, 2 hàm, 1 import, 1 lời gọi)
- Test: `hub/crates/index/tests/langs.rs`

**Interfaces:**
- Consumes: `core::format::{Symbol, Loc}`
- Produces:
  - `index::lang::LangSpec { id: &'static str, exts: &'static [&'static str], language: fn() -> tree_sitter::Language, tags_query: &'static str }`, `index::lang::for_path(path: &str) -> Option<&'static LangSpec>`, `index::lang::all() -> &'static [LangSpec]`
  - `index::tags::FileFacts { symbols: Vec<Symbol>, imports: Vec<Import { module: String, names: Vec<String>, line: u32 }>, calls: Vec<RawCall { from: String, callee: String, receiver: Option<String>, line: u32 }>, refs: Vec<Ref { name: String, line: u32 }> }`
  - `index::tags::extract(lang: &LangSpec, path: &str, src: &[u8]) -> Result<FileFacts, SkipReason>`, `SkipReason { TooLarge, NotUtf8, ParseFailed }`
  - `index::walk::EXTENSIONS` mở rộng = mọi `exts` của `all()` + `.sql`, `.md`, `.repx`

- [x] **Step 1: Viết test thất bại**

Viết trong `langs.rs`:
- `registry_lists_query_dir_for_every_language`: `all()` có đúng 16 id của R18; mỗi id có file `queries/<id>/tags.scm` biên dịch được (`Query::new` ok).
- Mỗi ngôn ngữ một ca `extracts_<lang>`: `extract` trên `tests/fixtures/langs/<lang>/` cho đúng tên class/struct, 2 hàm (kèm `loc.line`), 1 import, 1 lời gọi `from` → `callee`.
- `skips_file_over_1mb`, `skips_non_utf8`, `broken_syntax_still_returns_partial_facts_or_skip`: không panic; file > 1 MB → `TooLarge`; byte không hợp lệ UTF-8 → `NotUtf8`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test langs`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Step 3a: chốt phiên bản `tree-sitter` mà cả 16 crate grammar dùng được (ghi vào Log; grammar không khớp thì đưa ngôn ngữ đó về generic và ghi vào Risks của progress). Step 3b: viết query `tags.scm` theo quy ước capture `@definition.<kind>`, `@name`, `@reference.call`, `@import`. `for_path` theo đuôi file, `.tsx` → `tsx`, `.d.ts` bỏ qua như `engine/walk.ts`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test langs && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): language registry and generic tree-sitter tags"`
Expected: một commit cho task này
### Task 5: C#: symbol, thuộc tính, lời gọi

**Files:**
- Create: `hub/crates/index/src/{csharp.rs,calls.rs}`
- Test: `hub/crates/index/tests/{csharp,csharp_init,calls}.rs`

**Interfaces:**
- Consumes: `index::tags::extract`, `LangSpec` `csharp` (Task 4)
- Produces: `index::csharp::parse_csharp(path: &str, src: &str) -> CsFile { symbols: Vec<Symbol>, raw_calls: Vec<RawCall>, usings: Vec<String>, namespace: Option<String> }` (trường `signature`, `body`, `attributes`, `attr_args` như `engine/csharp.ts`); `index::calls::resolve_calls(files: &[CsFile]) -> Vec<Call>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-csharp.test.ts`, `tests/engine-csharp-init.test.ts`, `tests/engine-calls.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test csharp --test csharp_init --test calls`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Dùng cây của Task 4, bổ sung phần riêng C# (thuộc tính, chữ ký, body, container) đúng như `engine/csharp.ts`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test csharp --test csharp_init --test calls && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): C# symbols and calls"`
Expected: một commit cho task này
### Task 6: TypeScript/JavaScript: symbol và phân giải

**Files:**
- Create: `hub/crates/index/src/{typescript.rs,resolve.rs}`
- Test: `hub/crates/index/tests/{typescript,graph_resolve}.rs`

**Interfaces:**
- Consumes: Task 4, Task 5 (`CsFile`)
- Produces: `index::typescript::parse_ts(path: &str, src: &str) -> TsFile { symbols, raw_calls, imports }`; `index::resolve::resolve(files: &ParsedFiles) -> (Vec<GEdge>, Vec<GUnresolved>)` với `ParsedFiles { cs: Vec<CsFile>, ts: Vec<TsFile>, generic: Vec<(String, FileFacts)> }` — ngôn ngữ khác đi qua `generic` với các `EdgeReason` sẵn có (`same-file`, `import-resolved`, `name-unique-guess`)

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-typescript.test.ts`, `tests/engine-graph-resolve.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `resolve_python_import_and_call`: hai file Python, một import hàm của file kia và gọi nó → một `GEdge { kind: calls, reason: import-resolved, confidence: high }`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test typescript --test graph_resolve`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `engine/typescript.ts` và `engine/graph/resolve.ts`; ngôn ngữ của R18 ngoài C#/TS dùng `FileFacts` của Task 4.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test typescript --test graph_resolve && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): TypeScript parsing and call resolution"`
Expected: một commit cho task này
### Task 7: Quy ước his-server và tài liệu

**Files:**
- Create: `hub/crates/index/src/{conventions.rs,docs.rs,features.rs}`
- Test: `hub/crates/index/tests/{extract,docs}.rs`

**Interfaces:**
- Consumes: `CsFile` (Task 5), `CtxhubConfig` (Task 1)
- Produces: `index::conventions::{extract_endpoints, extract_handlers, extract_services, extract_entities, extract_migration, extract_report, extract_test}` (cùng đầu vào/ra như `engine/extract/*`); `index::docs::{chunk_markdown(file: &str, text: &str, cfg: &CtxhubConfig) -> Vec<DocChunk>, feature_names_from_catalog, first_summary_comment}`; `index::features::feature_of_path`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-extract.test.ts`, `tests/engine-docs.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test extract --test docs`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `engine/extract/*.ts`, `engine/docs.ts`, `engine/features.ts`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test extract --test docs && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): his-server conventions and docs"`
Expected: một commit cho task này
### Task 8: Đồ thị: entry, DI, entity, route, contract (C#/TS)

**Files:**
- Create: `hub/crates/index/src/frameworks/{mod,aspnet,hisserver,express,nest,next,di}.rs`, `hub/crates/index/src/{entities,route_path,contracts}.rs`
- Test: `hub/crates/index/tests/{graph_entry,graph_contracts}.rs`

**Interfaces:**
- Consumes: Task 5, 6, 7
- Produces: `trait Framework { fn id(&self) -> &'static str; fn detect(&self, files: &ParsedFiles) -> bool; fn routes(&self, files: &ParsedFiles) -> Vec<GRoute>; fn edges(&self, files: &ParsedFiles) -> Vec<GEdge>; }`, `index::frameworks::all() -> Vec<Box<dyn Framework>>`; `index::route_path::normalize(path: &str) -> String`; `index::contracts::contracts(files, routes) -> Vec<GContract>`; `index::entities::entities(files) -> Vec<GEntity>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-graph-entry.test.ts`, `tests/engine-graph-contracts.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test graph_entry --test graph_contracts`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Mỗi framework một file theo `engine/graph/entry-*.ts`, `di.ts`, `entities.ts`, `route-path.ts`, `contracts.ts`. Tầng framework chỉ đọc `ParsedFiles`, không parse lại.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test graph_entry --test graph_contracts && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): framework layer for C# and TS"`
Expected: một commit cho task này
### Task 9: Flow và MediatR

**Files:**
- Create: `hub/crates/index/src/{flows.rs,frameworks/mediatr.rs}`
- Test: `hub/crates/index/tests/graph_flows.rs`

**Interfaces:**
- Consumes: Task 8
- Produces: `index::flows::flows(graph: &Graph) -> Vec<GFlow>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-graph-flows.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test graph_flows`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `engine/graph/flows.ts`, `engine/graph/mediatr.ts`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test graph_flows && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): flows and MediatR"`
Expected: một commit cho task này
### Task 10: Build index đầy đủ, cache tăng dần, discovery

**Files:**
- Create: `hub/crates/index/src/{git.rs,cache.rs,generic.rs,folder.rs,assemble.rs,build.rs,discovery.rs}`
- Test: `hub/crates/index/tests/{build,generic,git,discovery}.rs`

**Interfaces:**
- Consumes: Task 4–9
- Produces: `index::build::BuildOptions { repo: PathBuf, full: bool, graph_json: Option<PathBuf> }`, `index::build::build_index(opts: &BuildOptions) -> Result<IndexJson>` (song song bằng rayon; `engine_version` = `"rust-" + CARGO_PKG_VERSION`); `index::cache::ParseCache` (cùng vị trí file với `engine/cache.ts`, khóa theo hash nội dung); `index::discovery::{normalize_graphify_json(v: &Value) -> Result<DiscoveryGraph>, discovery_from_graph(g: &Graph, docs: &[DocChunk]) -> DiscoveryGraph}`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-build.test.ts`, `tests/engine-generic.test.ts`, `tests/engine-git.test.ts`, `tests/engine-discovery.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm:
- `unchanged_files_are_not_reparsed`: build hai lần trên repo tạm; lần hai bộ đếm `ParseCache::misses()` = 0; sửa 1 file → `misses()` = 1.
- `indexes_mixed_language_repo`: repo tạm chép `tests/fixtures/langs/*` → `IndexJson.symbols` có symbol của cả 16 ngôn ngữ, `warnings` rỗng.
- `secret_in_source_is_redacted`: file có `password = "hunter2hunter2"` → không chuỗi nào trong JSON đầu ra chứa `hunter2hunter2`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test build --test generic --test git --test discovery`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `engine/build.ts`, `assemble.ts`, `git.ts`, `cache.ts`, `generic.ts`, `folder.ts`, `graph/build.ts`, `graph/discovery.ts`. Phân cụm phía engine giữ cùng kết quả mà test discovery khẳng định.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test build --test generic --test git --test discovery && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): full build with incremental cache and discovery"`
Expected: một commit cho task này
### Task 11: Ingest vào đồ thị chung

**Files:**
- Create: `hub/crates/store/src/{ingest.rs,ingest_discovery.rs,documents.rs}`
- Modify: `hub/crates/store/src/migrate.rs` (cắm `Reingest` thật)
- Test: `hub/crates/store/tests/{ingest,submissions,graph_ingest,documents,memory_ingest,fast_search_ingest,graph_build}.rs`

**Interfaces:**
- Consumes: `IndexJson` (Task 1), `Store` (Task 2), `migrate` (Task 3), `build_index` (Task 10, dev-dependency cho test)
- Produces: `store::ingest::ingest_index(store: &Store, project_id: i64, submission_id: i64, idx: &IndexJson) -> Result<IngestReport { files_changed: usize, nodes: usize, edges: usize }>`; `store::ingest_discovery::ingest_discovery(store, project_id, repo, branch, graph: &Value) -> Result<usize>`; `store::documents::extract_text(filename: &str, bytes: &[u8]) -> Result<String>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-ingest.test.ts`, `tests/server-submissions.test.ts`, `tests/server-graph-ingest.test.ts`, `tests/server-documents.test.ts`, `tests/server-memory-ingest.test.ts`, `tests/server-fast-search-ingest.test.ts`, `tests/engine-graph-build.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm:
- `resubmit_replaces_only_changed_files`: ingest index A rồi A' (đổi 1 file) → `files_changed` = 1; node của file khác giữ nguyên `id`.
- `accepts_v1_submission_from_bun`: payload `IndexJson` không có trường mới → ingest ok.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test ingest --test submissions --test graph_ingest --test documents --test memory_ingest --test fast_search_ingest --test graph_build`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Mỗi mục `IndexJson` thành node `kind` tương ứng (bảng ở Task 2), trường không có cột riêng vào `attrs`. So `file_hash` để biết file nào đổi. Trích `.docx` bằng zip + quick-xml, `.pdf` bằng crate PDF (Risks).

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store --test ingest --test submissions --test graph_ingest --test documents --test memory_ingest --test fast_search_ingest --test graph_build && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): ingest into unified graph"`
Expected: một commit cho task này
### Task 12: Leiden và tổng hợp lúc ingest

**Files:**
- Create: `hub/crates/store/src/{community.rs,summary.rs}`
- Modify: `hub/crates/store/src/ingest.rs` (gọi sau khi ghi node/edge)
- Test: `hub/crates/store/tests/{community,summary}.rs`

**Interfaces:**
- Consumes: Task 11
- Produces: `store::community::leiden(nodes: usize, edges: &[(u32, u32, f32)], seed: u64) -> Vec<u32 /*community*/>`, `store::community::recompute(store: &Store, rsk: &str) -> Result<usize>`; `store::summary::recompute(store: &Store, rsk: &str) -> Result<()>`, `store::summary::get(store, rsk, scope_kind: &str, scope_key: &str) -> Result<Option<Value>>` (`body` gồm `top_symbols`, `routes`, `entities`, `docs`, `notes`, `size`)

- [x] **Step 1: Viết test thất bại**

Viết:
- `two_cliques_split`: hai clique 5 nút nối nhau bằng 1 cạnh → 2 cụm.
- `same_seed_same_result`: chạy 2 lần cùng seed trên đồ thị 500 nút ngẫu nhiên (seed cố định) → cùng vector.
- `summary_lists_feature_routes`: ingest fixture `mini-his` → `summary::get(rsk, "feature", <mã tính năng của fixture>)` có `routes` không rỗng.
- `ingest_recomputes_summary`: ingest lần 2 có thêm route → summary có route mới.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test community --test summary`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Leiden: pha local moving + refinement + aggregate, tự viết (không chép Graphify). Seed cố định `0x5eed`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store --test community --test summary && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): Leiden communities and precomputed summaries"`
Expected: một commit cho task này
### Task 13: Truy vấn code: search, symbol, impact, flow, ref

**Files:**
- Create: `hub/crates/store/src/queries/{mod,common,search,code,symbols,symbol_overview,graph_impact,impact_reply,flows,history,links,source,ref}.rs`
- Test: `hub/crates/store/tests/{queries,ref,flows,graph_impact}.rs`

**Interfaces:**
- Consumes: Task 11, 12
- Produces: mỗi hàm public của `src/queries/*.ts` và `src/ref.ts` có bản Rust cùng tên snake_case, cùng tham số, trả struct serde khớp JSON của bản TS

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-queries.test.ts`, `tests/server-ref.test.ts`, `tests/server-flows.test.ts`, `tests/server-graph-impact.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `centrality_only_breaks_ties`: hai node cùng điểm FTS, node nhiều cạnh vào hơn đứng trước; node điểm FTS cao hơn vẫn đứng trước node trung tâm hơn.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test queries --test ref --test flows --test graph_impact`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Viết SQL trên `node`/`edge`/`*_fts`. Thứ hạng: điểm bm25 như bản TS, rồi độ trung tâm (số cạnh vào) khi bằng điểm.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store --test queries --test ref --test flows --test graph_impact && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): code queries on unified graph"`
Expected: một commit cho task này
### Task 14: Tri thức, ghi chú, phiên, chuyển giao, ứng viên

**Files:**
- Create: `hub/crates/store/src/{knowledge,notes,sessions,session_mask,handoff,candidates}.rs`, `hub/crates/store/src/queries/memory.rs`
- Test: `hub/crates/store/tests/{knowledge,notes,memory_queries,candidates,sessions,handoff,usage}.rs`

**Interfaces:**
- Consumes: Task 2, 13
- Produces: hàm public của `src/knowledge.ts`, `src/notes.ts`, `src/sessions.ts`, `src/session-mask.ts`, `src/handoff.ts`, `src/candidates.ts`, `src/queries/memory.ts` cùng tên snake_case

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-knowledge.test.ts`, `tests/server-notes.test.ts`, `tests/server-memory-queries.test.ts`, `tests/server-candidates.test.ts`, `tests/server-sessions.test.ts`, `tests/server-handoff.test.ts`, `tests/server-usage.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-store --test knowledge --test notes --test memory_queries --test candidates --test sessions --test handoff --test usage`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo các file TS cùng tên.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-store --test knowledge --test notes --test memory_queries --test candidates --test sessions --test handoff --test usage && cargo clippy -p ctxhub-store -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(store): knowledge, notes, sessions and handoff"`
Expected: một commit cho task này
### Task 15: Tool `hub`, `fast_search`, tính năng, gợi ý, khuôn trả lời

**Files:**
- Create: `hub/crates/server/src/mcp/{hub_tool,reply}.rs`, `hub/crates/store/src/queries/{fast_search,feature_overview}.rs`, `hub/crates/store/src/{feature_search,hint}.rs`
- Test: `hub/crates/server/tests/{hub_tool,hub_overview,fast_search,feature_search,features_tool,read_caps,reply,hint}.rs`

**Interfaces:**
- Consumes: Task 12–14
- Produces: `server::mcp::hub_tool::run(store: &Store, user: &User, args: HubArgs) -> Reply` (8 mode), `store::queries::fast_search::fast_search(store, args: FastSearchArgs) -> String` (trần 6144 byte, depth 0..2), `server::mcp::reply::{Reply, cap(text: String, max: usize) -> (String, Option<Cursor>)}`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-hub-tool.test.ts`, `tests/server-hub-overview.test.ts`, `tests/server-fast-search.test.ts`, `tests/server-feature-search.test.ts`, `tests/server-features-tool.test.ts`, `tests/server-read-caps.test.ts`, `tests/server-reply.test.ts`, `tests/server-hint.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `overview_reads_precomputed_summary`: xóa `edge` sau ingest → `overview` vẫn trả thành phần chính từ `summary`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-server --test hub_tool --test hub_overview --test fast_search --test feature_search --test features_tool --test read_caps --test reply --test hint`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `src/hub-tool.ts`, `src/reply.ts`, `src/queries/fast-search.ts`, `src/feature-search.ts`, `src/hint.ts`; `overview`/`feature` đọc `summary`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-server --test hub_tool --test hub_overview --test fast_search --test feature_search --test features_tool --test read_caps --test reply --test hint && cargo clippy -p ctxhub-server -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(server): hub tool, fast_search and reply caps"`
Expected: một commit cho task này
### Task 16: HTTP: route REST, xác thực, giới hạn tần suất

**Files:**
- Create: `hub/crates/server/src/{app,api,auth_mw,rate,format_route}.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`serve` đọc `CTXHUB_DATA`, `PORT`)
- Test: `hub/crates/server/tests/{http,usage_route,memory_http,repos,desktop_bridge,tool_annotations,data_format}.rs`

**Interfaces:**
- Consumes: Task 2, 11–15
- Produces: `server::app::AppState { store: Arc<Store>, data_dir: PathBuf }`, `server::app::router(state: AppState) -> axum::Router`, `server::serve(addr: SocketAddr, state: AppState) -> Result<()>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-http.test.ts`, `tests/server-usage-route.test.ts`, `tests/server-memory-http.test.ts`, `tests/server-repos.test.ts`, `tests/desktop-bridge.test.ts`, `tests/server-tool-annotations.test.ts`, `tests/data-format.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Test gọi `router` qua `tower::ServiceExt::oneshot`. Thêm `wrong_token_body_matches_bun`: thân 401 bằng đúng chuỗi JSON bản Bun trả (lấy từ `src/auth.ts`/`src/server.ts`).

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-server --test http --test usage_route --test memory_http --test repos --test desktop_bridge --test tool_annotations --test data_format`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

16 route của R3, middleware bearer + `devOnly`, bộ giới hạn tần suất cùng số với `src/api.ts`. `GET /api/format` trả `{"format_version":"1","kinds":[…]}`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-server --test http --test usage_route --test memory_http --test repos --test desktop_bridge --test tool_annotations --test data_format && cargo clippy -p ctxhub-server -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(server): REST routes, auth and rate limits"`
Expected: một commit cho task này
### Task 17: `/mcp`: transport, 15 tool, instructions

**Files:**
- Create: `hub/crates/server/src/mcp/{mod,tools,instructions}.rs`
- Test: `hub/crates/server/tests/instructions.rs`, `hub/crates/server/tests/mcp_transport.rs`

**Interfaces:**
- Consumes: Task 15, 16
- Produces: `server::mcp::service(state: AppState) -> axum::Router` gắn ở `/mcp`; danh sách tool `server::mcp::tools::TOOLS: [ToolDef; 15]` (tên, mô tả, input schema JSON bằng đúng schema zod hiện tại, annotations)

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-instructions.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm trong `mcp_transport.rs`: `initialize_then_list_tools_with_bearer` — `initialize` + `tools/list` qua Streamable HTTP với bearer dev → đúng 15 tên của R4; không bearer → 401; `instructions` của vai `ba` khác vai `dev` đúng như chuỗi trong `src/mcp.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-server --test instructions --test mcp_transport`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Step 3a: thử `rmcp` (Streamable HTTP server + lấy bearer từ request + instructions theo user). Không được thì tự viết JSON-RPC (`initialize`, `tools/list`, `tools/call`, `notifications/initialized`) trên axum; ghi lựa chọn vào Log.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-server --test instructions --test mcp_transport && cargo clippy -p ctxhub-server -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(server): MCP endpoint with 15 tools"`
Expected: một commit cho task này
### Task 18: Lệnh admin, init, backup/restore

**Files:**
- Create: `hub/crates/server/src/{admin,local,allow_run_tool}.rs`, `hub/crates/store/src/backup.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`admin …`, kể cả `admin migrate` gọi Task 3)
- Test: `hub/crates/server/tests/{admin_init,local_backup,bench_seed}.rs`

**Interfaces:**
- Consumes: Task 2, 3, 16
- Produces: `server::admin::run(args: AdminArgs) -> Result<ExitCode>` với mọi lệnh con của `src/admin.ts` + `migrate`; `server::local::{init(dir: &Path) -> Result<InitReport>, update_permissions(settings: &Path) -> Result<()>}`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/server-admin-init.test.ts`, `tests/local-backup.test.ts`, `tests/bench-seed.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Test chạy binary bằng `assert_cmd`; mã thoát và stdout như bản TS.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-server --test admin_init --test local_backup --test bench_seed`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `src/admin.ts`, `src/local.ts`, `src/allow-run-tool.ts`; thứ tự tìm settings như R5.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-server --test admin_init --test local_backup --test bench_seed && cargo clippy -p ctxhub-server -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(server): admin commands, init and backup"`
Expected: một commit cho task này
### Task 19: CLI indexer: run, submit, setup, enroll, post-commit

**Files:**
- Create: `hub/crates/index/src/{enroll,setup,submit,cli}.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`index …`), `plugin/bin/post-commit` (gọi `ctxhub index run` rồi `submit`; giữ ghi `.git/ctxhub.log`)
- Test: `hub/crates/index/tests/{enroll,folder,cli_tool}.rs`

**Interfaces:**
- Consumes: Task 10, 16 (server thật trong test)
- Produces: `index::cli::run(args: IndexArgs) -> Result<ExitCode>`; cờ đúng như R6

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/engine-enroll.test.ts`, `tests/engine-folder.test.ts`, `tests/plugin-tool.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Server trong test là `server::serve` trên cổng 0 ở thư mục tạm.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test enroll --test folder --test cli_tool`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `engine/cli.ts`, `run.ts`, `submit.ts`, `setup.ts`, `enroll.ts`. HTTP client blocking (`ureq` hoặc reqwest blocking).

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test enroll --test folder --test cli_tool && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub plugin/bin/post-commit && git commit -m "feat(index): indexer CLI and post-commit hook"`
Expected: một commit cho task này
### Task 20: Plugin lõi: cấu hình, repo, render, frame, nhật ký

**Files:**
- Create: `hub/crates/plugin/src/{hub_client,config,repo,adapters,render,frame,journal,work,usage,types}.rs`
- Test: `hub/crates/plugin/tests/{config,repo,render,knowledge,adapters,multi_repo,frame,work,action_line}.rs`

**Interfaces:**
- Consumes: `core::config` (Task 1); server thật (Task 16) trong test có gọi HTTP
- Produces: `plugin::hub_client::HubClient { fn get(&self, path: &str, q: &[(&str, &str)]) -> Result<Value>; fn post(&self, path: &str, body: &Value) -> Result<Value> }` (blocking, timeout 2 s, không giữ kết nối); hàm public của `plugin/core/{config,repo,adapters,render,frame,journal,work,usage}.ts` cùng tên snake_case

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-config.test.ts`, `tests/plugin-repo.test.ts`, `tests/plugin-render.test.ts`, `tests/plugin-knowledge.test.ts`, `tests/plugin-adapters.test.ts`, `tests/plugin-multi-repo.test.ts`, `tests/plugin-frame.test.ts`, `tests/plugin-work.test.ts`, `tests/plugin-action-line.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test config --test repo --test render --test knowledge --test adapters --test multi_repo --test frame --test work --test action_line`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Không dùng tokio trong các module này.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test config --test repo --test render --test knowledge --test adapters --test multi_repo --test frame --test work --test action_line && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): core config, repo, render and journal"`
Expected: một commit cho task này
### Task 21: Hook 8 sự kiện, nhật ký phiên, Stop

**Files:**
- Create: `hub/crates/plugin/src/hook.rs`, `hub/crates/plugin/src/events/{session_start,prompt,tool,failure,sandbox,search,record,session_end,stop}.rs`, `hub/crates/plugin/src/{session_log,session_index,session_track}.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`hook --agent <a>`, `stop`)
- Test: `hub/crates/plugin/tests/{session_log,stop,search_hint,hooks}.rs`

**Interfaces:**
- Consumes: Task 20
- Produces: `plugin::hook::run(agent: &str, stdin: &str) -> HookOutput { stdout: String, exit: i32 }`, `plugin::events::stop::run(stdin: &str) -> HookOutput`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-session-log.test.ts`, `tests/plugin-stop.test.ts`, `tests/plugin-search-hint.test.ts`, `tests/plugin-hooks.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Khẳng định về lệnh khởi chạy bun đổi theo mục "Ánh xạ test".

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test session_log --test stop --test search_hint --test hooks`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Dispatcher đọc `hook_event_name` từ stdin, gọi file event cùng tên như `plugin/hooks/hook.ts`, `stop.ts`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test session_log --test stop --test search_hint --test hooks && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): hooks for 8 events and stop"`
Expected: một commit cho task này
### Task 22: `ensure_server` một tiến trình

**Files:**
- Create: `hub/crates/plugin/src/server.rs`
- Test: `hub/crates/plugin/tests/server.rs`

**Interfaces:**
- Consumes: Task 16 (`ctxhub serve`), Task 20
- Produces: `plugin::server::ensure_server(cfg: &ClientConfig, bin: &Path) -> Result<EnsureOutcome { Running, Started { pid: u32 }, Failed(String) }>`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-server.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `concurrent_hooks_start_one_server`: 8 luồng gọi `ensure_server` cùng lúc khi hub tắt → đúng 1 `Started`, 7 `Running`; `pgrep -f "ctxhub serve"` trong thư mục tạm đếm 1.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test server`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Khóa `fs2` trên `<CTXHUB_CONFIG_DIR>/server.lock`; giữ khóa trong lúc spawn `ctxhub serve` tách nhóm tiến trình và chờ `/health` tối đa 3 s.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test server && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): ensure_server with lock file"`
Expected: một commit cho task này
### Task 23: Sandbox: chính sách, cấu hình, luật Bash, kho output

**Files:**
- Create: `hub/crates/plugin/src/{sandbox_policy,sandbox_config,bash_rules,output_store}.rs`
- Test: `hub/crates/plugin/tests/{sandbox_policy,sandbox_config,bash_rules,sandbox_hook,sandbox_store,store_v2}.rs`

**Interfaces:**
- Consumes: Task 20, 21
- Produces: `plugin::sandbox_policy::decide(event: &ToolEvent, cfg: &SandboxConfig) -> Decision`; `plugin::output_store::Store { open(dir: &Path) -> Result<Self>, put, search, get, save, load, list, purge }` (cùng định dạng file với `plugin/core/output-store.ts`)

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-sandbox-policy.test.ts`, `tests/plugin-sandbox-config.test.ts`, `tests/plugin-bash-rules.test.ts`, `tests/plugin-sandbox-hook.test.ts`, `tests/plugin-sandbox-store.test.ts`, `tests/plugin-store-v2.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `reads_store_written_by_bun`: chạy `bun -e` với `plugin/core/output-store.ts` (còn trong repo tới Task 33) ghi 3 mục + 1 `save`, rồi `Store::open` Rust đọc đủ.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test sandbox_policy --test sandbox_config --test bash_rules --test sandbox_hook --test sandbox_store --test store_v2`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo các file TS cùng tên; trần 16 KB và 4 KB như R13.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test sandbox_policy --test sandbox_config --test bash_rules --test sandbox_hook --test sandbox_store --test store_v2 && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): sandbox policy and output store"`
Expected: một commit cho task này
### Task 24: `hub_exec`, `hub_batch` và SDK script

**Files:**
- Create: `hub/crates/plugin/src/{script_run,sdk_server}.rs`, `hub/crates/plugin/src/tools/{exec,batch}.rs`, `hub/crates/plugin/assets/sdk-prelude.js`
- Test: `hub/crates/plugin/tests/{sandbox_run,script_run,script_sdk,tool_exec,tool_batch,final_fixes}.rs`

**Interfaces:**
- Consumes: Task 23
- Produces: `plugin::script_run::run(opts: ScriptOpts { language: Language, code: String, cwd: PathBuf, timeout_ms: u64, project_dir: PathBuf }) -> ScriptResult { stdout: String, exit: Option<i32>, timed_out: bool }`; `plugin::sdk_server::start(store: &output_store::Store, client: &HubClient) -> SdkHandle { url: String, token: String }` (loopback, token một lần, tắt khi drop)

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-sandbox-run.test.ts`, `tests/plugin-script-run.test.ts`, `tests/plugin-script-sdk.test.ts`, `tests/plugin-tool-exec.test.ts`, `tests/plugin-tool-batch.test.ts`, `tests/plugin-final-fixes.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `no_runtime_gives_clear_error` (PATH rỗng, ngôn ngữ `typescript` → lỗi chứa `"bun"`) và `timeout_kills_process_group` (script `sleep 30 & sleep 30`, timeout 500 ms → `timed_out`, không còn tiến trình con).

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test sandbox_run --test script_run --test script_sdk --test tool_exec --test tool_batch --test final_fixes`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

`typescript` → `bun --preload <prelude>`; `javascript` → bun, không có thì `node --import <prelude>`; prelude định nghĩa `globalThis.hub` gọi `fetch(CTXHUB_SDK_URL)` với `CTXHUB_SDK_TOKEN`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test sandbox_run --test script_run --test script_sdk --test tool_exec --test tool_batch --test final_fixes && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): hub_exec, hub_batch and script SDK"`
Expected: một commit cho task này
### Task 25: `hub_fetch`, `hub_find_output`, `hub_index`, `hub_stats`, `hub_doctor`, `hub_purge`, `hub_resume`

**Files:**
- Create: `hub/crates/plugin/src/tools/{fetch,find,index,ops,resume,result}.rs`, `hub/crates/plugin/src/local_tools.rs`
- Test: `hub/crates/plugin/tests/{tool_fetch,tool_find,tool_index,tool_ops,tool_resume,sandbox_tools,review_fixes}.rs`

**Interfaces:**
- Consumes: Task 23, 24
- Produces: `plugin::local_tools::{TOOLS: [ToolDef; 9], call(name: &str, args: &Value, ctx: &LocalCtx) -> Result<Value>}`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-tool-fetch.test.ts`, `tests/plugin-tool-find.test.ts`, `tests/plugin-tool-index.test.ts`, `tests/plugin-tool-ops.test.ts`, `tests/plugin-tool-resume.test.ts`, `tests/plugin-sandbox-tools.test.ts`, `tests/plugin-review-fixes.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test tool_fetch --test tool_find --test tool_index --test tool_ops --test tool_resume --test sandbox_tools --test review_fixes`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `plugin/core/tools/*.ts`, `local-tools.ts`; chặn địa chỉ nội bộ và `fetch_allow` như R13.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test tool_fetch --test tool_find --test tool_index --test tool_ops --test tool_resume --test sandbox_tools --test review_fixes && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): remaining local tools"`
Expected: một commit cho task này
### Task 26: Cầu nối MCP stdio

**Files:**
- Create: `hub/crates/plugin/src/bridge.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`bridge`)
- Test: `hub/crates/plugin/tests/bridge.rs`

**Interfaces:**
- Consumes: Task 17, 22, 25
- Produces: `plugin::bridge::run(stdin: impl BufRead, stdout: impl Write, cfg: &ClientConfig) -> Result<()>` — chuyển tiếp JSON-RPC tới `/mcp`, gộp `tools/list` của server + 9 tool cục bộ, thay output tool bên thứ ba > 4 KB bằng con trỏ

- [x] **Step 1: Viết test thất bại**

Viết `bridge.rs`: `lists_server_and_local_tools` (`tools/list` → 15 + 9 tên), `forwards_call_to_server`, `local_tool_never_hits_server` (server giả đếm request), `starts_server_when_down` (qua Task 22), `idle_rss_under_10mb` (đọc `ps -o rss=` của tiến trình bridge sau 2 s rảnh; chỉ ghi số đo, đánh dấu `#[ignore]` để không làm đỏ CI, chạy ở Task 33).

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test bridge`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Một luồng đọc stdin, một runtime tokio current-thread cho HTTP; không mở SQLite.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test bridge && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): MCP stdio bridge"`
Expected: một commit cho task này
### Task 27: Nhóm A chạy với binary; test độ trễ

**Files:**
- Modify: `tests/plugin-hook-harness.ts`, `tests/hub-synthetic.ts` (khởi chạy `CTXHUB_BIN`; nạp dữ liệu bằng `ctxhub admin` và `POST /api/submit`)
- Create: `hub/crates/plugin/tests/latency.rs`
- Test: nhóm A (mục "Ánh xạ test")

**Interfaces:**
- Consumes: Task 16–26
- Produces: helper đọc `CTXHUB_BIN` (mặc định `hub/target/release/ctxhub`)

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/plugin-latency.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Cùng số: 30 lần, 35 repo, 100 ghi chú, 50 mục tri thức, ngưỡng p95 < 300 ms; in số p95 như bản TS.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test latency --release`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Helper chỉ đổi cách khởi chạy và nạp dữ liệu; không đổi khẳng định nào của file test nhóm A. Sau đó chạy: `cd hub && cargo build --release && cd .. && CTXHUB_BIN=hub/target/release/ctxhub CTXHUB_RAW=1 bun test tests/plugin-bridge.test.ts tests/plugin-folder.test.ts tests/plugin-handoff.test.ts tests/plugin-latency-session.test.ts tests/plugin-prompt.test.ts tests/plugin-session-log-off.test.ts tests/plugin-session-start.test.ts tests/server-tools-size.test.ts` → Expected: 0 fail.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test latency --release && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub tests/plugin-hook-harness.ts tests/hub-synthetic.ts && git commit -m "test: run black-box suite against ctxhub binary"`
Expected: một commit cho task này
### Task 28: Gói cài Codex, Antigravity, plugin

**Files:**
- Create: `hub/crates/plugin/src/install/{mod,codex,antigravity,plugin}.rs`
- Modify: `hub/crates/ctxhub/src/main.rs` (`install codex|antigravity|plugin`)
- Test: `hub/crates/plugin/tests/{codex_adapter,antigravity_adapter,install_plugin}.rs`

**Interfaces:**
- Consumes: Task 20, 21
- Produces: `plugin::install::{codex::install(home: &Path) -> Result<()>, antigravity::install(dir: &Path) -> Result<()>, plugin::install(repo_root: &Path, bin: &Path) -> Result<()>}`

- [x] **Step 1: Viết test thất bại**

Chuyển từng ca của `tests/codex-adapter.test.ts`, `tests/antigravity-adapter.test.ts` sang `cargo test`: cùng tên ca (snake_case), cùng dữ liệu vào, cùng khẳng định. Fixture đọc thẳng từ `tests/fixtures/` (đường dẫn `env!("CARGO_MANIFEST_DIR")/../../../tests/fixtures`). Ghi tên file TS gốc ở dòng đầu file Rust: `//! Port of tests/<file>.test.ts`. Thêm `install_plugin_copies_binary`: thư mục tạm có `plugin/` → sau install có `plugin/bin/ctxhub` chạy được (`--help` exit 0) và `$HOME/.local/bin/ctxhub`.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-plugin --test codex_adapter --test antigravity_adapter --test install_plugin`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Theo `codex/install.ts`, `antigravity/install.ts`; lệnh hook ghi vào cấu hình Codex/Antigravity trỏ binary thay vì `bun …`.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-plugin --test codex_adapter --test antigravity_adapter --test install_plugin && cargo clippy -p ctxhub-plugin -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(plugin): installers for Codex, Antigravity and plugin"`
Expected: một commit cho task này
### Task 29: Tầng framework Python

**Files:**
- Create: `hub/crates/index/src/frameworks/{fastapi,flask,django}.rs`, `tests/fixtures/langs/python-{fastapi,flask,django}/`
- Modify: `hub/crates/index/src/frameworks/mod.rs` (đăng ký)
- Test: `hub/crates/index/tests/frameworks_python.rs`

**Interfaces:**
- Consumes: `Framework`, `ParsedFiles` (Task 8), `flows` (Task 9)
- Produces: `FastApi`, `Flask`, `Django` implement `Framework`

- [x] **Step 1: Viết test thất bại**

Mỗi framework một fixture nhỏ có 2 route (một GET có tham số đường dẫn, một POST), 1 handler gọi 1 service, 1 entity/model. Ca `<fw>_routes`: `routes()` trả đúng 2 `GRoute { verb, path (đã normalize), handler, framework }`; ca `<fw>_flow`: `flows()` có flow từ route GET tới entity; ca `<fw>_not_detected_elsewhere`: `detect` sai trên fixture của framework khác.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_python`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Đọc symbol, thuộc tính/decorator/annotation/macro từ `ParsedFiles`; không parse lại.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_python && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): Python frameworks"`
Expected: một commit cho task này
### Task 30: Tầng framework Java

**Files:**
- Create: `hub/crates/index/src/frameworks/spring.rs`, `tests/fixtures/langs/java-spring/`
- Modify: `hub/crates/index/src/frameworks/mod.rs` (đăng ký)
- Test: `hub/crates/index/tests/frameworks_java.rs`

**Interfaces:**
- Consumes: `Framework`, `ParsedFiles` (Task 8), `flows` (Task 9)
- Produces: `Spring` implement `Framework`

- [x] **Step 1: Viết test thất bại**

Mỗi framework một fixture nhỏ có 2 route (một GET có tham số đường dẫn, một POST), 1 handler gọi 1 service, 1 entity/model. Ca `<fw>_routes`: `routes()` trả đúng 2 `GRoute { verb, path (đã normalize), handler, framework }`; ca `<fw>_flow`: `flows()` có flow từ route GET tới entity; ca `<fw>_not_detected_elsewhere`: `detect` sai trên fixture của framework khác.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_java`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Đọc symbol, thuộc tính/decorator/annotation/macro từ `ParsedFiles`; không parse lại.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_java && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): Java frameworks"`
Expected: một commit cho task này
### Task 31: Tầng framework Rust

**Files:**
- Create: `hub/crates/index/src/frameworks/{axum,actix}.rs`, `tests/fixtures/langs/rust-{axum,actix}/`
- Modify: `hub/crates/index/src/frameworks/mod.rs` (đăng ký)
- Test: `hub/crates/index/tests/frameworks_rust.rs`

**Interfaces:**
- Consumes: `Framework`, `ParsedFiles` (Task 8), `flows` (Task 9)
- Produces: `Axum`, `Actix` implement `Framework`

- [x] **Step 1: Viết test thất bại**

Mỗi framework một fixture nhỏ có 2 route (một GET có tham số đường dẫn, một POST), 1 handler gọi 1 service, 1 entity/model. Ca `<fw>_routes`: `routes()` trả đúng 2 `GRoute { verb, path (đã normalize), handler, framework }`; ca `<fw>_flow`: `flows()` có flow từ route GET tới entity; ca `<fw>_not_detected_elsewhere`: `detect` sai trên fixture của framework khác.

- [x] **Step 2: Chạy test, thấy đỏ**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_rust`
Expected: FAIL (chưa có hàm/kiểu của task này)

- [x] **Step 3: Cài đặt**

Đọc symbol, thuộc tính/decorator/annotation/macro từ `ParsedFiles`; không parse lại.

- [x] **Step 4: Chạy test, thấy xanh**

Run: `cd hub && cargo test -p ctxhub-index --test frameworks_rust && cargo clippy -p ctxhub-index -- -D warnings`
Expected: PASS, không cảnh báo clippy

- [x] **Step 5: Commit**

Run: `git add hub  && git commit -m "feat(index): Rust frameworks"`
Expected: một commit cho task này
### Task 32: So his-server hai bản (điều kiện chuyển R22)

**Files:**
- Create: `bench/compare.ts`
- Test: chạy tay, kết quả ghi vào progress.md

**Interfaces:**
- Consumes: `ctxhub index run` (Task 19), `bun engine/cli.ts run` (bản Bun còn trong repo)
- Produces: `bun bench/compare.ts parity --repo <path>` in một bảng đếm `endpoints, handlers, entities, flows` của hai bản và dòng cuối `parity: ok` hoặc `parity: FAIL <loại>`; `bun bench/compare.ts perf --repo <path> --hub <data-dir-copy>` (Task 33)

- [x] **Step 1: Viết `bench/compare.ts` mode `parity`**

Chạy hai indexer với `--out` vào scratchpad, đọc hai JSON, so số lượng từng loại; `ok` khi mọi loại của Rust ≥ Bun.

- [x] **Step 2: Chạy trên his-server**

Run: `CTXHUB_RAW=1 bun bench/compare.ts parity --repo ~/MedViet/Backend/his-server`
Expected: dòng cuối `parity: ok`. Nếu `FAIL`: sửa ở task của phần đó (5, 7, 8, 9) rồi chạy lại; không sang Task 33 khi chưa `ok`.

- [x] **Step 3: Commit**

Run: `git add bench/compare.ts sdlc/changes/2026-11-26-context-hub-rust-port/progress.md && git commit -m "bench: compare Bun and Rust indexers"`
Expected: một commit

### Task 33: Đổi bản, gỡ Bun, đo hiệu năng

**Files:**
- Modify: `plugin/hooks/hooks.json` (mọi `bun "${CLAUDE_PLUGIN_ROOT}/hooks/hook.ts"` → `"${CLAUDE_PLUGIN_ROOT}/bin/ctxhub" hook`, Stop → `… stop`; giữ matcher, timeout), `plugin/.claude-plugin/plugin.json` + `plugin/.mcp.json` (`version: "1.0.0"`, MCP `command` = binary `bridge`), `AGENTS.md`, `README.md`, `package.json` (chỉ còn devDependencies cho test/bench), `bench/compare.ts` (mode `perf`)
- Delete: `src/`, `engine/`, `plugin/**/*.ts`, `codex/install.ts`, `antigravity/install.ts`, các file TS nhóm B trong `tests/`
- Create: `sdlc/changes/2026-11-26-context-hub-rust-port/perf-report.md`

**Interfaces:**
- Consumes: mọi task trước
- Produces: plugin 1.0.0 chạy bằng binary; tag `v0.6.0-bun`

- [x] **Step 1: Đo bản Bun trước khi gỡ**

Run: `CTXHUB_RAW=1 bun bench/compare.ts perf --side bun --repo . --repo ~/MedViet/Backend/his-server --hub <bản sao ~/.ctxhub/data trong scratchpad>`
Expected: ghi số đo bản Bun (RSS server rảnh, RSS bridge rảnh, hook p95 từng loại, thời gian + đỉnh RSS `index --full`, p95 `hub` find/symbol/impact) vào `perf-report.md`

- [x] **Step 2: Tag và đổi plugin**

Run: `git tag v0.6.0-bun && cd hub && cargo build --release && cd .. && hub/target/release/ctxhub install plugin`
Expected: `plugin/bin/ctxhub --help` exit 0

- [x] **Step 3: Migrate hub thật (cùng Hai)**

Hai dừng server Bun; chạy `ctxhub admin backup` rồi `ctxhub admin migrate`; in `MigrateReport`. Expected: `kept_tables` đủ 13 bảng người dùng, `reingested` = số `repo_state`.

- [x] **Step 4: Gỡ code Bun và test nhóm B**

Run: `git rm -r src engine codex/install.ts antigravity/install.ts && git rm $(git ls-files 'plugin/**/*.ts') && git rm <các file nhóm B>`
Expected: `git ls-files src engine 'plugin/**/*.ts' codex/install.ts antigravity/install.ts` rỗng

- [x] **Step 5: Kiểm đủ bộ**

Run: `cd hub && cargo build --release --target aarch64-apple-darwin && cargo build --release --target x86_64-apple-darwin && cargo clippy --workspace -- -D warnings && cargo test --workspace && cd .. && CTXHUB_BIN=hub/target/release/ctxhub CTXHUB_RAW=1 bun test`
Expected: mọi lệnh exit 0; `bun test` chỉ còn nhóm A + bench, 0 fail

- [x] **Step 6: Đo bản Rust, viết báo cáo**

Run: `CTXHUB_RAW=1 bun bench/compare.ts perf --side rust …` (cùng tham số Step 1)
Expected: `perf-report.md` có bảng hai cột Bun/Rust cho từng chỉ số R29, cột "đạt mục tiêu", và nguyên nhân cho chỉ số chưa đạt

- [x] **Step 7: Commit**

Run: `git add -A plugin AGENTS.md README.md package.json bench sdlc .gitignore && git commit -m "feat!: switch Context Hub to the Rust ctxhub binary (plugin 1.0.0)"`
Expected: một commit; `git status` sạch trừ file không track sẵn có
