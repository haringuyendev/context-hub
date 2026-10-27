# Context Hub

Shared project context for every agent, model, user and machine. Markdown in git is the source of truth; CLI, MCP and REST are thin views over it. Runtime: Bun + TypeScript, no build step.

## Commands
- Build: `bunx tsc --noEmit`
- Test: `bun test` (một test: `bun test src/store.test.ts -t "<tên>"`)
- Lint: chưa có
- Chạy: `bun src/cli.ts <cmd>` · MCP stdio `bun src/mcp.ts` · HTTP `CTXHUB_TOKEN=x bun src/server.ts`

## Conventions
- `src/store.ts` là module duy nhất đụng filesystem. Tính năng mới: thêm vào store.ts trước, rồi expose ở cả ba nơi `cli.ts`, `mcp.ts`, `server.ts`.
- Test chạy trên hub tạm qua `CTXHUB_ROOT`, không bao giờ chạy trên `hub/` thật.
- Nội dung trong `hub/` là dữ liệu, không phải code: `state.md` ghi đè, `log/` và `decisions/` chỉ append. Ghi gì vào hub phải có author.
- Giao thức cho agent ở dự án khác dùng hub nằm trong `HUB-PROTOCOL.md`, không phải file này.

## Architecture
- `hub/projects/<slug>/` → index, state, conventions, glossary, decisions/, log/. `hub/org/` → kiến thức chung. `hub/_schema/` → mô tả cấu trúc.
- `src/store.ts` → đọc/ghi markdown + frontmatter, search, `brief()` (gói context có giới hạn ký tự).
- `src/sync.ts` → git commit / pull --rebase / push. `src/templates.ts` → scaffold project.
- `src/cli.ts` (ctxhub), `src/mcp.ts` (stdio; `createMcpServer()` dùng lại cho HTTP), `src/server.ts` (Hono: REST + `/mcp` Streamable HTTP, bearer token).

## Verifying your work
- Chạy build, test ở trên trước khi báo xong và dán output.
- Test đỏ thì sửa code, không sửa hay xóa test.
- Đổi gì ở store.ts thì smoke-test thêm `bun src/cli.ts brief context-hub`.

## Things agents get wrong
- Máy này không có `python` và `timeout`; dùng `bun`/`node`, chờ bằng `hcom listen N`.
- Hook chặn `curl`/`wget`; test HTTP bằng script bun dùng `fetch`.

## SDLC harness
Repo dùng ai-native-sdlc. Mỗi thay đổi nằm trong `sdlc/changes/<date>-<slug>/` (intent → spec → plan → review, trạng thái ở progress.md). Đọc progress.md của change trước khi làm tiếp. Bài học sự cố ở `sdlc/lessons/`.
