# Plan: Context hub dùng chung (from spec.md 2026-10-27)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Một MCP server duy nhất trả lời có nguồn về `his-server` cho BA và dev, nuôi bằng engine index tự viết chạy trên máy dev; toàn bộ chạy được trên máy local của anh Hai trước khi lên VPS.

**Architecture:** Ba phần, mỗi phần chạy và kiểm thử được một mình, theo thứ tự: (A) engine `ctxhub-index` đọc repo C# theo quy ước mã chức năng và xuất `index.json.gz`; (B) hub server (Bun + Hono + SQLite) nhận gói qua `/api/submit`, đổ vào SQLite, phục vụ MCP Streamable HTTP tại `/mcp` với tool đọc có `source`; (C) plugin Claude Code + Desktop Extension gói engine, hook và cầu nối. Kết thúc bằng chạy end-to-end trên `his-server` thật tại localhost.

**Tech Stack:** Bun 1.3, TypeScript, Hono 4, `@modelcontextprotocol/sdk` 1.32, `bun:sqlite` (FTS5), `web-tree-sitter` 0.27 + `tree-sitter-wasms` 0.1.13 (file `out/tree-sitter-c_sharp.wasm`), `unpdf` 1.9, `mammoth` 1.13, `mcp-remote` 0.15. Test bằng `bun test`.

**Spec:** `sdlc/changes/2026-10-27-shared-context-hub/spec.md`

## Global Constraints

- Server chỉ lưu index, không lưu source code nguyên bản. (R5)
- Không dùng GitNexus. (R6)
- Index một lần toàn bộ `his-server` (690 file C#) phải xong dưới 60 giây trên máy dev, index lại sau một commit dưới 10 giây, gói nộp dưới 20MB. (R11)
- Server trả về dữ liệu kèm nguồn, không trả về câu trả lời đã viết sẵn. Mỗi mẩu dữ liệu có một `source` trỏ được: id gói, đường dẫn file, dòng, commit. (R12)
- Tool không tìm thấy: trả về cấu trúc rỗng có trường `reason`, để agent phân biệt "không có" với "lỗi". (spec, Xử lý lỗi)
- Gói nộp bị từ chối nếu chứa secret hoặc nội dung từ file bị loại trừ; kiểm tra ở cả phía máy người nộp và phía server. (R10)
- Mức giữ source `symbol`: giữ thân phương thức của handler, service và controller; không giữ nguyên file. (spec)
- Bản đầu chạy và kiểm thử trên macOS. Toàn bộ phải chạy được trên máy local trước, rồi mới lên VPS. (spec)
- Mọi văn bản hướng dẫn cho agent (`instructions`, mô tả tool, skill) viết tiếng Việt. (R16)
- Test chạy trên dữ liệu cố định trong `tests/fixtures/`, không bao giờ chạy trên `his-server` thật trừ Task 16.

## Review Focus

- File C# có cú pháp lỗi hoặc quá lớn → engine bỏ qua file đó, ghi vào `warnings`, index vẫn xuất ra (Task 2, Task 7).
- Hai gói cùng repo-nhánh mà không bên nào là tổ tiên của bên kia → gói mới thay thế, cờ `divergent` hiện trong `hub_projects` (Task 9).
- Tìm kiếm có dấu tiếng Việt và mã chức năng viết thường (`m02f00720`) → vẫn ra kết quả (Task 11).
- Token đúng nhưng vai `ba` gọi `hub_submit` → 403 có lý do, không tạo gói (Task 12).
- Tài liệu PDF quét ảnh không có lớp chữ → nộp được nhưng `chunks` rỗng, phản hồi nói rõ `reason: "no_text"` (Task 10).

## Files that change

| File | Một việc | Ghi chú |
|------|----------|---------|
| `engine/types.ts` | Khai báo kiểu `IndexJson` và mọi bảng con | nguồn sự thật cho engine và server |
| `engine/config.ts` | Đọc và kiểm tra `ctxhub.json` trong repo | mặc định cho quy ước `his-server` |
| `engine/walk.ts` | Liệt kê file cần index, loại trừ theo config | |
| `engine/features.ts` | Trích mã chức năng và phân hệ từ đường dẫn, tên, nội dung | regex dùng chung |
| `engine/csharp.ts` | Parse C# bằng tree-sitter, trả về symbol và lời gọi thô | chỉ nơi duy nhất chạm tree-sitter |
| `engine/extract/endpoints.ts` | Controller → endpoint + command/query được Send | |
| `engine/extract/handlers.ts` | `*Commands.cs` / `*Queries.cs` → handler | |
| `engine/extract/services.ts` | `Service/<PH>/*.cs` → service + phụ thuộc constructor | |
| `engine/extract/entities.ts` | Entity EF → bảng, thuộc tính | |
| `engine/extract/sql.ts` | `Migrations/*.sql` → migration | |
| `engine/extract/misc.ts` | reports (`.repx`), tests | |
| `engine/calls.ts` | Phân giải lời gọi theo tên → bảng `calls` | |
| `engine/git.ts` | commit, tổ tiên, nhánh, khoá Jira | gọi `git` qua `Bun.spawn` |
| `engine/docs.ts` | markdown trong `docs/` → chunks; wiki catalog → tên chức năng | |
| `engine/secrets.ts` | Quét secret trên văn bản | dùng chung với server |
| `engine/cache.ts` | Cache parse theo hash nội dung file | `.ctxhub/cache/` |
| `engine/build.ts` | Ghép mọi extractor thành `IndexJson` | |
| `engine/cli.ts` | `ctxhub-index run | submit | setup` | |
| `src/db.ts` | Mở SQLite, tạo schema, migration | |
| `src/auth.ts` | Token, vai, băm, middleware Hono | |
| `src/admin.ts` | CLI `hub-admin user add/revoke/list`, `project add` | |
| `src/ingest.ts` | Nhận gói: kiểm tra, thứ tự tổ tiên, đổ `IndexJson` vào bảng | |
| `src/documents.ts` | PDF/DOCX/MD/TXT → chunks | |
| `src/queries.ts` | Mọi truy vấn đọc trả về dữ liệu kèm `source` | tool MCP chỉ gọi file này |
| `src/mcp.ts` | Định nghĩa tool MCP, `instructions`, nhật ký gọi tool | viết lại |
| `src/server.ts` | Hono: `/api/submit`, `/mcp`, `/health` | viết lại |
| `src/secrets.ts` | re-export `engine/secrets.ts` | |
| `plugin/.claude-plugin/plugin.json`, `plugin/.mcp.json` | Khai báo plugin và MCP server | |
| `plugin/skills/index/SKILL.md`, `plugin/skills/ask/SKILL.md` | Skill cho dev | |
| `plugin/hooks/hooks.json`, `plugin/hooks/stop.ts` | Hook Stop | |
| `plugin/bin/post-commit` | Hook git do `setup` cài | |
| `plugin/templates/summary.md` | Mẫu tóm tắt | |
| `desktop/manifest.json` | Desktop Extension `.mcpb` bọc `mcp-remote` | |
| `tests/fixtures/mini-his/` | Repo C# giả lập 2 chức năng, có `.git` tạo lúc test | dùng cho mọi test engine |
| `tests/*.test.ts` | Test theo từng task | |
| Xoá: `src/store.ts`, `src/sync.ts`, `src/templates.ts`, `src/cli.ts`, `src/store.test.ts`, `hub/` | v0.1 bị thay thế | Task 13 |
| `README.md`, `AGENTS.md`, `HUB-PROTOCOL.md`, `package.json`, `Dockerfile`, `docker-compose.yml` | Cập nhật theo kiến trúc mới | Task 13, 16 |

## Order of work

### Task 1: Kiểu dữ liệu, config và fixture

**Files:**
- Create: `engine/types.ts`, `engine/config.ts`, `engine/walk.ts`, `engine/features.ts`
- Create: `tests/fixtures/mini-his/` (cấu trúc tối thiểu: `HIS.API/Controllers/M02/M02F00720Controller.cs`, `HIS.Server/Features/Command/M02/M02F00720Commands.cs`, `HIS.Server/Service/M02/M02F00720Service.cs`, `HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs`, `Migrations/20260617_M02_AddFrequencyToPrescription.sql`, `REPORT/R04R90001.repx` (rỗng), `HIS.Tests/M02/PrescriptionTests.cs`, `docs/wiki/02-function-and-code-reference-catalog.md` với một dòng bảng cho `M02F00720` tên "Chỉ định thuốc, dịch truyền, y lệnh", `docs/specs/M02F00720-spec.md`, `.env` chứa `DB_PASSWORD=abc`, một controller thứ hai `IAM/IAMF40030Controller.cs`)
- Test: `tests/engine-config.test.ts`

**Interfaces:**
- Produces: `IndexJson` với các trường `engine_version: string`, `repo: string`, `branch: string`, `commit: string`, `ancestors: string[]` (tối đa 50), `indexed_at: string`, `conventions: string`, `features: Feature[]`, `endpoints: Endpoint[]`, `handlers: Handler[]`, `services: Service[]`, `entities: Entity[]`, `migrations: Migration[]`, `reports: Report[]`, `tests: TestFile[]`, `symbols: Symbol[]`, `calls: Call[]`, `commits: Commit[]`, `docs: DocChunk[]`, `warnings: Warning[]`.
- Produces: `Loc = { file: string; line: number; end_line?: number }` dùng trong mọi bảng; `Symbol = { id: string; kind: "class"|"interface"|"method"|"ctor"; name: string; container?: string; signature: string; body?: string; attributes: string[]; attr_args?: Record<string, string>; feature?: string; module?: string; loc: Loc }`; `Call = { from: string; to: string; resolution: "by-name" }` (`from`/`to` là `Symbol.id` dạng `<file>#<container>.<name>`); `Feature = { code: string; module: string; name?: string; files: string[] }`; `Endpoint = { verb: string; route: string; controller: string; method: string; sends?: string; feature: string; loc: Loc }`; `Handler = { request: string; handler: string; kind: "command"|"query"; feature: string; loc: Loc; body?: string }`; `Service = { interface?: string; class: string; deps: string[]; methods: string[]; module: string; feature?: string; loc: Loc }`; `Entity = { table: string; module: string; props: { name: string; type: string }[]; loc: Loc }`; `Migration = { date: string; feature?: string; module?: string; name: string; statements: string[]; loc: Loc }`; `Report = { code: string; file: string }`; `TestFile = { file: string; module: string; feature?: string }`; `Commit = { hash: string; date: string; author: string; message: string; features: string[]; jira: string[]; files: string[] }`; `DocChunk = { file: string; heading: string; text: string; features: string[]; loc: Loc }`; `Warning = { file: string; reason: string }`.
- Produces: `loadConfig(repoRoot: string) -> CtxhubConfig` với `CtxhubConfig = { project: string; repo: string; conventions: "his-server"; default_branch: string; feature_regex: string; exclude: string[]; server_url?: string }`; mặc định khi không có file: `feature_regex = "\\b([A-Z]{2,3}[0-9]?)F([0-9]{5})\\b"`, `exclude = [".env*", "*.pem", "*.key", "appsettings.*.json", "Deploy/Data/**", "bin/**", "obj/**", ".gitnexus/**", ".git/**", "node_modules/**"]`, `default_branch = "main"`.
- Produces: `walk(repoRoot: string, cfg: CtxhubConfig) -> Promise<string[]>` (đường dẫn tương đối, posix, chỉ `.cs`, `.sql`, `.md`, `.repx`, đã loại trừ).
- Produces: `extractFeatureCodes(text: string, cfg: CtxhubConfig) -> string[]` (duy nhất, giữ thứ tự xuất hiện, viết hoa), `moduleOf(code: string) -> string` (`M02F00720` → `M02`), `featureOfPath(path: string, cfg) -> { feature?: string; module?: string }` (ưu tiên mã trong tên file, rồi thư mục phân hệ `Controllers/M02/` → `M02`).

- [x] **Step 1: Viết test thất bại** `tests/engine-config.test.ts`: `loadConfig` không có file trả mặc định đúng; `walk` trên fixture không trả `.env`, có trả 2 controller; `extractFeatureCodes("fix(M02F30000): ... m02f00720")` → `["M02F30000"]` (viết thường không khớp vì regex phân biệt hoa thường; `hub_search` phía server mới chuẩn hoá); `featureOfPath("HIS.API/Controllers/M02/M02F00720Controller.cs")` → `{feature:"M02F00720", module:"M02"}`; `featureOfPath("HIS.Server/Service/M02/AdmissionWarningService.cs")` → `{module:"M02"}`.
- [x] **Step 2: Chạy test, thấy thất bại.** Run: `bun test tests/engine-config.test.ts` Expected: FAIL, module not found.
- [x] **Step 3: Tạo fixture và viết 4 file engine theo Interfaces.**
- [x] **Step 4: Chạy test, thấy pass.** Run: `bun test tests/engine-config.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine tests && git commit -m "feat(engine): types, config, walk, feature codes"`.

### Task 2: Parse C# bằng tree-sitter

**Files:**
- Create: `engine/csharp.ts`
- Modify: `package.json` (thêm `web-tree-sitter@0.27.1`, `tree-sitter-wasms@0.1.13`)
- Test: `tests/engine-csharp.test.ts`

**Interfaces:**
- Consumes: `Symbol`, `Loc`, `Warning` từ Task 1.
- Produces: `initParser() -> Promise<void>` (nạp `node_modules/tree-sitter-wasms/out/tree-sitter-c_sharp.wasm` một lần); `parseCSharp(file: string, source: string) -> { symbols: Symbol[]; rawCalls: { from: string; callee: string; loc: Loc }[]; warning?: Warning }`. `Symbol.id` = `<file>#<Container>.<Name>` (class không container: `<file>#<Name>`). `signature` = một dòng khai báo (modifiers, kiểu trả về, tên, tham số). `body` = văn bản thân phương thức, chỉ với `kind: "method"|"ctor"`. `attributes` = tên attribute không có `[]` và đối số, ví dụ `HttpGet("X")` → `HttpGet`; đối số chuỗi đầu tiên của mỗi attribute giữ ở `attr_args` (khai báo ở Task 1), ví dụ `attr_args.HttpGet === "X"`. `rawCalls.callee` = tên phương thức sau dấu chấm cuối (`_mediator.Send(` → `Send`; `new M02F00720Commands.CUPrescription(` → `M02F00720Commands.CUPrescription`).
- Produces: file quá 512KB hoặc parser báo `hasError` ở root → trả `symbols: []` và `warning: { file, reason: "parse_error" | "too_large" }`.

- [x] **Step 1: Viết test thất bại** trên `M02F00720Controller.cs` của fixture: có symbol `class M02F00720Controller` với attributes chứa `Route` và `attr_args.Route === "api/[controller]"`; có method `CUPrescription` với `attributes` chứa `HttpPost`, `body` chứa `_mediator.Send`; `rawCalls` có phần tử `callee: "M02F00720Commands.CUPrescription"`. Test thứ hai: chuỗi `"class {"` → `warning.reason === "parse_error"`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-csharp.test.ts` Expected: FAIL.
- [x] **Step 3: Cài hai gói, viết `engine/csharp.ts`.** Duyệt cây bằng `TreeCursor`, không dùng query S-expression, để giữ tốc độ.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-csharp.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine/csharp.ts package.json bun.lock tests && git commit -m "feat(engine): C# parser via tree-sitter"`.

### Task 3: Extractor theo quy ước his-server

**Files:**
- Create: `engine/extract/endpoints.ts`, `engine/extract/handlers.ts`, `engine/extract/services.ts`, `engine/extract/entities.ts`, `engine/extract/sql.ts`, `engine/extract/misc.ts`
- Test: `tests/engine-extract.test.ts`

**Interfaces:**
- Consumes: `parseCSharp` (Task 2), `featureOfPath`, `extractFeatureCodes` (Task 1).
- Produces: `extractEndpoints(file, symbols, rawCalls, cfg) -> Endpoint[]` (chỉ file khớp `Controllers/`; `route` = `attr_args.Route` của class ghép với đối số `Http*` của method, `[controller]` thay bằng tên class bỏ hậu tố `Controller`; `sends` = callee đầu tiên bắt đầu bằng `<Mã>Commands.` hoặc `<Mã>Queries.` trong thân method).
- Produces: `extractHandlers(file, symbols, cfg) -> Handler[]` (file khớp `Features/Command/` → `kind: "command"`, `Features/Query/` → `"query"`; mỗi class lồng trong `<Mã>Commands` là một `request`; `handler` = class có method `Handle`; `body` = thân `Handle`).
- Produces: `extractServices(file, symbols, cfg) -> Service[]` (file khớp `Service/<PH>/`; `deps` = kiểu tham số constructor; `methods` = tên method public).
- Produces: `extractEntities(file, symbols, cfg) -> Entity[]` (file khớp `EntityFramework/Entity/`; `table` = tên class; `props` = thuộc tính public `{ name, type }`).
- Produces: `extractMigration(file, sql, cfg) -> Migration` (`date` = 8 số đầu tên file, `name` = phần còn lại, `statements` = các dòng bắt đầu bằng `CREATE|ALTER|DROP|INSERT|UPDATE` không phân biệt hoa thường, cắt 200 ký tự).
- Produces: `extractReport(file) -> Report` (`code` = tên file bỏ đuôi), `extractTest(file, cfg) -> TestFile`.

- [x] **Step 1: Viết test thất bại** trên fixture: endpoint `POST api/M02F00720/CUPrescription` có `sends: "M02F00720Commands.CUPrescription"`, `feature: "M02F00720"`; handler `request: "CUPrescription"`, `kind: "command"`, `body` không rỗng; service `class: "M02F00720Service"` có `deps` chứa `HIS_DBContext`; entity `table: "M02_Prescription"` có prop `Frequency`; migration `date: "20260617"`, `module: "M02"`, `statements[0]` bắt đầu `ALTER TABLE`; report `code: "R04R90001"`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-extract.test.ts` Expected: FAIL.
- [x] **Step 3: Viết 6 extractor.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-extract.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine/extract tests && git commit -m "feat(engine): his-server convention extractors"`.

### Task 4: Phân giải lời gọi theo tên

**Files:**
- Create: `engine/calls.ts`
- Test: `tests/engine-calls.test.ts`

**Interfaces:**
- Consumes: `Symbol`, `Call`, `rawCalls` (Task 2).
- Produces: `resolveCalls(symbols: Symbol[], rawCalls: {from: string; callee: string}[]) -> Call[]`. Quy tắc: `callee` dạng `A.B` khớp symbol method tên `B` có container `A` hoặc container là class hiện thực interface `IA` (bỏ chữ `I` đầu); `callee` dạng `B` khớp mọi method tên `B` trong cùng file trước, nếu không có thì mọi method tên `B` trong repo (tối đa 5 ứng viên, hơn thì bỏ và không tạo cạnh). Loại trùng. Luôn `resolution: "by-name"`.

- [x] **Step 1: Viết test thất bại**: từ fixture, có cạnh `from` = id của method `M02F00720Controller.CUPrescription`, `to` = id của symbol `M02F00720Commands.CUPrescription` (request record, không phải handler); callee `Send` không tạo cạnh vì không có symbol tên `Send` trong repo; callee `Validate` xuất hiện ở 6 file khác nhau → không tạo cạnh; callee `IM02F00720Service.Save` khớp method `Save` của class `M02F00720Service`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-calls.test.ts` Expected: FAIL.
- [x] **Step 3: Viết `engine/calls.ts`.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-calls.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine/calls.ts tests && git commit -m "feat(engine): by-name call resolution"`.

### Task 5: Git: commit, tổ tiên, nhánh

**Files:**
- Create: `engine/git.ts`
- Test: `tests/engine-git.test.ts` (tạo repo git tạm trong `tmpdir`, copy fixture, 3 commit với message `feat(M02F00720): a`, `fix(PROJ-2498): b`, `chore: c`, nhánh `fix/PROJ-2498-x`)

**Interfaces:**
- Produces: `gitInfo(repoRoot: string, cfg: CtxhubConfig) -> Promise<{ repo: string; branch: string; commit: string; ancestors: string[]; commits: Commit[] }>`. `repo` = tên thư mục cuối của `remote.origin.url` bỏ `.git`, không có remote thì tên thư mục. `ancestors` = `git rev-list --max-count=50 HEAD~1` (rỗng nếu chỉ 1 commit). `commits` = `git log -200 --name-only --format=...`; `features` từ `extractFeatureCodes(message + branch)`; `jira` = khớp `\b[A-Z]{2,10}-[0-9]+\b` trong message và tên nhánh.
- Produces: `changedFilesSince(repoRoot, fromCommit: string) -> Promise<string[]>` (`git diff --name-only fromCommit HEAD`).

- [x] **Step 1: Viết test thất bại**: `branch === "fix/PROJ-2498-x"`, `ancestors.length === 2`, `commits[1].jira` = `["PROJ-2498"]`, `commits[2].features` = `["M02F00720"]`, `changedFilesSince(first)` chứa file đổi ở commit 2 và 3.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-git.test.ts` Expected: FAIL.
- [x] **Step 3: Viết `engine/git.ts`** dùng `Bun.spawn(["git", ...], { cwd })`.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-git.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine/git.ts tests && git commit -m "feat(engine): git metadata and ancestry"`.

### Task 6: Tài liệu trong repo và danh mục tên chức năng

**Files:**
- Create: `engine/docs.ts`
- Test: `tests/engine-docs.test.ts`

**Interfaces:**
- Consumes: `extractFeatureCodes` (Task 1).
- Produces: `chunkMarkdown(file: string, text: string, cfg) -> DocChunk[]` (cắt theo tiêu đề `#`..`###`; đoạn quá 800 từ cắt tiếp theo đoạn văn; `features` = mã trong đoạn; `heading` = tiêu đề gần nhất hoặc `""`).
- Produces: `featureNamesFromCatalog(text: string, cfg) -> Record<string, string>` (bảng markdown: cột 1 chứa mã dạng `**M02F00720**`, cột 2 là tên; bỏ qua dòng không khớp).
- Produces: `firstSummaryComment(symbols: Symbol[]) -> string | undefined` (nội dung `/// <summary>` ngay trước class controller, dùng làm tên dự phòng).

- [x] **Step 1: Viết test thất bại**: catalog fixture → `{ M02F00720: "Chỉ định thuốc, dịch truyền, y lệnh" }`; `chunkMarkdown` trên `docs/specs/M02F00720-spec.md` cho ít nhất 2 chunk, chunk đầu có `features` chứa `M02F00720`; một văn bản 2000 từ không tiêu đề → ≥ 3 chunk.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-docs.test.ts` Expected: FAIL.
- [x] **Step 3: Viết `engine/docs.ts`.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-docs.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine/docs.ts tests && git commit -m "feat(engine): docs chunks and feature catalog"`.

### Task 7: Ghép index, cache tăng dần, quét secret, CLI `ctxhub-index run`

**Files:**
- Create: `engine/secrets.ts`, `engine/cache.ts`, `engine/build.ts`, `engine/cli.ts`
- Modify: `package.json` (bin `ctxhub-index: ./engine/cli.ts`, script `index`)
- Test: `tests/engine-secrets.test.ts`, `tests/engine-build.test.ts`

**Interfaces:**
- Consumes: mọi thứ từ Task 1 đến 6.
- Produces: `scanSecrets(text: string) -> { line: number; rule: string }[]` với các rule tên cố định: `aws_key` (`AKIA[0-9A-Z]{16}`), `private_key` (`-----BEGIN [A-Z ]*PRIVATE KEY-----`), `password_assign` (`(password|passwd|pwd|secret|token|api[_-]?key)\s*[=:]\s*["']?[^\s"']{8,}` không phân biệt hoa thường), `connection_string` (`(Server|Data Source|Host)=.*;.*(Password|Pwd)=`), `bearer` (`Bearer [A-Za-z0-9\-_\.]{20,}`). Bỏ qua dòng chứa `example`, `placeholder`, `xxx`.
- Produces: `buildIndex(repoRoot: string, opts: { full?: boolean }) -> Promise<{ index: IndexJson; stats: { files: number; parsed: number; cached: number; ms: number } }>`. Cache: `.ctxhub/cache/<sha1-of-content>.json` giữ kết quả `parseCSharp`; `full: true` bỏ cache. `features[]` = hợp của mã thấy ở mọi bảng; `name` từ catalog, dự phòng `firstSummaryComment`. `engine_version` = `version` trong `package.json`. Trước khi trả: chạy `scanSecrets` trên mọi `body`, `statements`, `docs[].text`; có hit → ném `SecretFoundError` với danh sách `{ file, line, rule }`.
- Produces: CLI `ctxhub-index run [--full] [--out <path>]`: ghi `.ctxhub/index.json.gz` (gzip của JSON) và `.ctxhub/index.meta.json` (`{ commit, branch, size_bytes, ms, warnings: number }`); in một dòng `indexed <files> files in <ms>ms, <size>KB, <warnings> warnings`; thoát 2 khi `SecretFoundError`, in từng hit.

- [x] **Step 1: Viết test thất bại** `engine-secrets`: 5 rule mỗi rule một mẫu khớp và một mẫu `example` không khớp. `engine-build`: trên repo git tạm từ fixture (bỏ `.env` khỏi walk nên không có secret) → `index.features` có `M02F00720` với `name` đúng, `endpoints.length ≥ 1`, `commits.length ≥ 1`, `ancestors` đúng, `warnings` rỗng; chạy lần 2 `stats.cached === stats.files parsed lần 1`; thêm file có `password = "supersecret123"` vào thân method → `buildIndex` ném `SecretFoundError`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-secrets.test.ts tests/engine-build.test.ts` Expected: FAIL.
- [x] **Step 3: Viết 4 file.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/engine-*.test.ts` Expected: PASS, tất cả test engine.
- [x] **Step 5: Đo trên his-server thật (chỉ đo, không nộp).** Run: `cd /Users/nguyenhoanghai1502/MedViet/Backend/his-server && bun /Users/nguyenhoanghai1502/Workspace/context_hub/engine/cli.ts run --full && bun .../engine/cli.ts run` Expected: dòng tổng kết lần 1 `< 60000ms`, lần 2 `< 10000ms`, size `< 20480KB`. Ghi 3 số vào progress.md. Nếu vượt, tối ưu trước khi commit (không nâng ngưỡng).
- [x] **Step 6: Commit.** Run: `git add engine package.json tests && git commit -m "feat(engine): build, cache, secret scan, CLI"`.

### Task 8: SQLite, tài khoản và `hub-admin`

**Files:**
- Create: `src/db.ts`, `src/auth.ts`, `src/admin.ts`
- Test: `tests/server-auth.test.ts`

**Interfaces:**
- Produces: `openDb(path: string) -> Database` tạo schema nếu chưa có. Bảng: `users(id, name UNIQUE, role CHECK IN ('ba','dev','admin'), token_hash UNIQUE, created_at, revoked_at)`, `projects(id, slug UNIQUE, name, default_branch)`, `submissions(id, project_id, kind, submitter_id, created_at, repo, branch, commit, ancestors_json, engine_version, summary, payload_path, payload_pruned INTEGER DEFAULT 0, divergent INTEGER DEFAULT 0, meta_json)`, `repo_state(project_id, repo, branch, submission_id, commit, ancestors_json, updated_at, PRIMARY KEY(project_id, repo, branch))`, các bảng dữ liệu index `features, endpoints, handlers, services, entities, migrations, reports, tests, symbols, calls, commits` mỗi bảng có `repo_state_key` (= `project_id|repo|branch`) và cột theo `IndexJson`, `chunks(id, submission_id, project_id, file, heading, text, features_json, line)`, `tool_log(id, user_id, tool, args_json, result_count, created_at)`, FTS5 `chunks_fts(text, heading)`, `features_fts(code, name)`, `symbols_fts(name, signature, body)`, `commits_fts(message)`.
- Produces: `createUser(db, name, role) -> { token: string }` (token `ch_` + 32 ký tự `[A-Za-z0-9]`, lưu SHA-256 hex), `revokeUser(db, name)`, `authenticate(db, bearer: string) -> { id; name; role } | null` (null khi revoked), `requireRole(user, ...roles)` ném `HttpError(403, "role <r> không được phép")`.
- Produces: CLI `hub-admin user add <name> --role ba|dev|admin` (in token một lần), `user revoke <name>`, `user list`, `project add <slug> <name> --default-branch <b>`; đường dẫn DB từ `CTXHUB_DATA` (mặc định `./data`), file `hub.sqlite`.

- [x] **Step 1: Viết test thất bại**: tạo user `linh` vai `ba` → token bắt đầu `ch_`, dài 35; `authenticate` với token đúng → vai `ba`; sai → null; sau `revokeUser` → null; `requireRole(ba, "dev")` ném 403.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-auth.test.ts` Expected: FAIL.
- [x] **Step 3: Viết 3 file.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test tests/server-auth.test.ts` Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src/db.ts src/auth.ts src/admin.ts tests && git commit -m "feat(server): sqlite schema, users, hub-admin"`.

### Task 9: Nhận gói `code-index` và thứ tự tổ tiên

**Files:**
- Create: `src/ingest.ts`, `src/secrets.ts`
- Test: `tests/server-ingest.test.ts`

**Interfaces:**
- Consumes: `openDb` (Task 8), `IndexJson`, `scanSecrets` (Task 7).
- Produces: `ingestCodeIndex(db, dataDir, { user, project, indexGz: Uint8Array, summary: string }) -> { id: number; status: "replaced" | "stale" | "divergent"; warnings: string[] }`. Quy tắc: engine major phải bằng server major (`SERVER_VERSION` từ `package.json`), lệch → `HttpError(422, "engine_version_mismatch")`; `scanSecrets` trên summary và mọi `body`/`statements`/`docs.text` → hit → `HttpError(422, "secret_found")`; so với `repo_state`: không có → `replaced`; `state.commit ∈ index.ancestors` → `replaced`; `index.commit ∈ state.ancestors` → `stale` (lưu `submissions`, không đổi dữ liệu, trả 409 ở tầng HTTP); còn lại → `replaced` + `divergent = 1`. `replaced` chạy trong một transaction: xoá mọi dòng `repo_state_key` cũ, chèn dữ liệu mới, cập nhật FTS, ghi `summary` và `docs` vào `chunks`. Lưu `index.json.gz` và `summary.md` vào `dataDir/submissions/<id>/`. Sau khi chèn, xoá `payload_path` của gói `code-index` thứ 21 trở đi cùng repo-nhánh, đặt `payload_pruned = 1`.

- [ ] **Step 1: Viết test thất bại**: index A (commit a1, ancestors []) → `replaced`; index B (commit b1, ancestors [a1]) → `replaced`, bảng `endpoints` chỉ còn dữ liệu B; nộp lại A → `stale`, bảng không đổi; index C (commit c1, ancestors [a1]) → `replaced` và `divergent`; index có `body` chứa `password = "supersecret123"` → ném 422 `secret_found`; `engine_version: "9.0.0"` → 422 `engine_version_mismatch`; nộp 21 gói → gói đầu `payload_pruned = 1` và file không còn.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-ingest.test.ts` Expected: FAIL.
- [ ] **Step 3: Viết `src/ingest.ts`**, `src/secrets.ts` re-export.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/server-ingest.test.ts` Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src/ingest.ts src/secrets.ts tests && git commit -m "feat(server): ingest code-index with ancestry rules"`.

### Task 10: Nhận tài liệu và session-note

**Files:**
- Create: `src/documents.ts`
- Modify: `src/ingest.ts` (thêm `ingestDocument`, `ingestSessionNote`)
- Modify: `package.json` (thêm `unpdf@1.9.1`, `mammoth@1.13.0`)
- Test: `tests/server-documents.test.ts` (fixture: `tests/fixtures/docs/spec.md`, `spec.docx`, `spec.pdf` có chữ, `scan.pdf` không chữ; tạo docx/pdf bằng script một lần, commit file nhị phân)

**Interfaces:**
- Produces: `extractText(filename: string, bytes: Uint8Array) -> Promise<{ text: string; reason?: "no_text" | "unsupported" }>` (`.md`, `.txt` → utf8; `.pdf` → `unpdf`; `.docx` → `mammoth.extractRawText`; khác → `unsupported`; PDF có `text.trim().length < 20` → `no_text`).
- Produces: `ingestDocument(db, dataDir, { user, project, filename, bytes, note? }) -> { id; chunks: number; reason? }` (chunk bằng `chunkMarkdown` từ Task 6 với `file = filename`; secret → 422; `unsupported` → 422; `no_text` → lưu gói, 0 chunk, trả `reason`).
- Produces: `ingestSessionNote(db, dataDir, { user, project, repo, branch, commit, text }) -> { id }` (kind `session-note`, text thành 1 chunk, secret → 422).

- [ ] **Step 1: Viết test thất bại**: `.md` → ≥ 1 chunk; `.docx` → text chứa câu đã biết; `.pdf` có chữ → ≥ 1 chunk; `scan.pdf` → `chunks: 0`, `reason: "no_text"`; `.xlsx` → 422 `unsupported`; note chứa `AKIAABCDEFGHIJKLMNOP` → 422.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-documents.test.ts` Expected: FAIL.
- [ ] **Step 3: Cài 2 gói, viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/server-documents.test.ts` Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src package.json bun.lock tests && git commit -m "feat(server): ingest documents and session notes"`.

### Task 11: Truy vấn đọc có `source`

**Files:**
- Create: `src/queries.ts`
- Test: `tests/server-queries.test.ts` (nạp DB tạm bằng `ingestCodeIndex` từ index của fixture + 1 document + 1 note)

**Interfaces:**
- Consumes: Task 8, 9, 10.
- Produces: kiểu `Source = { submission_id: number; file: string; line?: number; end_line?: number; commit?: string; kind: "code"|"doc"|"note"|"commit" }` và `Empty = { items: []; reason: string }`.
- Produces (mọi hàm nhận `db` đầu tiên):
  - `listProjects() -> { slug; name; repos: { repo; branch; commit; submitted_at; submitter; divergent: boolean; warnings: number }[] }[]`
  - `listFeatures(project, { module?, query? }) -> { code; module; name?; counts: { endpoints; handlers; entities; docs } }[]`
  - `search(query, { project?, kinds?: ("doc"|"feature"|"symbol"|"commit"|"note")[], limit = 20 }) -> { kind; title; snippet; score; source: Source }[] | Empty`. Chuẩn hoá: mã chức năng viết thường → hoa; dấu tiếng Việt giữ nguyên, FTS5 dùng tokenizer `unicode61 remove_diacritics 2`; `query` đưa vào FTS dưới dạng mỗi từ một token có dấu `"` bao quanh nối bằng `OR`, xếp theo `bm25`, kết quả có mã chức năng trùng được +10 điểm.
  - `getFeature(project, code, branch?) -> { feature; endpoints; handlers; services; entities; migrations; tests; reports; docs; commits (20 mới nhất chạm mã); sources: Source[] } | Empty`
  - `getSymbol(project, name, branch?) -> { symbol; callers: Symbol[]; callees: Symbol[]; feature?; source } | Empty` (nhiều symbol cùng tên → trả `candidates: Symbol[]` và `reason: "ambiguous"`)
  - `impact(project, target, branch?, depth = 3) -> { target; levels: { depth; symbols; endpoints; features }[]; resolution: "by-name" } | Empty`
  - `timeline(project, { author?, feature?, since? }) -> { submissions: {...; summary; features}[]; commits: Commit[] }`
  - `getSource(src: Source) -> { text: string; meta }` (code: `body` hoặc `signature` của symbol tại `file:line`; doc/note: chunk; commit: message + files)
  - `logTool(user_id, tool, args, count)`.
  - `branch?` không truyền → `projects.default_branch`.

- [ ] **Step 1: Viết test thất bại**: `search("chỉ định thuốc")` ra chunk doc trước; `search("m02f00720")` ra feature `M02F00720`; `search("zzzz")` → `Empty` với `reason: "no_match"`; `getFeature("M02F00720")` có `endpoints.length ≥ 1`, `docs.length ≥ 1`, mọi phần tử có `source.submission_id`; `getSymbol("CUPrescription")` có `callers` chứa controller method; `impact("M02F00720Service")` có `levels[0].symbols.length ≥ 1` và `resolution === "by-name"`; `timeline({ author: "dev1" })` có 2 gói; `getFeature("X99F00000")` → `Empty` `reason: "feature_not_found"`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-queries.test.ts` Expected: FAIL.
- [ ] **Step 3: Viết `src/queries.ts`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/server-queries.test.ts` Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src/queries.ts tests && git commit -m "feat(server): read queries with sources"`.

### Task 12: MCP tools, `instructions`, HTTP server

**Files:**
- Modify: `src/mcp.ts` (viết lại toàn bộ), `src/server.ts` (viết lại toàn bộ)
- Test: `tests/server-http.test.ts` (khởi động `app.fetch` trong test, không mở cổng)

**Interfaces:**
- Consumes: Task 8 đến 11.
- Produces: `createMcpServer(db, dataDir, user) -> McpServer` với `instructions` (tiếng Việt, 8 dòng cố định: dẫn nguồn mọi khẳng định; không có thì nói "hub chưa có thông tin này"; nêu rõ index từ commit nào ngày nào; gọi `hub_features` trước khi đoán mã; với BA kết thúc bằng "Gợi ý task cho dev"; `resolution: by-name` nghĩa là "có thể", không "chắc chắn"; trả lời tiếng Việt, ngôn ngữ nghiệp vụ; tên file và hàm trong phần nguồn). Tool đọc: `hub_projects`, `hub_features`, `hub_search`, `hub_feature`, `hub_symbol`, `hub_impact`, `hub_timeline`, `hub_get` ánh xạ 1:1 sang Task 11, kết quả JSON. Tool ghi: `hub_submit_document(project, filename, content, encoding: "text"|"base64", note?)` mọi vai, giới hạn 10MB; `hub_submit(kind: "code-index"|"session-note", project, ...)` vai `dev`/`admin`, với `code-index` nhận `index_gz_base64` và `summary`, với `session-note` nhận `repo, branch, commit, text`. Mỗi lời gọi tool ghi `logTool`.
- Produces: Hono app: `GET /health`; `POST /api/submit` multipart (`kind`, `project`, `summary`, file `index` ≤ 50MB) vai `dev`/`admin`, trả `{ id, status }` với 409 khi `stale`; `ALL /mcp` stateless, mỗi request `authenticate` rồi `createMcpServer` cho user đó; 401 khi thiếu hoặc sai token; `HttpError` → JSON `{ error, reason }`.
- Env: `CTXHUB_DATA` (mặc định `./data`), `PORT` (mặc định 7777).

- [ ] **Step 1: Viết test thất bại**: không token → 401; token `ba` POST `/api/submit` → 403 `role ba không được phép`; token `dev` nộp index fixture → 200 `status: "replaced"`; nộp lại gói cũ → 409; MCP `initialize` qua `/mcp` với token `ba` → `instructions` chứa "hub chưa có thông tin này"; `tools/list` có đúng 10 tool; `tools/call hub_feature` → JSON có `endpoints`; `tools/call hub_submit` với token `ba` → lỗi 403 trong kết quả; `tools/call hub_submit_document` với token `ba` nội dung `.md` → `{ id, chunks ≥ 1 }`; bảng `tool_log` có đúng số dòng bằng số tool đã gọi.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-http.test.ts` Expected: FAIL.
- [ ] **Step 3: Viết lại `src/mcp.ts`, `src/server.ts`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/server-http.test.ts` Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): MCP tools, instructions, HTTP submit"`.

### Task 13: Gỡ v0.1 và cập nhật tài liệu repo

**Files:**
- Delete: `src/store.ts`, `src/sync.ts`, `src/templates.ts`, `src/cli.ts`, `src/store.test.ts`, `hub/`, `HUB-PROTOCOL.md`
- Modify: `package.json` (scripts `serve`, `admin`, `index`, `test`; bỏ `cli`, `mcp`), `README.md`, `AGENTS.md`, `Dockerfile`, `docker-compose.yml` (volume `./data:/data`, env `CTXHUB_DATA=/data`), `sdlc/config.json` (giữ nguyên lệnh)

**Interfaces:** không có.

- [ ] **Step 1: Xoá file v0.1, cập nhật package.json.**
- [ ] **Step 2: Chạy toàn bộ test và typecheck.** Run: `bun test && bunx tsc --noEmit` Expected: mọi test pass, không lỗi type, không còn import tới file đã xoá.
- [ ] **Step 3: Viết lại README.md** (kiến trúc mới, cài plugin, chạy server local, `hub-admin`, bảng tool), **AGENTS.md** (Commands, Architecture theo thư mục `engine/`, `src/`, `plugin/`; mục "Things agents get wrong" giữ 2 dòng cũ).
- [ ] **Step 4: Commit.** Run: `git add -A && git commit -m "chore: remove v0.1 markdown store, update docs"`.

### Task 14: Plugin Claude Code: skill `index`, skill `ask`, `setup`, hook Stop

**Files:**
- Create: `plugin/.claude-plugin/plugin.json` (`name: "medviet-context-hub"`, `version` = package.json), `plugin/.mcp.json` (`context-hub` → `type: "http"`, `url: "${CTXHUB_URL}/mcp"`, `headers.Authorization: "Bearer ${CTXHUB_TOKEN}"`), `plugin/skills/index/SKILL.md`, `plugin/skills/ask/SKILL.md`, `plugin/templates/summary.md`, `plugin/hooks/hooks.json`, `plugin/hooks/stop.ts`, `plugin/bin/post-commit`
- Modify: `engine/cli.ts` (thêm `submit [--summary <file>]` và `setup`)
- Test: `tests/plugin-hooks.test.ts`

**Interfaces:**
- Consumes: `buildIndex` (Task 7), `/api/submit` (Task 12).
- Produces: `ctxhub-index submit [--summary <path>]`: đọc `.ctxhub/index.json.gz` (chạy `run` nếu chưa có hoặc cũ hơn HEAD), POST tới `${server_url}/api/submit` với `Authorization: Bearer $CTXHUB_TOKEN`, `summary` = file nếu có, không thì `"<message commit HEAD>\n\nMã chức năng: <codes>"`; in `submitted #<id> (<status>)`; thoát 1 khi lỗi mạng, in lý do; 409 in `stale, bỏ qua` thoát 0.
- Produces: `ctxhub-index setup`: ghi `ctxhub.json` nếu chưa có (hỏi `project`, `server_url` qua tham số `--project --server`), chép `plugin/bin/post-commit` vào `.git/hooks/post-commit` (không ghi đè nếu đã có, in hướng dẫn), ghi `.ctxhub/` vào `.git/info/exclude`.
- Produces: `post-commit` (sh): `nohup ctxhub-index run && ctxhub-index submit >> .git/ctxhub.log 2>&1 &`; luôn thoát 0.
- Produces: `plugin/hooks/stop.ts` (hook `Stop`): đọc stdin JSON của Claude Code; nếu `cwd` có `ctxhub.json` và `git log <last_note_commit>..HEAD` không rỗng (`.ctxhub/last-note` lưu commit của note gần nhất) → in JSON `{ "decision": "block", "reason": "<hướng dẫn: viết session-note theo plugin/templates/summary.md rồi gọi hub_submit kind session-note, sau đó ghi commit HEAD vào .ctxhub/last-note>" }`; ngược lại thoát 0 không in gì. Chống lặp: nếu `.ctxhub/last-note` đã bằng HEAD thì không chặn.
- Produces: `summary.md` mẫu với 6 mục cố định: `Mã chức năng`, `Làm gì`, `Làm tới đâu`, `Còn gì`, `Theo đặc tả`, `Ticket`.
- Produces: `skills/index/SKILL.md`: 4 bước của spec (chạy engine, viết summary theo mẫu, quét secret là việc của engine, nộp); với tài liệu: gọi `hub_submit_document`. `skills/ask/SKILL.md`: thứ tự gọi tool (`hub_features` → `hub_search` → `hub_feature`/`hub_symbol`/`hub_impact` → `hub_get`), định dạng trả lời: Kết luận / Nguồn (mỗi ý một nguồn) / Gợi ý task cho dev.

- [ ] **Step 1: Viết test thất bại** `plugin-hooks`: `stop.ts` với cwd là repo tạm không có `ctxhub.json` → stdout rỗng, exit 0; có `ctxhub.json` và commit mới → stdout JSON `decision: "block"`; `.ctxhub/last-note` = HEAD → stdout rỗng. `setup` trên repo tạm → `.git/hooks/post-commit` tồn tại và thực thi được, chạy lần 2 không ghi đè. `submit` với server giả (`Bun.serve` trả 200 `{id:1,status:"replaced"}`) → in `submitted #1 (replaced)`; server trả 409 → exit 0 in `stale`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-hooks.test.ts` Expected: FAIL.
- [ ] **Step 3: Viết plugin và mở rộng CLI.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/plugin-hooks.test.ts` Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add plugin engine/cli.ts tests && git commit -m "feat(plugin): index/ask skills, setup, post-commit and Stop hooks"`.

### Task 15: Desktop Extension cho Claude Desktop

**Files:**
- Create: `desktop/manifest.json`, `desktop/README.md`, `desktop/build.sh`
- Test: kiểm tra thủ công (ghi vào progress.md)

**Interfaces:**
- Produces: `manifest.json` theo định dạng Desktop Extension (`manifest_version: "0.2"`, `name: "medviet-context-hub"`, `server.type: "node"`, `server.entry_point: "node_modules/mcp-remote/dist/proxy.js"`, `server.mcp_config.command: "node"`, `args: ["${__dirname}/node_modules/mcp-remote/dist/proxy.js", "${user_config.server_url}/mcp", "--header", "Authorization: Bearer ${user_config.token}"]`, `user_config.server_url` (string, mặc định `http://localhost:7777`), `user_config.token` (string, `sensitive: true`)).
- Produces: `build.sh`: `npm i mcp-remote@0.15.2 --prefix desktop && npx @anthropic-ai/mcpb pack desktop` → `medviet-context-hub.mcpb`.

- [ ] **Step 1: Viết manifest và build.sh.**
- [ ] **Step 2: Build.** Run: `sh desktop/build.sh` Expected: file `.mcpb` sinh ra, không lỗi.
- [ ] **Step 3: Cài thủ công vào Claude Desktop trên máy anh Hai** với server local đang chạy (Task 16 chuẩn bị), nhập token `ba`; trong Claude Desktop hỏi "dự án có những gì" → thấy tool `hub_projects` được gọi và trả dữ liệu. Ghi kết quả vào progress.md.
- [ ] **Step 4: Commit.** Run: `git add desktop && git commit -m "feat(desktop): Claude Desktop extension via mcp-remote"`.

### Task 16: Chạy end-to-end local trên his-server

**Files:**
- Create: `docs/local-run.md` (các bước lặp lại được)
- Modify: `progress.md` (kết quả đo)

**Interfaces:** không có.

- [ ] **Step 1: Khởi động server local.** Run: `CTXHUB_DATA=./data PORT=7777 bun src/server.ts` Expected: `listening on :7777`.
- [ ] **Step 2: Tạo dự án và tài khoản.** Run: `bun src/admin.ts project add his-server "HIS Server" --default-branch main && bun src/admin.ts user add hai --role admin && bun src/admin.ts user add dev1 --role dev && bun src/admin.ts user add linh --role ba` Expected: 3 token in ra.
- [ ] **Step 3: Setup và nộp index thật.** Run: `cd /Users/nguyenhoanghai1502/MedViet/Backend/his-server && CTXHUB_TOKEN=<dev1> bun .../engine/cli.ts setup --project his-server --server http://localhost:7777 && bun .../engine/cli.ts run --full && bun .../engine/cli.ts submit` Expected: `submitted #1 (replaced)`; thời gian và kích thước thoả R11.
- [ ] **Step 4: Nộp một đặc tả thật** (`docs/specs/M02F40010-LaborChart-Integration.md` của his-server) qua `hub_submit_document` bằng Claude Code với token `linh`. Expected: `chunks ≥ 1`.
- [ ] **Step 5: Năm câu hỏi chuẩn R15** qua Claude Code (plugin cài từ thư mục `plugin/`, token `linh`): "Tính năng chỉ định thuốc có cảnh báo tương tác chưa?", "Bug ký tablet ở M02F30000 có thể do đâu?", "Sửa M02F00720Service ảnh hưởng gì?", "dev1 đang làm tới đâu?", "Dự án có những gì?". Expected: mỗi câu trả lời có mục Nguồn với file, dòng, commit và kết thúc bằng Gợi ý task; không câu nào bịa mã chức năng không có trong `hub_features`. Chép 5 câu trả lời vào `docs/local-run.md`.
- [ ] **Step 6: Hook thật.** Trong his-server tạo một commit rỗng (`git commit --allow-empty -m "chore(M02F00720): test ctxhub hook"`), chờ `.git/ctxhub.log` → Expected: dòng `submitted #2 (replaced)` dưới 10 giây; `hub_timeline(author: dev1)` thấy 2 gói. Xoá commit thử bằng `git reset --hard HEAD~1`.
- [ ] **Step 7: Ghi kết quả đo vào progress.md và commit.** Run: `git add docs/local-run.md sdlc && git commit -m "docs: local end-to-end run on his-server"`.

## Risks

- **Parse C# thiếu cấu trúc** (record, primary constructor, expression-bodied member) → extractor trống cho một số file. Giới hạn: Task 2 ghi `warnings`; Task 7 Step 5 đo trên repo thật và kiểm `warnings` trước khi commit.
- **Chậm hơn R11** → Task 7 Step 5 không cho commit nếu vượt ngưỡng; cache theo hash giữ lần hai dưới 10 giây.
- **Phân giải theo tên sai** → mọi kết quả `impact`/`symbol` gắn `resolution: "by-name"`, `instructions` bắt agent nói "có thể".
- **Hook Stop chặn dừng gây khó chịu** → chỉ chặn khi có commit mới và `last-note` khác HEAD, nên tối đa một lần sau mỗi đợt commit.
- **Secret lọt qua regex** → hai lớp quét; `.env*`, `appsettings.*.json`, `Deploy/Data/**` loại ngay từ `walk`; mức `symbol` không giữ nguyên file.
- **Claude Desktop không nạp `.mcpb`** → Task 15 kiểm thủ công sớm; dự phòng ghi trong `desktop/README.md`: thêm MCP server thủ công vào `claude_desktop_config.json` với cùng lệnh `mcp-remote`.

## Proof

- R1, R2: `tests/server-auth.test.ts`, `tests/server-http.test.ts` (403 cho `ba` nộp code-index; `ba` nộp document được).
- R3: không có API sửa; chỉ `/api/submit` và hai tool ghi (Task 12); admin xoá qua `hub-admin` (Task 8).
- R4: không có code gọi GitLab/Lark/Drive/Jira; grep `gitlab|lark|drive|jira` trong `src/` và `engine/` trả 0 dòng code (kiểm ở Task 13 Step 2).
- R5: `IndexJson` không có trường nội dung file; test Task 7 kiểm `index` không chứa chuỗi `.env`; mức `symbol` ở Task 2.
- R6: không có dependency `gitnexus` trong `package.json` (Task 13).
- R7: Task 9, 10 (`code-index`, `document`, `session-note`).
- R8: `submissions` lưu đủ trường (Task 8); `hub_projects` hiện commit, thời điểm, người nộp (Task 11).
- R9: Task 14 (`post-commit`, hook Stop) và Task 16 Step 6.
- R10: `tests/engine-secrets.test.ts`, `tests/engine-build.test.ts` (ném `SecretFoundError`), `tests/server-ingest.test.ts` (422 `secret_found`).
- R11: Task 7 Step 5 và Task 16 Step 3, số đo ghi progress.md.
- R12: mọi hàm Task 11 trả `source`; test kiểm `source.submission_id` trên từng phần tử.
- R13: `Empty.reason` (Task 11), `instructions` (Task 12), Task 16 Step 5.
- R14, R16: `instructions` và skill `ask` (Task 12, 14); Task 16 Step 5.
- R15: Task 16 Step 5, năm câu hỏi chuẩn.
- R17: một server, một `/mcp` (Task 12); lên VPS là bước sau change này.
- R18: Task 14 (Claude Code), Task 15 (Claude Desktop).
- R19: Task 7 Step 5, Task 16.
- R20: mọi dữ liệu dưới `CTXHUB_DATA` (Task 8, 9, 10); `docker-compose.yml` mount `./data` (Task 13).

---
