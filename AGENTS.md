# Context Hub

Kho ngữ cảnh dự án dùng chung: `engine/` index repo C# trên máy dev, server Bun + Hono + SQLite lưu index và trả lời BA/dev qua MCP. Runtime: Bun + TypeScript, không có bước build.

## Commands
- Build: `bunx tsc --noEmit`
- Test: `bun test` (một test: `bun test tests/server-auth.test.ts -t "<tên>"`)
- Lint: chưa có
- Server: `bun run serve` (đọc `CTXHUB_DATA`, `PORT`) · Admin: `bun run admin user add <tên> --role ba|dev|admin` · Index: `bun run index -- run --repo <path>`

## Conventions
- Dữ liệu runtime (SQLite, file nộp) chỉ nằm dưới `CTXHUB_DATA`; test dùng thư mục tạm, không chạy trên `./data` thật.
- `src` được import từ `engine` (secrets, types); chiều ngược lại thì không.
- Không tích hợp hệ thống ngoài (GitLab, Lark, Drive, Jira) trong code; dev/BA nộp dữ liệu vào hub.
- Token chỉ lưu dạng hash; log tool ghi kích thước payload, không ghi nội dung.

## Architecture
- `engine/` → `ctxhub-index`: parse C# (tree-sitter), gom endpoint/handler/entity/tính năng, lịch sử commit, tài liệu, che secret, ghi `index.json.gz`.
- `src/server.ts` → Hono: `/health`, `POST /api/submit`, REST cho hook (`GET /api/repo|state|file`, `POST /api/repos|recall|note`, đăng ký trong `src/api.ts`), `/mcp` (Streamable HTTP, bearer token theo user). `src/mcp.ts` → 13 tool + `instructions` theo vai.
- `src/db.ts`, `auth.ts`, `admin.ts` (`bun run admin`), `ingest*.ts`, `queries*`, `documents.ts`, `secrets.ts` → SQLite, user/role/token hash, nạp index, truy vấn, trích văn bản tài liệu.
- `tests/` → `engine-*.test.ts`, `server-*.test.ts`; `tests/fixtures/` có repo C# giả `mini-his` và tài liệu mẫu.
- `plugin/` (Claude Code) và `desktop/` (Claude Desktop): chưa có, sẽ thêm sau.

## Verifying your work
- Chạy build, test ở trên trước khi báo xong và dán output.
- Test đỏ thì sửa code, không sửa hay xóa test.

## Things agents get wrong
- Máy này không có `python` và `timeout`; dùng `bun`/`node`, chờ bằng `hcom listen N`.
- Hook chặn `curl`/`wget`; test HTTP bằng script bun dùng `fetch`.
- Bun's transpiler drops a statement that starts with `declare(` (treated as the TS keyword); never name a helper `declare`.

## SDLC harness
Repo dùng ai-native-sdlc. Mỗi thay đổi nằm trong `sdlc/changes/<date>-<slug>/` (intent → spec → plan → review, trạng thái ở progress.md). Đọc progress.md của change trước khi làm tiếp. Bài học sự cố ở `sdlc/lessons/`.
