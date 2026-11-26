# Context Hub

Kho ngữ cảnh dự án dùng chung: `engine/` index repo C# trên máy dev, server Bun + Hono + SQLite lưu index và trả lời BA/dev qua MCP. Runtime: Bun + TypeScript, không có bước build.

## Commands
- Build: `bunx tsc --noEmit`
- Test: `bun test` (một test: `bun test tests/server-auth.test.ts -t "<tên>"`)
- Lint: chưa có
- Server: `bun run serve` (đọc `CTXHUB_DATA`, `PORT`) · Admin: `bun run admin user add <tên> --role ba|dev|admin` · Index: `bun run index -- run --repo <path>`
- Hub local: `bun src/admin.ts init` (ghi `config.json` + `token` vào `CTXHUB_CONFIG_DIR`); plugin tự bật server ở `127.0.0.1` khi hook phiên đầu thấy hub tắt. Test plugin: `bun test tests/plugin-server.test.ts tests/plugin-bridge.test.ts tests/plugin-latency.test.ts`.

## Conventions
- Dữ liệu runtime (SQLite, file nộp) chỉ nằm dưới `CTXHUB_DATA`; test dùng thư mục tạm, không chạy trên `./data` thật.
- `src` được import từ `engine` (secrets, types); chiều ngược lại thì không.
- Không tích hợp hệ thống ngoài (GitLab, Lark, Drive, Jira) trong code; dev/BA nộp dữ liệu vào hub.
- Token chỉ lưu dạng hash; log tool ghi kích thước payload, không ghi nội dung.

## Architecture
- `engine/` → `ctxhub-index`: parse C# (tree-sitter), gom endpoint/handler/entity/tính năng, lịch sử commit, tài liệu, che secret, ghi `index.json.gz`; `engine/graph/discovery.ts` tạo `discovery_graph` (Pure-TS Louvain hoặc nạp Graphify `graph.json` v1 qua `--graph-json`).
- `src/server.ts` → Hono: `/health`, `POST /api/submit`, REST cho hook (`GET /api/repo|state|file`, `POST /api/repos|recall|note|submit-discovery`, đăng ký trong `src/api.ts`), `/mcp` (Streamable HTTP, bearer token theo user). `src/mcp.ts` → 15 tool + `instructions` theo vai; tool `fast_search` (`src/queries/fast-search.ts`, 6.144 byte, depth `0..2`) cho tra cứu/khám phá diện rộng; tool `hub` (`src/hub-tool.ts`) có 8 mode cho lập kế hoạch/triển khai chi tiết: find, symbol, impact, changes, recall, get, feature, overview.
- `src/db.ts`, `src/fast-search-db.ts`, `auth.ts`, `admin.ts` (`bun run admin`), `ingest*.ts`, `queries*`, `documents.ts`, `secrets.ts` → SQLite, bảng `fs_*`, user/role/token hash, nạp index & discovery graph, truy vấn, trích văn bản tài liệu.
- `tests/` → `engine-*.test.ts`, `server-*.test.ts`; `tests/fixtures/` có repo C# giả `mini-his` và tài liệu mẫu.
- `plugin/` (Claude Code): `hooks/hooks.json` đăng ký 8 sự kiện (7 vào `hooks/hook.ts`, `Stop` vào `hooks/stop.ts`); `core/server.ts` (`ensureServer`) tự khởi động server local khi hub tắt; `bin/mcp-bridge.ts` là cầu nối MCP stdio → `/mcp` và phục vụ tool cục bộ `hub_exec`, `hub_find_output` (`core/local-tools.ts`; kho output `core/output-store.ts`), đọc địa chỉ và token từ thư mục cấu hình, người dùng không đặt biến môi trường. `plugin/` không import npm package hay file ngoài `plugin/`. `desktop/` (Claude Desktop): chưa có.
- Output sandbox: plugin chặn trước lệnh build/test, `curl`/`wget`/fetch viết thẳng trong lệnh, Read/cat file dữ liệu > 16 KB và chuyển sang `hub_exec` (không chặn WebFetch: Claude Code đã trả phần trả lời do model rút gọn, không phải nguyên trang; từ 0.4.1); output tool MCP bên thứ ba > 4 KB thay bằng con trỏ. `CTXHUB_SANDBOX=force` ép bật; tự tắt khi plugin context-mode đang bật. Tắt: `CTXHUB_SANDBOX=0`, `"sandbox": false` trong `ctxhub.json`, tiền tố `CTXHUB_RAW=1`. Kho output ở `<CTXHUB_CONFIG_DIR>/sandbox/`, không lên server. Tool của hộp (plugin 0.4.0): `hub_exec`, `hub_batch` (chạy mã/lệnh, chỉ lưu và trả đoạn liên quan), `hub_index` (nạp văn bản vào kho), `hub_fetch` (tải web về kho), `hub_find_output` (tra lại kho và code), `hub_resume` (khôi phục sau nén), `hub_stats`, `hub_doctor`, `hub_purge` (cần `confirm:true`). `bun src/admin.ts init` thêm 5 tool vào `permissions.allow` (cho phép sẵn: `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_index`; 4 tool còn lại `hub_exec`, `hub_batch`, `hub_fetch`, `hub_purge` hỏi xác nhận như `ctx_execute` của context-mode) của `~/.claude/settings.json` (`CLAUDE_SETTINGS_PATH` ghi đè, rồi tới `$CLAUDE_CONFIG_DIR/settings.json`; bản cũ lưu `settings.json.bak-ctxhub`; chạy lại khi hub đã khởi tạo thì chỉ cập nhật quyền, kể cả đổi 5 luật tên cũ `medviet-context-hub` sang tên mới). Lệnh khớp luật Bash deny/ask trong settings được để cho Claude Code xử lý (hook không chặn, `hub_exec` từ chối). `hub_exec` chạy mã tùy ý (Claude Code hỏi xác nhận mỗi lần; không cho phép sẵn); luật Bash deny/ask chỉ kiểm tốt nhất có thể theo từng đoạn `&& || ; | &` của shell, không kiểm cho JS/TS; ở chế độ bypass, luật deny không bảo vệ hoàn toàn trước `hub_exec`. `cwd` phải nằm trong thư mục dự án. Script javascript/typescript của `hub_exec` có sẵn `hub`: `hub.find/symbol/impact` (gọi tool hub, chỉ đọc), `hub.search` (kho output), `hub.read` (file trong dự án), `hub.fetch` (qua cùng luật chặn địa chỉ nội bộ), cùng `hub.save/load/list` (async; kết quả có tên, JSON ≤ 1 MB mỗi giá trị, giữ 7 ngày (hết hạn khi đọc, xóa khi mở kho; `hub_purge` all xóa luôn, purge theo phiên hoặc nhãn thì không), lưu ở `<CTXHUB_CONFIG_DIR>/sandbox/`, hiện ở mục "Đã lưu" của `hub_resume`). Script không ghi được gì lên hub. `hub_fetch` từ chối địa chỉ nội bộ; `fetch_allow` trong `config.json` (mảng tên host trần, không scheme, không cổng; `init` giữ nguyên mảng này) cho phép host đó trên mọi cổng, và cho IP như `127.0.0.1` thì mở loopback.
- Độ trễ hook: `tests/plugin-latency.test.ts` giữ p95 dưới 300 ms trên hub tạm có 35 repo, 100 ghi chú.

## Verifying your work
- Chạy build, test ở trên trước khi báo xong và dán output.
- Test đỏ thì sửa code, không sửa hay xóa test.

## Things agents get wrong
- Máy này không có `python` và `timeout`; dùng `bun`/`node`, chờ bằng `hcom listen N`.
- Hook chặn `curl`/`wget`; test HTTP bằng script bun dùng `fetch`.
- Bun's transpiler drops a statement that starts with `declare(` (treated as the TS keyword); never name a helper `declare`.

## SDLC harness
Repo dùng ai-native-sdlc. Mỗi thay đổi nằm trong `sdlc/changes/<date>-<slug>/` (intent → spec → plan → review, trạng thái ở progress.md). Đọc progress.md của change trước khi làm tiếp. Bài học sự cố ở `sdlc/lessons/`.
