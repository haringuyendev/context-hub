# Spec: Context Hub bản Rust: viết lại bản hiện tại, index mọi ngôn ngữ, một đồ thị chung
From: intent.md (2026-11-26). Status: accepted (Hai, 2026-11-27).

Nguồn quyết định: **(Hai)** là anh Hai đã nói; **(Claude quyết)** là lựa chọn của agent, chưa được anh Hai xác nhận riêng. Dòng không có nhãn là sự thật đã kiểm trên repo hoặc trên máy.

## Requirements

### Đổi một lần
- **R1** Bản Rust thay bản Bun một lần khi đủ chức năng, không chạy lẫn hai bản trong thời gian chuyển **(Hai)**. Trong lúc làm, bản Bun vẫn chạy bình thường trên máy anh Hai. Bản Rust phát triển song song trong `hub/` và chỉ đụng tới dữ liệu thật ở bước chuyển (M5).
- **R2** Sau khi chuyển, `src/`, `engine/`, `plugin/**/*.ts`, `codex/install.ts`, `antigravity/install.ts` cùng các dependency npm của chúng được gỡ khỏi repo. Chỉ còn `tests/` (R33), `desktop/` (ngoài phạm vi) và bộ bench (R35) dùng bun.

### Contract giữ nguyên
- **R3** Server có các route giống hệt bản hiện tại: `GET /health`, `POST /api/submit`, `GET /api/format`, `GET /api/repo`, `POST /api/repos`, `GET /api/state`, `GET /api/file`, `GET /api/hint`, `POST /api/recall`, `POST /api/usage`, `POST /api/note`, `POST /api/submit-discovery`, `POST /api/session/records`, `GET /api/handoff`, `GET /api/session/:id`, `/mcp` (Streamable HTTP). Phương thức, tham số, mã trạng thái, khuôn JSON, xác thực (bearer token, vai `ba|dev|admin`, `devOnly`) và giới hạn tần suất như bản Bun.
- **R4** `/mcp` có đúng 15 tool với tên và input schema hiện tại: `hub` (8 mode: find, symbol, impact, changes, recall, get, feature, overview), `fast_search` (depth 0..2, trần 6.144 byte), `hub_feature`, `hub_features`, `hub_file`, `hub_get`, `hub_impact`, `hub_note`, `hub_projects`, `hub_search`, `hub_state`, `hub_submit`, `hub_submit_document`, `hub_symbol`, `hub_timeline`. `instructions` theo vai giữ nguyên nội dung. Trần byte, cursor `more` và cách dẫn nguồn (repo, file, dòng, commit) giữ nguyên.
- **R5** Lệnh admin giữ nguyên tên, cờ và mã thoát: `init`, `user add|revoke`, `project add`, `repo list`, `submission list|delete`, `backup`, `restore`, `log scrub`, và các lệnh khác đang có trong `src/admin.ts`. `init` vẫn ghi `config.json` + `token` vào `CTXHUB_CONFIG_DIR` và cập nhật `permissions.allow` theo đúng thứ tự tìm settings hiện tại (`CLAUDE_SETTINGS_PATH`, `$CLAUDE_CONFIG_DIR/settings.json`, `~/.claude/settings.json`, bản lưu `settings.json.bak-ctxhub`).
- **R6** Indexer giữ nguyên lệnh và cờ: `run [--full] [--out] [--repo] [--graph-json]`, `submit [--summary] [--repo]`, `setup [--project] [--server] [--token] [--repo]`, `enroll --project (--repo|--all) [--conventions] [--git-hooks] [--name] [--move]`. Hook `post-commit` vẫn hoạt động và vẫn ghi lỗi vào `.git/ctxhub.log`.
- **R7** Biến môi trường và file cấu hình giữ nguyên ý nghĩa: `CTXHUB_DATA`, `PORT`, `CTXHUB_CONFIG_DIR`, `CTXHUB_SANDBOX`, `CTXHUB_RAW`, `CLAUDE_SETTINGS_PATH`, `CLAUDE_CONFIG_DIR`, `config.json` (kể cả `fetch_allow`), `token`, `ctxhub.json` (kể cả `"sandbox": false`).
- **R8** Token vẫn lưu dạng SHA-256 hex, nên token đang dùng vẫn đăng nhập được sau khi chuyển. Log tool chỉ ghi kích thước payload, không ghi nội dung. Secret được che trước khi ghi index, với cùng bộ mẫu như `engine/secrets.ts`.
- **R9** Server nhận `index.json.gz` `format_version` `"1"` (bản Bun, các submission đã lưu và bản do indexer Rust tạo ra). Indexer Rust giữ `FORMAT_VERSION` `"1"`: phần nó thêm (ngôn ngữ, symbol, cạnh và phần tổng hợp) là trường tùy chọn, như `graph` và `discovery_graph` đã từng thêm; mọi trường cũ giữ nguyên. `GET /api/format` báo `"1"` (ruling ở plan, thay cho "2"; Hai chấp nhận 2026-11-27).
- **R10** Vẫn nhận `graph.json` v1 của Graphify, qua `--graph-json` và qua `hub_submit` kind `discovery-graph`, như `normalizeGraphifyJson` hiện tại.

### Plugin và sandbox
- **R11** Hook chạy cho cả 8 sự kiện như `plugin/hooks/hooks.json` hiện tại (SessionStart, UserPromptSubmit, PreToolUse `Bash|Read`, PostToolUse, PostToolUseFailure, PreCompact, SessionEnd, Stop), cùng matcher, cùng timeout, cùng nội dung `additionalContext` và cùng quyết định chặn/cho phép. Hook vẫn im lặng ở repo chưa ghi danh.
- **R12** `ensureServer` vẫn tự bật server ở `127.0.0.1` khi hub tắt. Khi đã có server sống thì không bật thêm cái thứ hai, kể cả khi nhiều hook chạy cùng lúc. Lúc đo ngày 2026-11-26 có hai tiến trình `src/server.ts` chạy song song.
- **R13** Cầu nối MCP stdio sang `/mcp` và 9 tool cục bộ `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge` giữ nguyên tên, schema và hành vi mô tả trong `AGENTS.md`: chặn build/test, `curl`/`wget`, Read file dữ liệu > 16 KB; output tool bên thứ ba > 4 KB thay bằng con trỏ; luật Bash deny/ask kiểm theo từng đoạn `&& || ; | &`; `cwd` phải nằm trong dự án; `hub_fetch` chặn địa chỉ nội bộ trừ `fetch_allow`; tự tắt khi context-mode đang bật.
- **R14** Kho output ở `<CTXHUB_CONFIG_DIR>/sandbox/` đọc được dữ liệu bản Bun đã ghi, kể cả `hub.save/load/list` (JSON ≤ 1 MB mỗi giá trị, giữ 7 ngày).
- **R15** Script `javascript`/`typescript` của `hub_exec` vẫn có sẵn `hub.find/symbol/impact/search/read/fetch/save/load/list` với cùng chữ ký. Script vẫn chạy bằng bun (hoặc node cho javascript) có trên máy. Không có runtime đó thì tool trả lỗi rõ ràng. Script `shell` chạy bằng `/bin/sh` như hiện tại.
- **R16** Gói cài cho Codex và Antigravity làm được những gì `codex/install.ts` và `antigravity/install.ts` đang làm, qua một lệnh của binary (R31).

### Index mọi ngôn ngữ
- **R17** Tầng chung: mọi file có grammar tree-sitter đi kèm đều được trích định nghĩa (class, interface, struct, enum, function, method, field…), tham chiếu, import và lời gọi hàm, theo một mô hình symbol và cạnh dùng chung cho mọi ngôn ngữ.
- **R18** Bản đầu nhúng sẵn grammar cho: C#, TypeScript, TSX, JavaScript, Python, Java, Rust **(Hai)**; Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash **(Claude quyết, theo hướng "toàn bộ ngôn ngữ giống kiểu gitnexus" của Hai)**. Ngoài ra vẫn đọc SQL migration, `.repx` và tài liệu như bản hiện tại.
- **R19** Thêm một ngôn ngữ nghĩa là thêm crate grammar và một bộ file query trong `hub/crates/index/queries/<lang>/`, không phải viết bộ trích mới. Có test mẫu (fixture) cho mỗi ngôn ngữ của R18.
- **R20** Tầng framework chạy chồng lên tầng chung, đọc symbol và cạnh của tầng chung thay vì tự parse lại, rồi thêm route/endpoint, handler, service, entity, DI và flow:
  - C#: ASP.NET, MediatR, quy ước his-server (giữ đủ những gì `engine/extract/*` và `engine/graph/entry-aspnet.ts`, `entry-hisserver.ts`, `mediatr.ts`, `di.ts` đang trích).
  - TypeScript/JavaScript/Node: Express, Nest, Next (giữ như `entry-express.ts`, `entry-nest.ts`, `entry-next.ts`).
  - Python: FastAPI, Flask, Django **(Claude quyết framework)**.
  - Java: Spring (MVC/Boot) **(Claude quyết)**.
  - Rust: Axum, Actix-web **(Claude quyết)**.
- **R21** Ngôn ngữ không có grammar thì xử lý như `generic` hiện tại: danh sách file, chunk markdown và văn bản.
- **R22** Repo C#/TS hiện có cho kết quả không kém bản Bun: mọi test engine hiện có (R33) đều đạt, và trên his-server số endpoint, handler, entity, flow không ít hơn bản Bun (so ở R35).

### Một đồ thị chung, tìm nhanh, tổng hợp sẵn
- **R23** Index code (`g_*`, `symbols`, `calls`, `endpoints`, …) và discovery graph (`fs_*`) gộp thành một đồ thị trong SQLite. Nút gồm: file, symbol, route, entity, flow, feature, community, đoạn tài liệu, ghi chú, mục tri thức, commit. Cạnh gồm: contains, calls, imports, extends, implements, injects, handles, reads/writes entity, step_of flow, belongs_to feature/community, mentions, changed_in.
- **R24** Các tool `hub`, `fast_search` và `hub_*` của R4 trả lời trên đồ thị chung. Khuôn output giữ như R4. Nội dung được phép nhiều hơn, vì có thêm ngôn ngữ, nhưng không được ít hơn.
- **R25** Phân cụm cộng đồng (Leiden, hoặc Louvain có bước tinh chỉnh) chạy bằng Rust ngay khi ingest, trên đồ thị chung. Không cần cài Graphify.
- **R26** Khi ingest, tính sẵn phần tổng hợp cho từng cụm và từng tính năng (thành phần chính, route, entity, tài liệu và ghi chú liên quan, symbol trung tâm). `hub` mode `overview`/`feature` và `fast_search` đọc ra từ đó, không phải tính lại lúc truy vấn.
- **R27** Tìm kiếm dùng FTS5 `unicode61 remove_diacritics 2` cho văn bản và `trigram` cho tên symbol và đường dẫn, như bản hiện tại. Thứ hạng cộng thêm độ trung tâm trên đồ thị.
- **R28** Index tăng dần: indexer chỉ parse lại file đổi nội dung (theo hash, cache trên máy dev như `engine/cache.ts`). Server chỉ thay phần của các file đã đổi khi nhận submission mới, rồi tính lại cụm và tổng hợp.

### Phi chức năng
- **R29** Mục tiêu hiệu năng **(con số do Claude quyết; số đo baseline ở Design)**, đo trên cùng máy, cùng dữ liệu. Chỉ đo và báo cáo sau khi xong, không phải điều kiện để chuyển **(Hai, 2026-11-27)**. Chỉ số nào không đạt thì ghi vào báo cáo cùng nguyên nhân, việc tối ưu thêm thành change sau:
  - Server lúc rảnh (hub thật ~437 MB dữ liệu): RSS ≤ 40 MB.
  - Cầu nối lúc rảnh: RSS ≤ 10 MB mỗi tiến trình.
  - Hook p95 trong `tests/plugin-latency.test.ts` (35 repo, 100 ghi chú): ≤ 60 ms mỗi loại hook, nghĩa là test hiện có (300 ms) đạt cả khi máy bận.
  - `index run --full` trên repo `context_hub`: ≤ 3 giây và đỉnh RSS ≤ 200 MB.
  - Trên his-server: thời gian index `--full` ≤ 40% bản Bun.
  - Truy vấn `hub` mode find/symbol/impact trên hub thật: p95 ≤ 50 ms phía server.
- **R30** Chỉ build cho macOS arm64 và x64 **(Claude quyết, vì Hai dùng cá nhân trên Mac)**. Code không dùng API chỉ có trên macOS khi đã có cách đa nền tảng, để sau này build được cho Linux.
- **R31** Một binary duy nhất `ctxhub` với các lệnh con `serve`, `admin …`, `index …`, `hook`, `stop`, `bridge`, `install codex|antigravity|plugin` **(Claude quyết)**.
- **R32** Dữ liệu runtime chỉ nằm dưới `CTXHUB_DATA` và `CTXHUB_CONFIG_DIR`. Test dùng thư mục tạm. Code không tích hợp hệ thống ngoài (GitLab, Lark, Drive, Jira).

## Design

### Vị trí trong repo
Cargo workspace ở `hub/` (thư mục đang trống) **(Claude quyết)**:

| Crate | Việc | Phụ thuộc |
|---|---|---|
| `core` | kiểu chung, cấu hình (R7), che secret (R8), định dạng index v1/v2 (R9), lỗi | serde, regex |
| `store` | mở SQLite, schema + migration, ingest, mọi truy vấn của đồ thị chung (R23–R28) | core, rusqlite (`bundled`, FTS5) |
| `index` | tree-sitter, query theo ngôn ngữ, tầng framework, git, tài liệu, cache, phân cụm (R17–R22, R25) | core, tree-sitter + crate grammar, rayon |
| `server` | Axum: REST (R3), `/mcp` (R4), auth, giới hạn tần suất, admin (R5) | core, store, axum, tokio, rmcp |
| `plugin` | hook (R11), `ensureServer` (R12), cầu nối + tool cục bộ + sandbox (R13–R15), cài gói (R16) | core, tokio, reqwest (rustls) |
| `ctxhub` | binary duy nhất, dispatch lệnh con (R31) | tất cả, clap |

`store` không phụ thuộc `server`, `index` không phụ thuộc `store`. Hook và bridge không khởi tạo tokio runtime nhiều luồng hay mở SQLite khi không cần, để khởi động nhanh (R29).

### Lựa chọn kỹ thuật (Claude quyết)
- HTTP: `axum` + `tokio`. MCP phía server: `rmcp` (Streamable HTTP). Nếu `rmcp` không hỗ trợ được bearer theo user hay `instructions` theo vai thì tự viết JSON-RPC trên axum (kiểm ở task đầu của mốc server).
- SQLite: `rusqlite` với `bundled`, chế độ WAL. Có một luồng ghi và một pool đọc nhỏ.
- Parse: crate `tree-sitter` native và crate grammar chính thức của từng ngôn ngữ, không dùng WASM. Parse song song theo file bằng `rayon`.
- Tài liệu: `.docx` đọc bằng `zip` + `quick-xml`; `.pdf` bằng một crate trích văn bản thuần Rust. Kết quả trích phải đạt các test tài liệu hiện có (`tests/fixtures`).
- Nén: `flate2`. JSON: `serde_json`. HTTP client (bridge, `hub_fetch`, submit): `reqwest` với rustls.
- Phân cụm: tự viết Leiden trên danh sách cạnh có trọng số, có seed cố định để kết quả ổn định giữa các lần chạy.

### Schema và dữ liệu
- Bảng chứa dữ liệu người dùng giữ nguyên tên cột và ý nghĩa: `users`, `projects`, `repos`, `repo_state`, `submissions`, `knowledge`, `work_notes`, `note_refs`, `session`, `session_record`(+fts), `usage`, `tool_log`, `candidate`. File nộp ở `CTXHUB_DATA/submissions/` giữ nguyên.
- Bảng dẫn xuất (`features`, `endpoints`, `handlers`, `services`, `entities`, `migrations`, `reports`, `tests`, `symbols`, `calls`, `commits`, `files`, `chunks`, `feature_search`, `g_*`, `fs_*` và các bảng fts của chúng) được thay bằng schema đồ thị chung:
  - `node(id, repo_state_key, kind, name, qualified_name, file, line_start, line_end, lang, attrs_json)`
  - `edge(src, dst, kind, weight, attrs_json)`
  - `community(id, repo_state_key, level, label, summary_json)`
  - `summary(scope_kind, scope_id, body_json)`
  - `node_fts`, `node_trigram`, `chunk_fts`, `commit_fts`
  
  Tên cột cuối cùng do plan chốt **(Claude quyết)**.
- Migration một lần (lệnh `ctxhub admin migrate`): sao lưu bằng `backup`, giữ bảng người dùng, xóa bảng dẫn xuất, rồi ingest lại submission mới nhất của mỗi `repo_state` từ `submissions/`. Discovery graph nộp qua `submit-discovery` hoặc `--graph-json` chỉ nằm trong bảng `fs_*`, không có file payload, nên migration chuyển thẳng các dòng `fs_*` sang đồ thị chung thay vì ingest lại. Người dùng không phải nộp lại (intent). Submission cũ ở format v1 không có ngôn ngữ mới; repo nào cần thì index lại bằng bản Rust ở lần commit sau, hoặc chạy `index run` **(Claude quyết)**.

### Hook và cầu nối
- `hooks.json` gọi `"${CLAUDE_PLUGIN_ROOT}/bin/ctxhub" hook --agent claude-code` (Stop gọi `… stop`). Binary nằm trong `plugin/bin/` để plugin không trỏ ra ngoài thư mục của nó.
- Hook đọc stdin JSON, gọi REST bằng một client HTTP đồng bộ nhỏ có timeout và không giữ kết nối, rồi in output.
- `ensureServer` dùng file khóa ở `CTXHUB_CONFIG_DIR` (`flock`) cộng với kiểm `/health`, để chỉ một tiến trình được bật server (R12).
- SDK cho `hub_exec` (R15): bridge mở một endpoint loopback chỉ sống trong suốt lần chạy, có token dùng một lần. Một file prelude JS nhỏ nhúng trong binary, ghi vào `sandbox/`, định nghĩa `globalThis.hub` gọi về endpoint đó. Bun chạy với `--preload`, node chạy với `--import` **(Claude quyết)**.

### Phân phối (Claude quyết)
Dùng cá nhân trên Mac nên không cần kênh phát hành: `cargo build --release` rồi `ctxhub install plugin` chép binary vào `plugin/bin/ctxhub` (gitignore) và `~/.local/bin/ctxhub`. Phiên bản plugin là `1.0.0`.

### Baseline đo ngày 2026-11-26 (bản Bun, máy đang có tải khác)
- RSS: `src/server.ts` ~79 MB, tiến trình thứ hai ~22 MB. `mcp-bridge.ts` ~18 MB × 6. Khởi động `bun -e 0` mất 40–60 ms.
- `tests/plugin-latency.test.ts`: p95 phiên đầu 529 ms, prompt 398 ms, file 573 ms; shell 155 ms; sandbox pre 125 ms, post 159 ms; với 50 mục tri thức thì 298/285/315 ms. 3/5 test vượt mức 300 ms khi máy bận.
- `bun engine/cli.ts run --full --repo .` (context_hub): 10,7 giây, đỉnh RSS ~524 MB.
- Chưa đo trên his-server (`~/MedViet/Backend/his-server`, 690 file `.cs`). R35 đo cả hai bản trên cùng một commit của repo này trước khi chuyển.

### Mốc
Thứ tự làm. Chỉ chuyển ở M5 (R1).
- **M0** Workspace, `core`, `store` (schema, migrate trên bản sao hub thật), khung binary.
- **M1** Indexer: tầng chung cho mọi ngôn ngữ của R18, tầng framework C#/TS ngang bản Bun, git, tài liệu, secret, cache, format `"1"` với trường mới tùy chọn (R9).
- **M2** Server: REST, auth, admin, `/mcp` với 15 tool trên đồ thị chung, phân cụm và tổng hợp.
- **M3** Plugin: hook, `ensureServer`, bridge, sandbox, 9 tool cục bộ, SDK `hub_exec`, cài Codex/Antigravity.
- **M4** Tầng framework Python, Java, Rust; fixture cho từng ngôn ngữ.
- **M5** So kết quả his-server (R22), migrate hub thật, đổi `hooks.json` và plugin 1.0.0, cập nhật `AGENTS.md`/README, gỡ code Bun (R2), rồi đo hiệu năng hai bản và viết báo cáo (R29, R35).

### Test
- **R33** Test hiện có là thước đo hành vi. Test hộp đen (gọi HTTP, chạy CLI, chạy hook như tiến trình con) chạy với binary Rust qua biến `CTXHUB_BIN`. Các helper trong `tests/` như `plugin-hook-harness.ts` chỉ được thêm cách khởi chạy binary, không đổi khẳng định nào. Test hộp trắng (import trực tiếp hàm TS trong `src/`, `engine/`, `plugin/`) được viết lại thành `cargo test`, cùng ca và cùng dữ liệu vào/ra; danh sách ánh xạ test TS sang Rust nằm trong plan. Xem Flagged concerns 1. Khi thiết kế mới (R25–R27) cho kết quả khác điều một test hiện có khẳng định, test thắng. Độ trung tâm chỉ dùng để phá thế hòa khi thứ hạng bản Bun bằng nhau. Phân cụm Leiden phải đạt mọi test discovery hiện có **(Claude quyết)**.
- **R34** Test mới bằng `cargo test` cho: từng ngôn ngữ của R18, từng framework của R20, đồ thị chung, migration, `ensureServer` khi chạy song song, Leiden ổn định theo seed.
- **R35** Bộ bench (`tests/bench-*`, giữ bằng TS) thêm phép đo R29 cho cả hai bản trên cùng dữ liệu và in bảng so sánh. M5 chỉ bắt đầu khi R22 đạt. Số đo R29 chạy sau khi chuyển và ghi vào báo cáo (Hai).
- Build: `cargo build --release`, `cargo clippy -- -D warnings`, `cargo test`, cùng với `bun test` (test hộp đen chạy với `CTXHUB_BIN`).

### Đổi bản và quay lại
Chuyển (M5): dừng server Bun, `ctxhub admin backup`, `ctxhub admin migrate`, cài plugin 1.0.0. Muốn quay lại thì `restore` bản sao lưu và cài lại plugin 0.6.0 từ git tag `v0.6.0-bun` (tạo trước khi gỡ code Bun) **(Claude quyết)**.

## Policies applied
Repo chưa có policy skill (`.agents/skills/policy-*` và `.claude/skills/policy-*` đều không có). Áp dụng quy ước trong `AGENTS.md`: dữ liệu runtime dưới `CTXHUB_DATA`, token chỉ lưu hash, log không ghi nội dung, không tích hợp hệ thống ngoài, test đỏ thì sửa code. `sdlc/lessons/` đang trống.

## Flagged concerns
1. **Viết lại test hộp trắng** (người quyết: Hai). `AGENTS.md` ghi "Test đỏ thì sửa code, không sửa hay xóa test". Nhưng nhiều file trong 113 file test import trực tiếp hàm TS. Khi gỡ code Bun (R2), các test này không chạy được nữa. Spec đề xuất viết lại thành `cargo test` với cùng ca, rồi xóa bản TS ở M5 (R33). Anh Hai đồng ý ngoại lệ này ngày 2026-11-27. Điều kiện: bản Rust giữ đủ ca và dữ liệu vào/ra của test TS, và plan có bảng ánh xạ để review đối chiếu.
2. **Phạm vi lớn.** Khoảng 18.500 dòng TS cộng thêm phần mới (R17–R28). Đổi một lần nghĩa là gần cuối mới được dùng thật. Rủi ro này đã được chấp nhận theo lựa chọn của Hai (R1).
3. **Giả định chưa kiểm chứng:** `rmcp` hỗ trợ Streamable HTTP với bearer theo user; crate trích PDF thuần Rust cho kết quả đạt test tài liệu hiện có; grammar tree-sitter chính thức có đủ cho mọi ngôn ngữ của R18 và tương thích một phiên bản `tree-sitter`. Mỗi giả định được kiểm ở task đầu của mốc liên quan.
4. **Format (R9)** giữ `"1"`: phần indexer Rust thêm là trường tùy chọn, `GET /api/format` báo `"1"` (ruling ở plan, Hai chấp nhận 2026-11-27; bản trước của mục này ghi "2").

## Answers to open questions
- **`hub_exec` chạy JS/TS bằng gì?** Vẫn bằng bun hoặc node có trên máy. SDK `hub.*` gọi về bridge qua loopback (R15, Design).
- **Binary đến tay người dùng bằng cách nào?** Build tại máy rồi chạy `ctxhub install plugin` (Design › Phân phối). Lý do: dùng cá nhân, chỉ trên macOS.
- **Hiệu năng là điều kiện chuyển hay mục tiêu?** Đo và báo cáo sau khi xong (Hai, R29).
- **Bench và `desktop/`?** Bench giữ bằng TS và đo cả hai bản (R35). `desktop/` không port, giữ nguyên (Out of scope).
- **Làm và phát hành từng phần hay một lần?** Một lần khi đủ bộ (Hai, R1). Mốc M0–M5 chỉ là thứ tự làm.
- **Ngôn ngữ nào có đủ bộ trích ở mốc đầu?** C#, TS/JS/Node, Python, Java, Rust có tầng framework (Hai, R20). Tầng chung phủ thêm Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash (R18).

## Out of scope
- Dashboard, Postgres, tenancy, luồng proposal/duyệt theo spec v1.1 (change `2026-11-16-context-hub-rust` đã bỏ).
- Embedding, vector search.
- Build cho Linux và Windows, kênh phát hành binary, ký và notarize.
- Port `desktop/` (Claude Desktop) và bộ bench.
- Gọi Graphify hoặc GitNexus khi chạy; chép mã của hai công cụ này.
- Tầng framework cho các ngôn ngữ ngoài R20 (chỉ có tầng chung).
- Dùng cho MedViet hay dùng thương mại.
