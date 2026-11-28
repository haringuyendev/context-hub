# Context Hub

Kho ngữ cảnh dự án dùng chung: `ctxhub index` index repo (C# và các ngôn ngữ khác) trên máy dev, server `ctxhub serve` (Rust, SQLite) lưu index và trả lời BA/dev qua MCP. Một binary Rust duy nhất `ctxhub` (workspace `hub/`); không còn runtime Bun cho hub. Bun chỉ còn để chạy test nhóm A và bộ bench (TS).

## Commands
- Build: `cd hub && cargo build --release` (binary `hub/target/release/ctxhub`; macOS arm64 và x64: thêm `--target aarch64-apple-darwin` / `--target x86_64-apple-darwin`)
- Test: `cd hub && cargo test --workspace` (một test: `cargo test -p ctxhub-store --test db <tên>`) · nhóm A (TS, chạy với binary): `CTXHUB_BIN=hub/target/release/ctxhub bun test`
- Lint: `cd hub && cargo clippy --workspace --all-targets -- -D warnings`
- Server: `ctxhub serve` (đọc `CTXHUB_DATA`, `PORT`, `HOST`) · Admin: `ctxhub admin user add <tên> --role ba|dev|admin` · Index: `ctxhub index run --repo <path>`
- Hub local: `ctxhub admin init` (ghi `config.json` + `token` vào `CTXHUB_CONFIG_DIR`); plugin tự bật server ở `127.0.0.1` khi hook phiên đầu thấy hub tắt. Cài plugin: `ctxhub install plugin` (chép binary vào `plugin/bin/ctxhub` và `~/.local/bin/ctxhub`). Test plugin: `cargo test -p ctxhub-plugin`; test TS còn lại là nhóm A (`plugin-bridge`, `plugin-folder`, `plugin-handoff`, `plugin-latency-session`, `plugin-prompt`, `plugin-session-log-off`, `plugin-session-start`, `server-tools-size`, `data-format`, `bench-*`)
- Chuyển hub Bun cũ: `ctxhub admin backup <file>` rồi `ctxhub admin migrate` (dừng server Bun trước).

## Conventions
- Dữ liệu runtime (SQLite, file nộp) chỉ nằm dưới `CTXHUB_DATA`; test dùng thư mục tạm, không chạy trên `./data` thật.
- `src` được import từ `engine` (secrets, types); chiều ngược lại thì không.
- Không tích hợp hệ thống ngoài (GitLab, Lark, Drive, Jira) trong code; dev/BA nộp dữ liệu vào hub.
- Token chỉ lưu dạng hash; log tool ghi kích thước payload, không ghi nội dung.

## Architecture
- Cargo workspace `hub/`, binary `ctxhub` (`crates/ctxhub`) với lệnh con `serve`, `admin`, `index`, `hook`, `stop`, `bridge`, `install`. Phụ thuộc: `store` không phụ thuộc `server`; `index` không phụ thuộc `store`; hook và bridge không tạo tokio runtime nhiều luồng và không mở SQLite khi không cần.
- `crates/core` (`ctxhub-core`): kiểu chung, cấu hình, che secret, định dạng index, văn bản. `crates/index` (`ctxhub-index`): parse (tree-sitter, 16 ngôn ngữ), gom endpoint/handler/entity/tính năng, lịch sử commit, tài liệu, che secret, ghi `index.json.gz`; `discovery.rs` tạo `discovery_graph` (Louvain hoặc nạp Graphify `graph.json` v1 qua `--graph-json`); `setup.rs` cài hook `post-commit` (mẫu `crates/index/assets/post-commit`).
- `crates/store` (`ctxhub-store`): SQLite (`schema.rs`, bảng `fs_*`), user/role/token hash, nạp index và discovery graph, truy vấn (`queries/`), tài liệu, ghi chú, tri thức, phiên, `migrate.rs` (chuyển hub Bun cũ), `backup.rs`.
- `crates/server` (`ctxhub-server`): axum: `/health`, `POST /api/submit`, REST cho hook (`GET /api/repo|state|file`, `POST /api/repos|recall|note|submit-discovery`, `api.rs`), `/mcp` (Streamable HTTP, bearer token theo user). `mcp/` → 15 tool + `instructions` theo vai; tool `fast_search` (6.144 byte, depth `0..2`) cho tra cứu/khám phá diện rộng; tool `hub` (`mcp/hub_tool.rs`) có 8 mode cho lập kế hoạch/triển khai chi tiết: find, symbol, impact, changes, recall, get, feature, overview. `admin.rs` là `ctxhub admin`.
- `crates/plugin` (`ctxhub-plugin`, Claude Code, Codex, Antigravity): `hook.rs` + `events/` (8 sự kiện đăng ký trong `plugin/hooks/hooks.json`: 7 vào `ctxhub hook`, `Stop` vào `ctxhub stop`); `server.rs` (`ensure_server`) tự khởi động server local khi hub tắt; `bridge.rs` là cầu nối MCP stdio → `/mcp` và phục vụ tool cục bộ `hub_exec`, `hub_find_output` (`local_tools.rs`, `tools/`; kho output `output_store.rs`), đọc địa chỉ và token từ thư mục cấu hình, người dùng không đặt biến môi trường; `install/` là `ctxhub install codex|antigravity|plugin`. `plugin/` (thư mục gốc) chỉ còn dữ liệu: `hooks/hooks.json`, `.mcp.json` (`bin/ctxhub bridge`), `skills/`, `templates/`, `.claude-plugin/`; `bin/ctxhub` là binary chép vào, không commit (gitignore). `codex/` và `antigravity/` chỉ còn skill/rules markdown (được nhúng vào binary, test giữ chúng bằng nhau). `desktop/` (Claude Desktop): chưa có.
- Output sandbox: plugin chặn trước lệnh build/test, `curl`/`wget`/fetch viết thẳng trong lệnh, Read/cat file dữ liệu > 16 KB và chuyển sang `hub_exec` (không chặn WebFetch: Claude Code đã trả phần trả lời do model rút gọn, không phải nguyên trang; từ 0.4.1); output tool MCP bên thứ ba > 4 KB thay bằng con trỏ. `CTXHUB_SANDBOX=force` ép bật; tự tắt khi plugin context-mode đang bật. Tắt: `CTXHUB_SANDBOX=0`, `"sandbox": false` trong `ctxhub.json`, tiền tố `CTXHUB_RAW=1`. Kho output ở `<CTXHUB_CONFIG_DIR>/sandbox/`, không lên server. Tool của hộp (plugin 0.4.0): `hub_exec`, `hub_batch` (chạy mã/lệnh, chỉ lưu và trả đoạn liên quan), `hub_index` (nạp văn bản vào kho), `hub_fetch` (tải web về kho), `hub_find_output` (tra lại kho và code), `hub_resume` (khôi phục sau nén), `hub_stats`, `hub_doctor`, `hub_purge` (cần `confirm:true`). `bun src/admin.ts init` thêm 5 tool vào `permissions.allow` (cho phép sẵn: `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_index`; 4 tool còn lại `hub_exec`, `hub_batch`, `hub_fetch`, `hub_purge` hỏi xác nhận như `ctx_execute` của context-mode) của `~/.claude/settings.json` (`CLAUDE_SETTINGS_PATH` ghi đè, rồi tới `$CLAUDE_CONFIG_DIR/settings.json`; bản cũ lưu `settings.json.bak-ctxhub`; chạy lại khi hub đã khởi tạo thì chỉ cập nhật quyền, kể cả đổi 5 luật tên cũ `medviet-context-hub` sang tên mới). Lệnh khớp luật Bash deny/ask trong settings được để cho Claude Code xử lý (hook không chặn, `hub_exec` từ chối). `hub_exec` chạy mã tùy ý (Claude Code hỏi xác nhận mỗi lần; không cho phép sẵn); luật Bash deny/ask chỉ kiểm tốt nhất có thể theo từng đoạn `&& || ; | &` của shell, không kiểm cho JS/TS; ở chế độ bypass, luật deny không bảo vệ hoàn toàn trước `hub_exec`. `cwd` phải nằm trong thư mục dự án. Script javascript/typescript của `hub_exec` có sẵn `hub`: `hub.find/symbol/impact` (gọi tool hub, chỉ đọc), `hub.search` (kho output), `hub.read` (file trong dự án), `hub.fetch` (qua cùng luật chặn địa chỉ nội bộ), cùng `hub.save/load/list` (async; kết quả có tên, JSON ≤ 1 MB mỗi giá trị, giữ 7 ngày (hết hạn khi đọc, xóa khi mở kho; `hub_purge` all xóa luôn, purge theo phiên hoặc nhãn thì không), lưu ở `<CTXHUB_CONFIG_DIR>/sandbox/`, hiện ở mục "Đã lưu" của `hub_resume`). Script không ghi được gì lên hub. `hub_fetch` từ chối địa chỉ nội bộ; `fetch_allow` trong `config.json` (mảng tên host trần, không scheme, không cổng; `init` giữ nguyên mảng này) cho phép host đó trên mọi cổng, và cho IP như `127.0.0.1` thì mở loopback.
- Độ trễ hook: `hub/crates/plugin/tests/latency.rs` giữ p95 dưới 300 ms (build release) trên hub tạm có 35 repo, 100 ghi chú.


## Verifying your work
- Chạy build, test, clippy ở trên trước khi báo xong và dán output.
- Test đỏ thì sửa code, không sửa hay xóa test.

## Things agents get wrong
- Máy này không có `timeout`; dùng `bun`/`node` cho script phụ, chờ bằng `hcom listen N`.
- Hook chặn `curl`/`wget`; test HTTP bằng script bun dùng `fetch`.
- Bun's transpiler drops a statement that starts with `declare(` (treated as the TS keyword); never name a helper `declare`.

## SDLC harness
Repo dùng ai-native-sdlc. Mỗi thay đổi nằm trong `sdlc/changes/<date>-<slug>/` (intent → spec → plan → review, trạng thái ở progress.md). Đọc progress.md của change trước khi làm tiếp. Bài học sự cố ở `sdlc/lessons/`.
