# Plan: Agent tự nhớ repo qua context hub (from spec.md 2026-11-16)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Mở phiên Claude Code ở một repo MedViet đã làm trước đây, agent tự nhận trạng thái repo, ghi chú cũ và context liên quan từ hub, không phải quét lại repo.

**Architecture:** Ba lớp trên nền nhánh `change/shared-context-hub`. (A) Server thêm bảng repo đã ghi danh, `work-note`, danh sách file, và các endpoint REST đọc dùng chung truy vấn với 3 tool MCP mới. (B) Engine thêm quy ước `generic` cho repo không phải C#. (C) Plugin thêm một lõi hook không phụ thuộc agent (đầu phiên, prompt, đọc/sửa file, dừng lượt, cuối phiên) chỉ nói chuyện với hub qua HTTP; nhật ký phiên và ghi chú chưa nộp nằm trong `.ctxhub/` của repo.

**Tech Stack:** Bun 1.3, TypeScript, Hono 4, `@modelcontextprotocol/sdk`, `bun:sqlite` (FTS5 `unicode61` và `trigram`), `tar` của hệ điều hành cho file sao lưu. Không thêm package npm nào. Test bằng `bun test`.

**Spec:** `sdlc/changes/2026-11-16-agent-memory-hub/spec.md`

## Global Constraints

- Nhánh làm việc tách từ đầu nhánh `change/shared-context-hub` sau khi anh Hai xử lý xong 5 nit và bước finish của change đó. Mọi đường dẫn trong plan tính theo cây thư mục của nhánh đó.
- Các yêu cầu R1–R20 của change `2026-10-27-shared-context-hub` vẫn giữ. Test hiện có (222 test) phải tiếp tục pass; chỉ có ba khẳng định cũ được đổi vì spec mới đổi hành vi: danh sách 10 tool trong `tests/server-http.test.ts` và `toHaveLength(10)` trong `tests/desktop-bridge.test.ts` (R18 thêm 3 tool, sửa ở Task 7), và dạng của `plugin/.mcp.json` trong `tests/plugin-hooks.test.ts` (R21, sửa ở Task 14). Không sửa hay xoá khẳng định nào khác.
- Mọi hook: lỗi nào cũng thoát mã 0, không in gì, không chặn phiên. Khi hub không chạy hoặc trả lỗi, hook thoát im lặng trong tối đa 2 giây. (R17)
- Hook và tool chỉ nói chuyện với hub qua HTTP, không đọc thẳng file db. (R20)
- Giới hạn dung lượng tính bằng byte UTF-8: 4.096 byte đầu phiên, 2.048 byte mỗi prompt, 1.024 byte mỗi file. Cắt theo từng mục, không cắt giữa một mục. (R13–R15)
- Một mục đã đưa vào phiên thì không đưa lại trong phiên đó. Không khớp rõ thì không đưa gì, không in gì. (R14)
- Dòng chứa mật khẩu, khoá API, chuỗi kết nối bị che; không nhận nội dung từ `.env`, chứng chỉ, dữ liệu mẫu bệnh nhân; ghi chú không trích nguyên văn hội thoại. Kiểm tra ở cả máy người nộp và server. (R10)
- Không phân tích cú pháp ngôn ngữ nào ngoài C#. Không vector DB, không Postgres, không Rust.
- Code trong `plugin/` không import package npm và không import tương đối ra ngoài `plugin/`; cần engine thì nạp động qua `install_dir` trong cấu hình.
- Mọi văn bản đưa cho agent (context, `instructions`, mô tả tool, skill, lý do chặn) viết tiếng Việt.
- Test chạy trên hub tạm và repo tạm trong thư mục tạm; đặt `CTXHUB_CONFIG_DIR` và `CTXHUB_WORKDIR` về thư mục tạm; không bao giờ chạy trên dữ liệu thật hay repo MedViet thật, trừ Task 15.
- Máy này không có `python`, `timeout`; hook chặn `curl`, `wget`. Dùng `bun`, và test HTTP bằng `fetch` hoặc `app.fetch`.
- Sau mỗi task: `bun test` và `bunx tsc --noEmit` đều sạch trước khi commit.

## Review Focus

1. Hub tắt hoặc treo giữa phiên → mọi hook thoát im lặng dưới 2 giây; ghi chú nằm lại trong `.ctxhub/outbox/` và được nộp ở lần mở phiên kế tiếp.
2. Trong phiên có `pull` kéo về hàng trăm file → `work-note` chỉ liệt kê file do chính phiên sửa, và hook file không báo ghi chú cho file không ai làm.
3. Prompt chứa ký tự đặc biệt của FTS (`"`, `*`, `:`, `(`) hoặc dài 20.000 ký tự → tra cứu không lỗi, không trả kết quả rác, vẫn trong ngưỡng thời gian.
4. Hai phiên Claude Code mở cùng lúc trên một repo → mỗi phiên một nhật ký theo `session_id`, không ghi đè nhau, không đưa trùng mục của nhau.
5. Ghi chú tiếng Việt nằm sát giới hạn byte → khối bị cắt theo mục, không cắt giữa ký tự nhiều byte, không vượt giới hạn, và có dòng chỉ cách lấy phần còn lại.

## Files that change

| File | Việc duy nhất của file |
|---|---|
| `docs/hook-contract.md` (tạo) | Ghi kết quả kiểm chứng hook Claude Code trên máy này |
| `scripts/hook-probe/` (tạo) | Plugin dùng một lần để kiểm chứng hook |
| `engine/config.ts` (sửa) | Thêm quy ước `generic` và nguồn cấu hình `<workdir>/repo.json` |
| `engine/generic.ts` (tạo) | Thu danh sách file và đoạn `.md` cho repo `generic` |
| `engine/build.ts`, `engine/types.ts` (sửa) | Rẽ nhánh theo quy ước; thêm `files` vào `IndexJson` |
| `engine/enroll.ts` (tạo) | Lệnh ghi danh một repo hoặc cả thư mục |
| `engine/cli.ts` (sửa) | Thêm lệnh `enroll` |
| `src/db.ts` (sửa) | Thêm bảng `repos`, `files`, `work_notes`, `note_refs`, `paths_fts` |
| `src/ingest.ts`, `src/ingest-rows.ts` (sửa) | Nhận index `generic` và danh sách file |
| `src/repos.ts` (tạo) | Ghi danh và tra repo theo URL origin |
| `src/notes.ts` (tạo) | Nhận và lưu `work-note` |
| `src/queries/memory.ts` (tạo) | Truy vấn trạng thái repo, lịch sử file, tra theo prompt |
| `src/queries/search.ts`, `src/queries/symbols.ts` (sửa) | Tìm theo một phần đường dẫn/tên; `hub_symbol` kèm ghi chú |
| `src/api.ts` (tạo) | Các route REST cho hook |
| `src/server.ts`, `src/mcp.ts` (sửa) | Gắn route; thêm 3 tool và hướng dẫn; biến `HOST` |
| `src/local.ts` (tạo) | `init`, `backup`, `restore` cho hub chạy trên máy |
| `src/auth.ts`, `src/admin.ts` (sửa) | Cấp lại token; gắn 3 lệnh trên vào CLI admin |
| `plugin/core/types.ts` (tạo) | Khai báo lại các kiểu JSON của hub mà plugin dùng (`RepoConfig`, `WorkNoteInput`, `NoteView`, `RepoStateView`, `FileView`, `RecallItem`) |
| `plugin/core/config.ts` (tạo) | Đọc cấu hình, token, nạp động module engine |
| `plugin/core/hub.ts` (tạo) | Gọi HTTP tới hub với giới hạn 2 giây |
| `plugin/core/repo.ts` (tạo) | Nhận diện repo đang đứng và thư mục làm việc |
| `plugin/core/journal.ts` (tạo) | Đọc/ghi nhật ký phiên và outbox |
| `plugin/core/work.ts` (tạo) | Tính việc của phiên và tham chiếu của ghi chú |
| `plugin/core/render.ts` (tạo) | Dựng khối văn bản có giới hạn byte và dấu hiệu cũ/mới |
| `plugin/core/adapters.ts` (tạo) | Bảng ánh xạ sự kiện và tool theo agent |
| `plugin/core/events/*.ts` (tạo) | Một file cho mỗi sự kiện: `session-start`, `prompt`, `tool`, `stop`, `session-end` |
| `plugin/hooks/hook.ts` (tạo), `plugin/hooks/stop.ts`, `plugin/hooks/hooks.json` (sửa) | Điểm vào của hook |
| `plugin/bin/mcp-bridge.ts` (tạo), `plugin/.mcp.json` (sửa) | Cầu nối MCP stdio đọc cấu hình từ file |
| `plugin/skills/note/SKILL.md`, `plugin/templates/work-note.md` (tạo) | Skill và mẫu ghi chú |
| `scripts/measure-tokens.ts` (tạo) | Chạy bộ đo token bật/tắt hub |
| `tests/fixtures/mini-web/` (tạo) | Repo TypeScript nhỏ: 3 file `.ts`, 1 `README.md`, 1 `docs/guide.md` |
| `README.md`, `AGENTS.md`, `docs/local-run.md` (sửa) | Cập nhật theo lệnh và kiến trúc mới, trong task tạo ra chúng |

## Risks

- **Hook Claude Code không làm được điều spec cần.** Task 1 kiểm trước khi viết code hook và ghi luật thay thế. Nếu không cách nào đưa được context ở sự kiện đọc/sửa file thì dừng và báo anh Hai (R15 không giao được).
- **Ba khẳng định test cũ phải đổi**, trái với quy ước "không sửa test" của `AGENTS.md`, vì spec mới đổi chính hành vi chúng ghim: số tool MCP từ 10 lên 13 (R18) và `plugin/.mcp.json` không còn dùng biến môi trường (R21). Mỗi chỗ đổi được nêu đích danh trong task và trong thân commit; reviewer kiểm không có khẳng định nào khác bị đụng.
- **"Plugin tự chứa" (R21) được hiểu là: plugin cài từ bản checkout `context_hub`**, và cấu hình ghi `install_dir` trỏ về bản checkout đó để gọi engine và server. Thư mục `plugin/` tự nó không chứa engine. Điểm này cần anh Hai xác nhận khi duyệt plan.
- **Tra theo prompt đưa nhầm context.** Luật "khớp rõ" có test cho cả ca phải im lặng; Task 15 đo trên việc thật.
- **Hook làm chậm phiên.** Task 14 đo phân vị 95 của từng hook trên hub tạm và fail nếu vượt 300 ms.
- **Ghi chú tự động thiếu file do `git` chậm ở repo lớn.** Mọi lệnh `git` trong hook có giới hạn 1.500 ms; quá hạn thì ghi chú chỉ dùng danh sách file từ nhật ký.

## Proof

| R | Bằng chứng |
|---|---|
| R1 | `bun test tests/engine-generic.test.ts tests/server-memory-ingest.test.ts` |
| R2 | `tests/server-memory-queries.test.ts` › "notes are shared across checkouts and branches" |
| R3 | `tests/engine-enroll.test.ts` › "enroll --all registers three repos" |
| R4 | `tests/plugin-repo.test.ts` › "recognises a repo by origin without ctxhub.json" |
| R5, R6 | `tests/server-notes.test.ts` |
| R7 | `tests/plugin-work.test.ts` |
| R8, R9 | `tests/plugin-stop.test.ts` |
| R10 | `tests/server-notes.test.ts` › "redacts a connection string"; `tests/plugin-stop.test.ts` › "redacts before the outbox" |
| R11 | `tests/plugin-session-start.test.ts` › "reindexes after fetch + reset within 60 s" |
| R12 | Task 15 Step 2, số đo trên bản clone `his-server` |
| R13, R16 | `tests/plugin-session-start.test.ts`, `tests/plugin-render.test.ts` |
| R14 | `tests/server-memory-queries.test.ts` › nhóm "recall"; `tests/plugin-prompt.test.ts` |
| R15 | `tests/plugin-tool.test.ts` |
| R17 | `tests/plugin-latency.test.ts` |
| R18, R19 | `tests/server-memory-http.test.ts`; `tests/plugin-adapters.test.ts` |
| R20, R21 | `tests/plugin-server.test.ts`; `tests/plugin-bridge.test.ts` |
| R22, R23 | `tests/local-backup.test.ts` |
| R24 | Task 15 Step 4–6, bảng kết quả trong `docs/token-measure.md` |

## Order of work

---

### Task 1: Kiểm chứng hook Claude Code

**Files:**
- Create: `scripts/hook-probe/.claude-plugin/plugin.json`, `scripts/hook-probe/hooks/hooks.json`, `scripts/hook-probe/probe.ts`, `scripts/hook-probe/.mcp.json`, `scripts/hook-probe/echo-mcp.ts`
- Create: `docs/hook-contract.md`

**Interfaces:**
- Produces: `docs/hook-contract.md` với 9 dòng, mỗi dòng `mục | kết quả (đạt / không đạt) | bằng chứng | luật áp dụng cho các task sau`.

- [x] **Step 1: Viết plugin thử.** `probe.ts` ghi nguyên stdin của mỗi lần gọi vào `$PROBE_OUT/<event>-<n>.json` và trả về context chứa chuỗi `PROBE-<EVENT>-7391` cho `SessionStart`, `UserPromptSubmit`, `PostToolUse`, `PreToolUse` (dạng `hookSpecificOutput.additionalContext`); với `Stop` trả `{"decision":"block","reason":"PROBE-STOP-7391"}` đúng một lần; với `SessionEnd` ngủ 3 giây rồi ghi file. `.mcp.json` khai báo server stdio `{"command":"bun","args":["${CLAUDE_PLUGIN_ROOT}/echo-mcp.ts"]}` có một tool `probe_echo`.
- [x] **Step 2: Chạy thử không giao diện.** Run: `claude -p "Đọc file README.md rồi in lại mọi chuỗi bắt đầu bằng PROBE- mà em thấy trong context" --plugin-dir scripts/hook-probe --output-format json` trong một repo tạm. Expected: lệnh kết thúc mã 0. Nếu cờ `--plugin-dir` không tồn tại, cài plugin qua một marketplace tạm và ghi cách đó vào tài liệu.
- [x] **Step 3: Ghi 9 mục vào `docs/hook-contract.md`** theo dữ liệu thu được: (1) context từ `SessionStart` tới được model; (2) từ `UserPromptSubmit`, và tên trường chứa prompt; (3) từ `PostToolUse`; (4) từ `PreToolUse`; (5) tên tool và trường đường dẫn file trong stdin của Read, Edit, Write; (6) `Stop` chặn được một lần và có `stop_hook_active` ở lần sau; (7) `SessionEnd` có chạy, và tiến trình bị dừng sau bao lâu; (8) server MCP stdio với `${CLAUDE_PLUGIN_ROOT}` nối được; (9) JSON đầu ra của `claude -p` có trường token nào, và cách chạy không có plugin lẫn MCP của hub.
- [x] **Step 4: Ghi luật thay thế.** Mục 3 không đạt nhưng mục 4 đạt → Task 11 dùng `PreToolUse`. Cả hai không đạt → dừng, ghi `blocked_by` trong progress.md, báo anh Hai. Mục 7 cho dưới 2 giây → Task 12 bắt buộc chạy phần nộp ở tiến trình tách rời. Mục 8 không đạt → dừng và báo anh Hai.
- [x] **Step 5: Commit.** Run: `git add scripts/hook-probe docs/hook-contract.md && git commit -m "docs: verify the Claude Code hook contract"`. Expected: một commit.

### Task 2: Engine quy ước `generic`

**Files:**
- Create: `engine/generic.ts`, `tests/fixtures/mini-web/` (`src/app.ts`, `src/cart/total.ts`, `src/cart/total.test.ts`, `README.md`, `docs/guide.md`), `tests/engine-generic.test.ts`
- Modify: `engine/config.ts`, `engine/types.ts`, `engine/build.ts`

**Interfaces:**
- Produces: `CtxhubConfig.conventions: "his-server" | "generic"`; `loadConfig(repoRoot: string): CtxhubConfig` đọc theo thứ tự `ctxhub.json`, rồi `<workdir>/repo.json`, rồi mặc định cũ (mặc định vẫn là `his-server`); `IndexJson.files: string[]` (mọi file đã commit không bị loại trừ, sắp tăng dần) cho cả hai quy ước; `GENERIC_EXCLUDE = [...DEFAULT_EXCLUDE, "dist/**", "build/**", ".next/**", "coverage/**"]`; `collectGeneric(root: string, cfg: CtxhubConfig, tracked: Set<string>): Promise<{ files: string[]; docs: DocChunk[] }>`.

- [x] **Step 1: Viết test thất bại** trong `tests/engine-generic.test.ts`:
  - "generic index lists files, commits and md chunks": build `mini-web` với `conventions: "generic"` → `index.conventions === "generic"`, `index.files` bằng đúng 5 đường dẫn của fixture, `index.symbols.length === 0`, `index.docs` có ít nhất 2 chunk và có chunk từ `docs/guide.md`, `index.commits.length >= 1`.
  - "generic skips excluded dirs": thêm `dist/out.js` đã commit → không có trong `index.files`.
  - "his-server index also lists files": build `mini-his` → `index.files` chứa `HIS.Server/Service/M02/M02F00720Service.cs`.
  - "repo.json supplies the config when ctxhub.json is absent": ghi `<workdir>/repo.json` `{ "project":"medviet","repo":"mini-web","conventions":"generic","default_branch":"main" }` → `loadConfig(root).conventions === "generic"` và `.project === "medviet"`.
  - "ctxhub.json wins over repo.json".
  - "unsupported conventions still throws": `conventions: "rails"` → lỗi chứa `unsupported conventions "rails"`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-generic.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** `buildIndex` không khởi tạo parser C# khi quy ước là `generic`.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS, không lỗi kiểu.
- [x] **Step 5: Commit.** Run: `git add engine tests && git commit -m "feat(engine): generic conventions and file list"`.

### Task 3: Server nhận index `generic`, danh sách file, tìm theo một phần tên

**Files:**
- Modify: `src/db.ts`, `src/ingest.ts`, `src/ingest-rows.ts`, `src/queries/search.ts`
- Test: `tests/server-memory-ingest.test.ts`

**Interfaces:**
- Consumes: `IndexJson.files` từ Task 2.
- Produces: bảng `files(id, repo_state_key, path)`; bảng ảo `paths_fts` dùng `fts5(text, kind UNINDEXED, ref UNINDEXED, repo_state_key UNINDEXED, tokenize="trigram")` chứa đường dẫn file (`kind = "file"`) và tên symbol (`kind = "symbol"`); `SearchKind` thêm `"file"`; `search()` cộng thêm kết quả từ `paths_fts` khi một từ của truy vấn dài từ 3 ký tự.

- [x] **Step 1: Viết test thất bại**:
  - "ingests a generic index": nộp index của `mini-web` → `status === "replaced"`, bảng `files` có 5 dòng.
  - "old index without files still ingests": xoá trường `files` khỏi index `mini-his` → vẫn nhận, bảng `files` rỗng cho repo đó.
  - "search finds a symbol by part of its name": truy vấn `F00720Serv` → có kết quả `kind === "symbol"` với `title` chứa `M02F00720Service`.
  - "search finds a file by part of its path": truy vấn `cart/tot` trên `mini-web` → kết quả `kind === "file"`, `source.file === "src/cart/total.ts"`.
  - "replacing an index replaces its files and paths": nộp commit thứ hai đã xoá một file → file đó không còn trong `files` lẫn `paths_fts`.
  - "trigram query with FTS special characters does not throw": truy vấn `"a*b:(c"` → trả `Empty` hoặc mảng, không ném lỗi.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-memory-ingest.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Việc xoá dữ liệu cũ của một `repo_state_key` phải gồm cả `files` và `paths_fts`, kể cả đường xoá gói ở `src/submissions.ts`.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): generic index, file list, partial path and name search"`.

### Task 4: Ghi danh repo trong hub

**Files:**
- Create: `src/repos.ts`, `tests/server-repos.test.ts`
- Modify: `src/db.ts`

**Interfaces:**
- Produces:
  - Bảng `repos(id, project_id, name, origin UNIQUE, conventions, default_branch, exclude_json, feature_regex, created_at)`.
  - `normalizeOrigin(url: string): string`.
  - `type RepoConfig = { project: string; repo: string; origin: string; conventions: "his-server" | "generic"; default_branch: string; exclude: string[]; feature_regex: string }`.
  - `enrollRepo(db: Database, user: AuthUser, cfg: RepoConfig): { id: number; created: boolean }`; ném `HttpError(409, "origin_in_other_project")`, `HttpError(404, "project_not_found")`.
  - `findRepoByOrigin(db: Database, origin: string): RepoConfig | null`; `listRepos(db: Database, project?: string): RepoConfig[]`.

- [x] **Step 1: Viết test thất bại**:
  - "normalizeOrigin": `git@gitlab.example.com:medviet/his-server.git`, `https://user@GitLab.example.com/medviet/his-server.git/`, `ssh://git@gitlab.example.com/medviet/his-server` đều cho `gitlab.example.com/medviet/his-server`.
  - "enroll creates then reuses": lần đầu `created === true`, lần hai cùng origin cùng project `created === false`, cùng `id`.
  - "same origin in another project is refused": lỗi 409 `origin_in_other_project`.
  - "admin enrolling into a missing project creates it; dev gets 404 project_not_found".
  - "findRepoByOrigin returns the stored config" và trả `null` cho origin lạ.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-repos.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): repo enrolment keyed by origin"`.

### Task 5: Gói nộp `work-note`

**Files:**
- Create: `src/notes.ts`, `tests/server-notes.test.ts`
- Modify: `src/db.ts`, `src/ingest.ts` (xuất `storeSubmission`), `src/submissions.ts` (xoá kèm dòng `work_notes`, `note_refs`)

**Interfaces:**
- Produces:
  - `type NoteRefs = { files: string[]; symbols: string[]; features: string[]; tickets: string[] }`.
  - `type NoteSections = { doing: string; done: string; decisions: string; abandoned: string; pointers: string; next: string }`.
  - `SECTION_TITLES: Record<keyof NoteSections, string>` = `Đang làm dở`, `Đã xong`, `Quyết định và lý do`, `Đã thử rồi bỏ`, `Chỗ cần biết`, `Bước tiếp theo`.
  - `type WorkNoteInput = { project: string; repo: string; branch: string; commit: string; session_id: string; auto: boolean; dirty: boolean; refs: NoteRefs; sections?: NoteSections }`.
  - `ingestWorkNote(db: Database, dataDir: string, user: AuthUser, note: WorkNoteInput): { id: number; redacted: number }`.
  - Bảng `work_notes(submission_id PRIMARY KEY, session_id, auto, dirty, refs_json, sections_json)` và `note_refs(submission_id, repo, kind, value)` với `kind` là `file | symbol | feature | ticket`, có index trên `(repo, kind, value)`.
  - Gói lưu với `kind = "work-note"`, file `note.md` (6 mục theo `SECTION_TITLES`), một chunk `origin = "note"`.

- [x] **Step 1: Viết test thất bại**:
  - "stores refs and six sections": nộp ghi chú đủ → `getSource` trên `source` trả văn bản có đủ 6 tiêu đề; `note_refs` có đúng số dòng theo `refs`.
  - "auto note needs no sections": `auto: true`, không `sections` → nhận; `auto: false` mà thiếu `sections` → 422 `missing_field:sections`.
  - "rejects prose over 2000 characters": tổng 6 mục 2.001 ký tự → 422 `note_too_long`; đúng 2.000 → nhận.
  - "redacts a connection string": mục `decisions` có dòng `Server=db;User Id=sa;Password=Abc12345;` → `redacted === 1`, văn bản lưu và kết quả `search` không chứa `Abc12345`, các dòng khác còn nguyên.
  - "ba cannot submit a work-note": 403.
  - "is found by hub_search as kind note".
  - "deleting the submission removes work_notes and note_refs rows".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-notes.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Che bằng `redactLines` của `engine/secrets.ts`; `session-note` cho BA giữ nguyên hành vi từ chối.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): work-note submissions with structured references"`.

### Task 6: Truy vấn trí nhớ

**Files:**
- Create: `src/queries/memory.ts`, `tests/server-memory-queries.test.ts`
- Modify: `src/queries.ts` (xuất lại), `src/queries/symbols.ts`

**Interfaces:**
- Consumes: bảng của Task 3, 4, 5.
- Produces:
  - `type Stale = { commits: number; index_commit: string } | { unknown: true }`.
  - `type NoteView = { id: number; session_id: string; created_at: string; branch: string; commit: string; auto: boolean; dirty: boolean; refs: NoteRefs; sections?: NoteSections; later_files: string[]; stale: Stale; source: Source }`.
  - `type RepoStateView = { project: string; repo: string; branch: string; index: { commit: string; submitted_at: string } | null; notes: NoteView[]; unwritten: { session_id: string; created_at: string; files: string[]; source: Source }[] }`.
  - `repoState(db: Database, project: string, repo: string, branch: string): RepoStateView | Empty`.
  - `type FileView = { path: string; notes: NoteView[]; commits: { hash: string; date: string; author: string; message: string; source: Source }[]; features: string[]; symbols: { name: string; kind: string; line: number }[] }`.
  - `fileHistory(db: Database, project: string, repo: string, path: string): FileView | Empty`.
  - `type RecallItem = { key: string; kind: SearchKind; title: string; snippet: string; source: Source; note?: NoteView }`.
  - `recall(db: Database, q: { project: string; repo: string; prompt: string; exclude: string[] }): RecallItem[]` (tối đa 3); `key` có dạng `<kind>:<submission_id>:<file>:<line>`.
  - `SymbolAnswer` thêm `notes: NoteView[]`.

- [x] **Step 1: Viết test thất bại**:
  - "state keeps the newest prose note per session, three at most, same branch first": nộp 5 ghi chú có phần lời ở 5 phiên (2 ở nhánh khác) → `notes.length === 3`, phần tử đầu thuộc nhánh đang hỏi.
  - "later auto note becomes later_files": phiên có ghi chú lời rồi ghi chú tự động với file `b.ts` → một phần tử trong `notes`, `later_files` là `["b.ts"]`.
  - "session with only an auto note is listed as unwritten".
  - "notes are shared across checkouts and branches": ghi chú nộp ở nhánh `fix/PROJ-2646` hiện ra khi hỏi nhánh `main` cùng repo.
  - "stale counts indexed commits touching the note files": ghi chú tại commit A tham chiếu `a.cs`, index mới có 2 commit sau A chạm `a.cs` → `stale` là `{ commits: 2, index_commit: <HEAD> }`; commit của ghi chú không có trong index → `{ unknown: true }`.
  - "state of an unknown repo is Empty with reason repo_not_found".
  - "fileHistory returns notes, commits, feature and symbols of a file"; file không ai nhắc tới → `Empty` với `reason: "no_match"`.
  - Nhóm "recall": prompt `sửa M02F00720 giúp anh` → có mục; prompt `chào em` → `[]`; prompt nhắc `total.ts` → mục của file đó; prompt có 2 từ có nghĩa cùng nằm trong một ghi chú → mục đó; chỉ 1 từ trùng → `[]`; `exclude` chứa `key` của mục → không trả lại; không bao giờ quá 3 mục; mục cùng repo đứng trước repo khác cùng project; prompt `"a*b:(c"` và prompt dài 20.000 ký tự không ném lỗi.
  - "getSymbol returns notes that reference the symbol".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-memory-queries.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Luật khớp rõ: (a) định danh trong prompt là mã chức năng (regex của project), mã ticket (`[A-Z][A-Z0-9]+-\d+`), từ có `/` hoặc đuôi file trùng đường dẫn hay tên file trong `files`, từ trùng đúng tên trong `symbols`; (b) nếu không có định danh: từ có nghĩa là từ dài từ 3 ký tự sau khi bỏ dấu, không nằm trong danh sách từ dừng cố định đặt trong file; một mục khớp khi chứa ít nhất 2 từ có nghĩa khác nhau của prompt. Prompt bị cắt còn 2.000 ký tự đầu trước khi tra.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): repo state, file history and prompt recall queries"`.

### Task 7: REST cho hook, 3 tool MCP, hướng dẫn

**Files:**
- Create: `src/api.ts`, `tests/server-memory-http.test.ts`
- Modify: `src/server.ts`, `src/mcp.ts`

**Interfaces:**
- Consumes: Task 4 (`enrollRepo`, `findRepoByOrigin`), Task 5 (`ingestWorkNote`), Task 6 (`repoState`, `fileHistory`, `recall`).
- Produces (mọi route cần bearer token; lỗi dạng `{ error, reason }` như hiện có):
  - `GET /api/repo?origin=<url>` → `RepoConfig`, hoặc 404 `repo_not_found`.
  - `POST /api/repos` body `RepoConfig` → `{ id, created }` (vai `dev`, `admin`).
  - `GET /api/state?project=&repo=&branch=` → `RepoStateView`, hoặc 404 `repo_not_found`.
  - `POST /api/recall` body `{ project, repo, prompt, exclude }` → `{ items: RecallItem[] }`.
  - `GET /api/file?project=&repo=&path=` → `FileView`, hoặc 404 `no_match`.
  - `POST /api/note` body `WorkNoteInput` → `{ id, redacted }` (vai `dev`, `admin`).
  - Tool MCP `hub_state { project, repo, branch? }`, `hub_file { project, repo, path }`, `hub_note { project, repo, branch, commit, dirty?, refs, sections, session_id? }` (thiếu `session_id` thì server đặt `mcp-<thời điểm>`; luôn `auto: false`).
  - `INSTRUCTIONS` thêm 3 dòng: gọi `hub_state` khi bắt đầu làm ở một repo; gọi `hub_file` trước khi sửa một file; gọi `hub_note` trước khi kết thúc phiên có thay đổi.
  - `Bun.serve` dùng `hostname: process.env.HOST ?? "0.0.0.0"`.

- [x] **Step 1: Viết test thất bại** (qua `app.fetch`):
  - "every new route returns 401 without a token".
  - "enrol, then look up by origin"; origin lạ → 404 `repo_not_found`.
  - "state, file and recall return the query results as JSON".
  - "POST /api/note stores a note; ba gets 403".
  - "tools/list has 13 tools" và gồm `hub_state`, `hub_file`, `hub_note`.
  - "hub_note without session_id stores a non-auto note"; "hub_state equals GET /api/state".
  - "instructions mention hub_state, hub_file and hub_note".
  - "hub_search finds M02F00720Service from F00720Serv" (R18).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-memory-http.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Thêm `hub_state`, `hub_file`, `hub_note` vào hằng `TOOLS` của `tests/server-http.test.ts` và đổi `toHaveLength(10)` thành `toHaveLength(13)` trong `tests/desktop-bridge.test.ts`; không đổi gì khác trong hai file đó. Thân commit ghi rõ hai chỗ đổi này theo R18.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): REST read routes and hub_state, hub_file, hub_note"`.

### Task 8: Lõi plugin: cấu hình, gọi hub, nhận diện repo, nhật ký

**Files:**
- Create: `plugin/core/types.ts`, `plugin/core/config.ts`, `plugin/core/hub.ts`, `plugin/core/repo.ts`, `plugin/core/journal.ts`, `tests/plugin-repo.test.ts`

**Interfaces:**
- Consumes: route `GET /api/repo` của Task 7; dạng JSON của các kiểu ở Task 4, 5, 6 (khai báo lại trong `plugin/core/types.ts`, giống từng trường).
- Produces:
  - `type HubConfig = { server_url: string; mode: "local" | "remote"; data_dir?: string; install_dir: string }`.
  - `configDir(): string` (`CTXHUB_CONFIG_DIR` hoặc `~/.config/ctxhub`); `readConfig(): HubConfig | null` (đọc `config.json`); `readToken(): string | null` (`CTXHUB_TOKEN` hoặc file `token`).
  - `engineModule<T>(name: string): Promise<T | null>` nạp động `<install_dir>/engine/<name>.ts`.
  - `hub<T>(method: "GET" | "POST", path: string, body?: unknown, timeoutMs = 2000): Promise<T | null>`; trả `null` cho mọi lỗi, mã khác 2xx và quá hạn.
  - `type RepoContext = { root: string; workdir: string; branch: string; head: string; cfg: RepoConfig }`.
  - `resolveRepo(cwd: string): Promise<RepoContext | null>`: theo thứ tự `ctxhub.json`, `<workdir>/repo.json` còn mới dưới 24 giờ, `GET /api/repo?origin=`; ghi lại `<workdir>/repo.json`; đảm bảo `.ctxhub/` có trong `.git/info/exclude`; `workdir` là `CTXHUB_WORKDIR` hoặc `<root>/.ctxhub`.
  - `gitQuick(root: string, args: string[], timeoutMs = 1500): Promise<string | null>`.
  - `type Journal = { session_id: string; started_at: string; start_head: string; start_dirty: string[]; edited: string[]; injected: string[]; file_hinted: string[]; last_note_at?: string; noted_files: string[]; noted_head?: string }`.
  - `loadJournal(ctx: RepoContext, sessionId: string): Journal | null`; `saveJournal(ctx: RepoContext, j: Journal): void` (ghi file tạm rồi đổi tên); `startJournal(ctx: RepoContext, sessionId: string): Promise<Journal>`; file tại `<workdir>/sessions/<session_id>.json`.
  - `outboxAdd(ctx: RepoContext, note: WorkNoteInput): void`; `outboxFlush(ctx: RepoContext): Promise<number>` (số ghi chú nộp được; ghi chú nộp lỗi ở lại).

- [x] **Step 1: Viết test thất bại** (hub tạm chạy trên cổng ngẫu nhiên bằng `Bun.serve`):
  - "recognises a repo by origin without ctxhub.json": repo có remote origin đã ghi danh, không có `ctxhub.json` → `resolveRepo` trả `cfg.project === "medviet"`, `<workdir>/repo.json` được tạo, `.git/info/exclude` có dòng `.ctxhub/`.
  - "unknown repo resolves to null and writes nothing".
  - "uses the cached repo.json when the hub is down".
  - "not a git repo resolves to null".
  - "hub() returns null within 2 s when the server never answers": server giả không trả lời → `null`, thời gian dưới 2.300 ms.
  - "hub() returns null on 401 and on connection refused".
  - "two sessions keep separate journals": `startJournal` cho `s1` và `s2` → hai file, sửa `s1` không đổi `s2`.
  - "session_id with path characters cannot escape the sessions dir": `../x` → file vẫn nằm trong `sessions/`.
  - "outbox keeps a note when the hub is down and sends it later".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-repo.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): config, hub client, repo recognition, session journal"`.

### Task 9: Dựng khối context và việc của phiên

**Files:**
- Create: `plugin/core/render.ts`, `plugin/core/work.ts`, `tests/plugin-render.test.ts`, `tests/plugin-work.test.ts`

**Interfaces:**
- Consumes: `RepoContext`, `Journal`, `gitQuick` (Task 8); `NoteView`, `RepoStateView`, `FileView`, `RecallItem` (Task 6, dùng dạng JSON).
- Produces:
  - `capItems(header: string, items: string[], maxBytes: number, more: string): string`: ghép `header` và các mục theo thứ tự cho tới khi mục kế tiếp làm vượt `maxBytes`; nếu có mục bị bỏ thì thêm dòng `more`; kết quả không bao giờ vượt `maxBytes`.
  - `localStale(ctx: RepoContext, note: NoteView): Promise<string>`: `"chưa có commit nào đổi các file này từ khi ghi chú"`, `"<n> commit đã đổi file này từ khi ghi chú"`, hoặc `"không kiểm được ghi chú còn đúng không"`.
  - `renderState(ctx: RepoContext, s: RepoStateView, indexing: string | null): Promise<string>` (tối đa 4.096 byte); `renderRecall(ctx, items: RecallItem[]): Promise<string>` (2.048 byte); `renderFileHint(ctx, f: FileView): Promise<string>` (1.024 byte). Mỗi mục có dòng `source: <JSON của source>`.
  - `type SessionWork = { files: string[]; commits: string[]; dirty: boolean }`.
  - `sessionWork(ctx: RepoContext, j: Journal): Promise<SessionWork>`; `unnoted(work: SessionWork, j: Journal): SessionWork`.
  - `noteRefs(ctx: RepoContext, work: SessionWork): Promise<NoteRefs>` (`symbols` luôn rỗng).

- [x] **Step 1: Viết test thất bại**:
  - "capItems never exceeds the cap and never cuts an item": 5 mục tiếng Việt mỗi mục 1.500 byte, giới hạn 4.096 → kết quả ≤ 4.096 byte, chứa trọn 2 mục, kết thúc bằng dòng `more`, và `Buffer.from(out).toString()` bằng `out`.
  - "state block lists three notes with sources": mỗi ghi chú có `Đang làm dở`, `Bước tiếp theo` và dòng `source:`.
  - "state block names the indexed commit and the indexing line".
  - "unwritten session renders as one line with 'chưa có phần lời'".
  - "localStale counts commits touching the note files": 2 commit vào `a.cs` sau commit của ghi chú → `"2 commit đã đổi file này từ khi ghi chú"`; commit của ghi chú không có trong repo → `"không kiểm được ghi chú còn đúng không"`.
  - "file hint for an auto note says 'phiên này đã sửa file, không có phần lời'".
  - "session work counts tool edits, new dirty files and session commits": sửa 2 file qua nhật ký và 1 file bằng shell → `files` đủ 3.
  - "pulled commits and files dirty before the session do not count": kéo về 3 commit của tác giả khác rồi sửa 1 file → `files` chỉ có 1 file đó.
  - "files under the workdir never count".
  - "unnoted removes files and commits already noted".
  - "noteRefs takes feature codes and tickets from branch, commit messages and paths": nhánh `fix/PROJ-2498-x`, file `M02/M02F00720Service.cs` → `tickets` là `["PROJ-2498"]`, `features` là `["M02F00720"]`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-render.test.ts tests/plugin-work.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Commit của phiên là commit trong `start_head..HEAD` có email người commit bằng `git config user.email` và ngày commit không sớm hơn `started_at`.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): byte-capped context blocks and session work attribution"`.

### Task 10: Hook đầu phiên và hook prompt

**Files:**
- Create: `plugin/core/adapters.ts`, `plugin/core/events/session-start.ts`, `plugin/core/events/prompt.ts`, `plugin/hooks/hook.ts`, `tests/plugin-session-start.test.ts`, `tests/plugin-prompt.test.ts`, `tests/plugin-adapters.test.ts`

**Interfaces:**
- Consumes: Task 8, Task 9; route `/api/state`, `/api/recall`; kết quả Task 1 cho định dạng trả lời.
- Produces:
  - `type CanonicalEvent = "session_start" | "prompt" | "tool" | "stop" | "session_end"`.
  - `type AgentAdapter = { id: string; eventOf(input: any): CanonicalEvent | null; sessionId(input: any): string; cwd(input: any): string; prompt(input: any): string; tool(input: any): { kind: "read" | "edit"; path: string } | null; context(event: CanonicalEvent, text: string): string; block(reason: string): string }`.
  - `ADAPTERS: Record<string, AgentAdapter>` với một khoá `claude-code`.
  - `plugin/hooks/hook.ts --agent <id>`: đọc stdin, gọi handler theo `eventOf`, in kết quả, luôn thoát 0.
  - `onSessionStart(a: AgentAdapter, input: any): Promise<string | null>`; `onPrompt(a: AgentAdapter, input: any): Promise<string | null>`.
  - File `<workdir>/last-index.json` `{ commit: string; ok: boolean; at: string }` do tiến trình index nền ghi.

- [x] **Step 1: Viết test thất bại** (chạy `bun plugin/hooks/hook.ts --agent claude-code` với stdin giả, hub tạm thật):
  - "session start injects the state block": có 3 ghi chú trong hub → stdout là JSON có `additionalContext` ≤ 4.096 byte chứa 3 ghi chú.
  - "session start in an unknown repo prints nothing".
  - "session start creates the journal with start_head and start_dirty"; nguồn `resume` giữ nhật ký cũ.
  - "session start flushes the outbox".
  - "reindexes after fetch + reset within 60 s": repo không cài hook git, đẩy commit mới từ bản clone khác, `git fetch` + `git reset --hard`, chạy hook → trong 60 giây `GET /api/state` trả `index.commit` bằng HEAD mới; khối context có dòng `đang cập nhật index`.
  - "a failed background index is reported next time": `last-index.json` có `ok: false` → khối có `cập nhật lần gần nhất thất bại`.
  - "prompt with a feature code injects the matching item"; "prompt 'chào em' prints nothing"; "the same prompt twice injects once" (nhật ký `injected` có `key`).
  - "prompt hook output is at most 2048 bytes".
  - "hub down: both hooks exit 0 with empty stdout in under 2 s".
  - "adapter table has claude-code only, and core/events import no Claude event or tool names": đọc mã nguồn `plugin/core/events/*.ts`, không file nào chứa `SessionStart`, `UserPromptSubmit`, `PostToolUse`, `"Read"`, `"Edit"`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-session-start.test.ts tests/plugin-prompt.test.ts tests/plugin-adapters.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Index nền: tiến trình tách rời chạy `bun <install_dir>/engine/cli.ts run --repo <root>` rồi `submit --repo <root>`, ghi log vào `<git dir>/ctxhub.log` và ghi `last-index.json`. Không chờ tiến trình đó.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): session-start state block and prompt recall hooks"`.

### Task 11: Hook đọc/sửa file

**Files:**
- Create: `plugin/core/events/tool.ts`, `tests/plugin-tool.test.ts`

**Interfaces:**
- Consumes: Task 8, Task 9, Task 10 (`AgentAdapter.tool`); route `/api/file`; luật ở `docs/hook-contract.md` mục 3–5.
- Produces: `onTool(a: AgentAdapter, input: any): Promise<string | null>`; với tool sửa file thì thêm đường dẫn (tương đối với gốc repo) vào `Journal.edited`; lần đầu một file được đọc hoặc sửa trong phiên thì tra `/api/file` và trả khối ≤ 1.024 byte, ghi đường dẫn vào `Journal.file_hinted`.

- [x] **Step 1: Viết test thất bại**:
  - "first read of a noted file injects the hint once": đọc `a.cs` hai lần → lần một có context chứa `Quyết định và lý do` và `source:`, lần hai stdout rỗng.
  - "edit records the path in the journal".
  - "file with no notes prints nothing"; "file outside the repo prints nothing"; "path under the workdir is not journaled".
  - "hint is at most 1024 bytes".
  - "absolute and relative tool paths map to the same repo-relative path".
  - "hub down: exit 0, empty stdout, edit still journaled".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-tool.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): file-touch hint and edit journal"`.

### Task 12: Ghi chú khi dừng lượt và khi kết thúc phiên

**Files:**
- Create: `plugin/core/events/stop.ts`, `plugin/core/events/session-end.ts`, `plugin/templates/work-note.md`, `plugin/skills/note/SKILL.md`, `tests/plugin-stop.test.ts`
- Modify: `plugin/hooks/stop.ts`

**Interfaces:**
- Consumes: Task 8, Task 9; route `/api/note`; `redactLines` qua `engineModule("secrets")`.
- Produces:
  - `NOTE_INTERVAL_MS = 30 * 60 * 1000`.
  - File ghi chú chờ nộp: `<workdir>/notes/<session_id>.md`, gồm 6 tiêu đề `## <SECTION_TITLES>` theo mẫu `plugin/templates/work-note.md`.
  - `collectPendingNote(ctx: RepoContext, j: Journal): Promise<boolean>`: nếu file trên tồn tại thì tách 6 mục, ghép với `noteRefs`, che secret, nộp `POST /api/note` (lỗi thì `outboxAdd`), cập nhật `noted_files`, `noted_head`, xoá file.
  - `workNoteAsk(ctx: RepoContext, j: Journal, now: Date): Promise<string | null>`: trả lời yêu cầu viết ghi chú khi có việc chưa ghi chú và (`last_note_at` trống hoặc đã qua `NOTE_INTERVAL_MS`); đặt `last_note_at = now`.
  - `plugin/hooks/stop.ts`: khi `stop_hook_active` là true chỉ gọi `collectPendingNote` rồi thoát; ngược lại gọi `collectPendingNote`, rồi gộp yêu cầu của `workNoteAsk` và yêu cầu `session-note` cho BA (logic cũ) vào một `{"decision":"block","reason":...}` duy nhất.
  - `onSessionEnd(a: AgentAdapter, input: any): Promise<null>`: khởi một tiến trình tách rời chạy `collectPendingNote`; nếu sau đó còn việc chưa ghi chú thì nộp ghi chú `auto: true` không có `sections`.

- [x] **Step 1: Viết test thất bại**:
  - "no work, no block".
  - "edited file without a commit asks for a work-note once": lượt một có sửa file → stdout có `decision: "block"` và `reason` chứa đường dẫn `<workdir>/notes/<session_id>.md`; lượt hai trong vòng 30 phút, sửa thêm file → không chặn.
  - "asks again after 30 minutes of new work": đặt `last_note_at` lùi 31 phút, có file mới → chặn.
  - "pending note file is submitted with mechanical refs": ghi file 6 mục, chạy hook với `stop_hook_active: true` → hub có một `work-note` `auto: false`, `refs.files` đúng danh sách file của phiên, file chờ nộp bị xoá, `noted_files` được cập nhật.
  - "work-note and BA note due together give one block": `reason` nhắc cả hai, chỉ một JSON.
  - "redacts before the outbox": hub tắt, ghi chú có dòng `Password=Abc12345;` → file trong `outbox/` không chứa `Abc12345`.
  - "note over 2000 characters is cut at a section boundary before sending, never rejected".
  - "session end submits an auto note for un-noted work": phiên chỉ sửa file, không commit, kết thúc → hub có ghi chú `auto: true` với đúng file đó.
  - "session end with nothing un-noted submits nothing".
  - "existing BA note tests still pass": Run `bun test tests/plugin-hooks.test.ts`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-stop.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.** Skill `note` chỉ dẫn agent viết file chờ nộp theo mẫu, tối đa 2.000 ký tự, không trích nguyên văn hội thoại, không chép secret; file được nộp ở lần dừng lượt kế tiếp.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): work-note capture on stop and session end"`.

### Task 13: Ghi danh, hub chạy trên máy, sao lưu và khôi phục

**Files:**
- Create: `engine/enroll.ts`, `src/local.ts`, `tests/engine-enroll.test.ts`, `tests/local-backup.test.ts`
- Modify: `engine/cli.ts`, `src/admin.ts`, `src/auth.ts`, `README.md`, `docs/local-run.md`

**Interfaces:**
- Consumes: route `POST /api/repos` (Task 7); `HubConfig`, `configDir` (Task 8, định nghĩa lại cùng dạng phía `src/`).
- Produces:
  - `ctxhub-index enroll --project <slug> (--repo <path> | --all <dir>) [--conventions his-server|generic] [--git-hooks]`. `--all` quét thư mục con tới 3 cấp tìm mục `.git` (file hoặc thư mục). Quy ước mặc định: `his-server` khi tên repo là `his-server`, còn lại `generic`. Không ghi `ctxhub.json`; chỉ ghi `<workdir>/repo.json`. `--git-hooks` cài `post-commit`, `post-merge`, `post-rewrite` (không ghi đè hook có sẵn). Mã thoát 0 khi mọi repo ghi danh được, 1 khi có repo lỗi; in một dòng cho mỗi repo.
  - `rotateToken(db: Database, name: string): { token: string }`.
  - `initLocal(opts: { dataDir: string; owner: string; port?: number; installDir: string }): { token: string }`: tạo db, user `admin`, ghi `config.json` (`mode: "local"`, `server_url: http://127.0.0.1:<port>`, mặc định cổng 7777) và file `token` quyền 0600.
  - `backup(dataDir: string, outFile: string): Promise<void>`: `VACUUM INTO` một bản `hub.sqlite` tạm, chép `submissions/`, nén bằng `tar -czf`, đặt quyền 0600.
  - `restore(file: string, opts: { dataDir: string; owner?: string; port?: number; installDir: string }): Promise<{ owner: string; token: string }>`: từ chối khi `dataDir` tồn tại và không trống (không ghi gì); `owner` mặc định là user `admin` tạo sớm nhất; cấp token mới; ghi `config.json` và `token`.
  - `bun src/admin.ts init|backup|restore|repo list`.

- [x] **Step 1: Viết test thất bại**:
  - "enroll --all registers three repos": thư mục có 3 repo (một tên `his-server`, một là worktree có `.git` dạng file, một không có origin) → hub có 2 repo theo origin với quy ước `his-server` và `generic`; repo không origin bị báo lỗi, mã thoát 1, hai repo kia vẫn ghi danh.
  - "enroll writes repo.json and no ctxhub.json".
  - "two checkouts of one origin enrol as one repo".
  - "--git-hooks installs three hooks and keeps an existing one".
  - "backup while the server is running restores every submission": nộp 3 gói, sao lưu trong lúc server tạm đang mở db, khôi phục vào thư mục trống → `hub_timeline` trên bản khôi phục có đủ 3 gói, `hub_get` đọc được payload.
  - "backup file has mode 0600".
  - "restore refuses a non-empty directory and writes nothing".
  - "restore issues a new working token and the old token no longer works".
  - "restore then session start works with an empty config dir": khôi phục, clone lại repo đã ghi danh, chạy hook đầu phiên → có khối trạng thái (R23).
  - "init creates an admin, config.json and a 0600 token".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-enroll.test.ts tests/local-backup.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`, `docs/local-run.md`** với ba luồng: cài lần đầu (`init`, `enroll --all`), sao lưu, sang máy mới (clone `context_hub`, `bun install`, `restore`, cài plugin, clone repo). Ghi rõ những thứ nằm ngoài file sao lưu: token, `.ctxhub/` của từng repo, hook git.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine src tests README.md docs && git commit -m "feat: enrol repos, local init, backup and restore"`.

### Task 14: Nối plugin: tự khởi động server, cầu nối MCP, hooks.json, độ trễ

**Files:**
- Create: `plugin/core/server.ts`, `plugin/bin/mcp-bridge.ts`, `tests/plugin-server.test.ts`, `tests/plugin-bridge.test.ts`, `tests/plugin-latency.test.ts`
- Modify: `plugin/hooks/hooks.json`, `plugin/.mcp.json`, `plugin/.claude-plugin/plugin.json` (mô tả), `plugin/core/events/session-start.ts`, `tests/plugin-hooks.test.ts` (một khẳng định), `AGENTS.md`

**Interfaces:**
- Consumes: mọi handler của Task 10–12; `HubConfig`; kết quả Task 1 mục 7 và 8.
- Produces:
  - `ensureServer(cfg: HubConfig, waitMs = 1500): Promise<boolean>`: `GET /health`; nếu lỗi và `mode === "local"` thì khởi tiến trình tách rời `bun <install_dir>/src/server.ts` với `CTXHUB_DATA`, `PORT`, `HOST=127.0.0.1`, rồi chờ `/health` tối đa `waitMs`. `mode === "remote"` không bao giờ khởi server.
  - `plugin/bin/mcp-bridge.ts`: đọc từng dòng JSON-RPC từ stdin, `POST <server_url>/mcp` kèm bearer token, ghi phản hồi ra stdout; gọi `ensureServer` trước yêu cầu đầu tiên.
  - `plugin/.mcp.json`: `{ "mcpServers": { "context-hub": { "command": "bun", "args": ["${CLAUDE_PLUGIN_ROOT}/bin/mcp-bridge.ts"] } } }`.
  - `plugin/hooks/hooks.json`: `SessionStart`, `UserPromptSubmit`, `PostToolUse` (matcher `Read|Edit|Write|NotebookEdit`, hoặc `PreToolUse` theo luật Task 1), `SessionEnd` gọi `bun "${CLAUDE_PLUGIN_ROOT}/hooks/hook.ts" --agent claude-code` với `timeout` 5; `Stop` giữ `stop.ts`, `timeout` 30.

- [x] **Step 1: Viết test thất bại**:
  - "ensureServer starts a local server bound to 127.0.0.1": hub tạm đã `init`, server chưa chạy → trả `true`, `/health` trả lời; dọn tiến trình sau test.
  - "ensureServer never starts a server in remote mode".
  - "session start with the server down starts it, and the next prompt gets context" (R20).
  - "bridge lists 13 tools over stdio": gửi `initialize` rồi `tools/list` vào stdin của cầu nối → nhận 13 tool.
  - "bridge returns a JSON-RPC error when the hub is unreachable, and does not exit".
  - "hooks.json wires five events to the right scripts".
  - Trong `tests/plugin-hooks.test.ts`, sửa đúng một khẳng định về `plugin/.mcp.json` thành dạng stdio ở trên; các khẳng định khác của test đó giữ nguyên.
  - "p95 of each hook is under 300 ms": với hub tạm đã có 35 repo ghi danh (nạp index `mini-his` 35 lần dưới 35 tên) và 100 ghi chú, chạy mỗi hook (đầu phiên, prompt, file) 30 lần → phân vị 95 dưới 300 ms.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-server.test.ts tests/plugin-bridge.test.ts tests/plugin-latency.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code; cập nhật `AGENTS.md`** (mục Architecture và Commands) theo cấu trúc mới.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests AGENTS.md && git commit -m "feat(plugin): server autostart, stdio MCP bridge, hook wiring"`. Thân commit ghi: khẳng định `.mcp.json` trong `tests/plugin-hooks.test.ts` đổi theo R21.

### Task 15: Chạy thật trên máy và đo token

**Files:**
- Create: `scripts/measure-tokens.ts`, `docs/token-measure.md`
- Modify: `docs/local-run.md`

**Interfaces:**
- Consumes: toàn bộ các task trước; `docs/hook-contract.md` mục 9 (trường token, cách chạy không có hub).
- Produces: `bun scripts/measure-tokens.ts --questions <file.json> --repo <path> --out docs/token-measure.md`; file câu hỏi là mảng `{ id: string; prompt: string }`; mỗi câu chạy hai phiên `claude -p` mới (tắt hub, bật hub), ghi tổng token vào và ra và số lần gọi tool vào một bảng, kèm cột trống "Anh Hai chấm" cho mỗi lần chạy, và dòng trung vị.

- [ ] **Step 1: Cài thật trên máy.** Run: `bun src/admin.ts init --data ~/.ctxhub/data --owner hai`, cài plugin từ bản checkout, rồi `bun engine/cli.ts enroll --project medviet --all <thư mục chứa bản clone dùng một lần của his-server và một repo frontend>`. Expected: mỗi repo một dòng "đã ghi danh". Không ghi danh thư mục MedViet thật ở bước này.
- [ ] **Step 2: Đo index.** Mở một phiên Claude Code ở bản clone `his-server`. Expected: khối trạng thái xuất hiện; `ctxhub.log` cho thấy index toàn bộ dưới 60 giây; sau một commit, index lại dưới 10 giây (R12). Ghi số đo vào `docs/local-run.md`.
- [ ] **Step 3: Thử tay 4 tình huống** và ghi kết quả vào `docs/local-run.md`: phiên không commit để lại ghi chú; phiên mới thấy ghi chú đó; đọc lại file đã sửa thấy gợi ý một lần; tắt server giữa phiên không sinh lỗi nào.
- [ ] **Step 4: Viết `scripts/measure-tokens.ts`** và chạy thử với một câu hỏi mẫu trên bản clone. Expected: `docs/token-measure.md` có một dòng với hai con số token khác 0.
- [ ] **Step 5: Dừng và chờ anh Hai.** Đặt `blocked_by: Hai làm việc thật với plugin bật, rồi chọn 5 câu hỏi "quay lại làm tiếp"` trong progress.md. Sau khi có 5 câu: chạy bộ đo, anh Hai chấm từng câu, ghi kết luận đạt hay không theo R24 vào `docs/token-measure.md`. Không đạt thì báo anh Hai kèm số liệu; không tự chỉnh ngưỡng.
- [ ] **Step 6: Commit.** Run: `git add scripts docs && git commit -m "docs: local run results and token measurement"`.

### Task 16: Định danh theo đường dẫn cho repo git không có remote

Bổ sung 2026-11-17 theo spec R29, R31 (anh Hai duyệt đoạn bổ sung spec ngày 2026-11-17). Task 16–19 làm trước các bước còn lại của Task 15.

**Files:**
- Modify: `src/repos.ts`, `src/api.ts`, `engine/enroll.ts`, `engine/cli.ts`, `plugin/core/repo.ts`, `plugin/core/types.ts`, `README.md`, `docs/local-run.md`, `tests/server-repos.test.ts`, `tests/engine-enroll.test.ts`, `tests/plugin-repo.test.ts`

**Interfaces:**
- Consumes: `enrollRepo`, `findRepoByOrigin`, `normalizeOrigin` (Task 4); `enrollOne`, `enrollAll` (Task 13); `resolveRepo` (Task 8).
- Produces:
  - `RepoConfig` có thêm `local_path?: string`. Repo định danh theo đường dẫn: `origin` trả về rỗng, `local_path` là đường dẫn tuyệt đối đã giải symlink. Trong bảng `repos`, cột `origin` của loại này lưu `local:<local_path>`; không đổi schema.
  - `enrollRepo(db, user, cfg, opts?: { move?: boolean })`: `cfg.origin` rỗng thì bắt buộc `cfg.local_path` (đường dẫn tuyệt đối), thiếu → 422 `missing_field:origin` (giữ mã cũ vì hai khẳng định có sẵn ghim chuỗi này; ruling Task 16); origin bắt đầu bằng `local:` → 422 `invalid_field:origin`; có cả hai → 422 `invalid_field:local_path`. Với repo theo đường dẫn: cùng đường dẫn → cập nhật cấu hình; đường dẫn mới mà `(project, repo)` đã có → 409 `repo_name_taken`, trừ khi `opts.move` và repo hiện có cũng là loại theo đường dẫn, khi đó đổi đường dẫn của repo đó; `move` trên repo có origin → 409 `repo_has_origin`.
  - `findRepoByPath(db: Database, path: string): RepoConfig | null`.
  - `GET /api/repo?origin=<url>` hoặc `GET /api/repo?path=<abs>`; có đúng một trong hai, không thì 422. `POST /api/repos` nhận thêm `local_path` và `move`.
  - `ctxhub-index enroll … [--name <tên>] [--move]`. Repo git không có `remote.origin.url` được ghi danh theo đường dẫn, tên mặc định là tên thư mục. `--name` và `--move` chỉ dùng với `--repo`. `--all <dir>` xét cả chính `<dir>` nếu `<dir>` có `.git`, rồi mới tới các thư mục con.
  - `resolveRepo`: repo git không có origin thì hỏi hub bằng `path=<gốc repo đã giải symlink>`; `repo.json` ghi thêm `local_path`.

- [x] **Step 1: Viết test thất bại**:
  - "a repo without an origin enrols by its path and is found by that path" (server).
  - "a second folder with a taken name is refused; --move rebinds a path repo and keeps its notes": ghi danh, nộp một ghi chú, ghi danh đường dẫn khác cùng tên → 409 `repo_name_taken`; với `move` → `GET /api/repo?path=<mới>` trả repo đó, `path=<cũ>` trả 404, ghi chú cũ vẫn đọc được qua `/api/state`.
  - "move is refused for a repo that has an origin".
  - "GET /api/repo needs exactly one of origin and path".
  - "an origin repo answers with no local_path and a path repo with an empty origin".
  - "enroll registers a git repo that has no remote under its folder name" và "--name overrides the folder name" (engine CLI).
  - "enroll --all also enrols the directory itself when it is a repo".
  - "enroll --all on the three-repo folder now enrols all three": sửa đúng khẳng định cũ của test "enroll --all registers three repos" (repo không có origin giờ được ghi danh, mã thoát 0) vì R29 đổi hành vi; các khẳng định khác của test đó giữ nguyên.
  - "session start in a path-enrolled repo injects the state block" và "a symlinked path to the repo resolves to the same repo" (plugin).
  - "the absolute path is not in the state block, the recall block or a submitted note" (R31).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-repos.test.ts tests/engine-enroll.test.ts tests/plugin-repo.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`, `docs/local-run.md`**: repo không có remote, `--name`, `--move`, và việc phải chạy `--move` sau khi dời thư mục hoặc sang máy mới.
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src engine plugin tests README.md docs && git commit -m "feat: enrol repos without a remote by their path"`. Thân commit ghi: khẳng định về repo không có origin trong `tests/engine-enroll.test.ts` đổi theo R29.

### Task 17: Thư mục không phải repo git

Theo spec R30, R31.

**Files:**
- Create: `engine/folder.ts`, `tests/engine-folder.test.ts`, `tests/plugin-folder.test.ts`
- Modify: `engine/config.ts`, `engine/build.ts`, `engine/enroll.ts`, `engine/run.ts`, `src/repos.ts`, `plugin/core/repo.ts`, `plugin/core/work.ts`, `plugin/core/render.ts`, `plugin/core/journal.ts`, `plugin/core/types.ts`, `plugin/core/events/session-start.ts`, `README.md`

**Interfaces:**
- Consumes: Task 16 (định danh theo đường dẫn); `collectGeneric`, `listTracked` (Task 2); `RepoContext`, `Journal`, `sessionWork`, `localStale` (Task 8, 9).
- Produces:
  - `type Conventions = "his-server" | "generic" | "folder"`; server chấp nhận `folder`.
  - `listFolderFiles(root: string, exclude: string[], max = 20000): string[]`: quét thư mục, bỏ qua mục khớp danh sách loại trừ và mọi thư mục có `.git` bên trong (repo con), đường dẫn tương đối dùng `/`, sắp xếp; vượt `max` thì dừng ở `max` file.
  - Index của quy ước `folder`: danh sách file và tài liệu `.md` như `generic`, `commits` rỗng, `commit` của index là chuỗi rỗng, `branch` rỗng.
  - `ctxhub-index enroll --repo <dir>` với `<dir>` không nằm trong repo git nào: ghi danh theo đường dẫn với quy ước `folder`. `<dir>` nằm trong một repo git → lỗi "thư mục nằm trong repo git <gốc>", không ghi gì. `--all` không tự ghi danh thư mục không có git.
  - `RepoContext` có thêm `git: boolean`. Với `git: false`: `branch` và `head` rỗng; `sessionWork` chỉ trả file trong `Journal.edited`, `commits` rỗng, `dirty` false; không gọi `git` ở bất kỳ hook nào.
  - `localStale` với `git: false`: `"<n> file đã đổi sau khi ghi chú"` khi có file của ghi chú có thời điểm sửa sau `created_at` của ghi chú, `"chưa file nào đổi sau khi ghi chú"` khi không có, `"không kiểm được ghi chú còn đúng không"` khi ghi chú không có file hoặc mọi file đã bị xoá.
  - Hook đầu phiên ở thư mục `folder`: index lại nền khi chưa có index hoặc lần index gần nhất đã quá 24 giờ.

- [x] **Step 1: Viết test thất bại**:
  - "listFolderFiles skips excluded entries, nested repos and stops at the cap".
  - "a folder index has files and markdown docs and no commits".
  - "enroll registers a non-git folder with the folder convention"; "a folder inside a git repo is refused and nothing is written".
  - "session start in an enrolled folder injects the state block and runs no git" (PATH giả có một `git` ghi lại mỗi lần bị gọi; file ghi lại phải rỗng).
  - "two files edited through the tool end up in the work-note of a folder": sửa 2 file, dừng lượt, viết ghi chú, dừng lượt → hub có ghi chú với đúng 2 file, `commit` rỗng.
  - "a new session in the folder shows the note, and a file changed after the note is reported": sửa một file sau khi ghi chú → khối trạng thái có `1 file đã đổi sau khi ghi chú`.
  - "the file hint in a folder shows the note once".
  - "session end in a folder submits an auto note for un-noted edits".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-folder.test.ts tests/plugin-folder.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`** (thư mục không có git: có gì, không có gì).
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine src plugin tests README.md && git commit -m "feat: memory for folders that are not git repos"`.

### Task 18: Repo đi theo file được chạm

Theo spec R25, R26, R28.

**Files:**
- Create: `plugin/core/session-index.ts`, `tests/plugin-multi-repo.test.ts`
- Modify: `plugin/core/repo.ts`, `plugin/core/events/tool.ts`, `plugin/core/events/prompt.ts`, `plugin/core/events/session-start.ts`, `tests/plugin-latency.test.ts`

**Interfaces:**
- Consumes: Task 16, 17; `resolveRepo`, `renderState`, `renderFileHint`, `updateJournal`, `ensureIndexJob` (Task 8–11).
- Produces:
  - `repoRootOf(file: string): string | null`: đi ngược từ thư mục chứa `file` (đã giải symlink) lên trên, trả thư mục đầu tiên có mục `.git` (file hoặc thư mục) hoặc có `.ctxhub/repo.json`; không chạy `git`; null khi tới gốc ổ đĩa.
  - `resolveRepo(dir)` nhận được cả gốc của thư mục `folder`.
  - Chỉ mục phiên: file `<config dir>/sessions/<session_id>.json` dạng `{ roots: { [root: string]: { touched_at: string; state_shown: boolean } } }`; `touchRepo(sessionId: string, root: string, now: Date): { first: boolean }`; `sessionRoots(sessionId: string): { root: string; touched_at: string }[]` (mới nhất trước); `markStateShown(sessionId, root)`. Ghi theo kiểu đọc lại rồi ghi nguyên tử, không `await` giữa đọc và ghi.
  - `onTool`: repo là `resolveRepo(repoRootOf(<file>))`, không phải thư mục mở phiên; nhật ký ghi ở repo đó. Lần đầu phiên chạm một repo khác repo của thư mục mở phiên: context trả về gồm khối trạng thái của repo đó (tối đa 4.096 byte, như đầu phiên, có dòng đường dẫn file ghi chú của repo đó) rồi tới gợi ý theo file nếu có; đồng thời gọi kiểm tra index nền của repo đó. Repo của thư mục mở phiên không nhận lại khối trạng thái.
  - `onPrompt`: khi thư mục mở phiên là repo hub biết thì như cũ; khi không thì tra `/api/recall` cho repo được chạm gần nhất trong `sessionRoots` (một lần gọi hub), dùng nhật ký của repo đó; chưa chạm repo nào thì trả null.
  - `onSessionStart`: ghi repo của thư mục mở phiên vào chỉ mục phiên với `state_shown: true`.

- [x] **Step 1: Viết test thất bại**:
  - "repoRootOf finds the nearest root: nested repo, folder root, none".
  - "a session in the parent folder journals each edit in the repo that holds the file": 2 repo con, sửa một file ở mỗi repo → mỗi nhật ký có đúng file của mình với đường dẫn tương đối theo gốc repo đó.
  - "the first touch of another repo injects its state block once": đọc file đầu trong repo con → context có khối trạng thái ≤ 4.096 byte; đọc file thứ hai cùng repo → không có khối trạng thái.
  - "the state block and the file hint come together on a first touch, each within its cap".
  - "a file in a nested repo belongs to the nested repo, not to the enrolled parent".
  - "a file outside every known root prints nothing and writes nothing".
  - "prompt recall in the parent folder searches the last touched repo, and nothing before any touch".
  - "a session opened inside a repo behaves as before" (không có khối trạng thái thứ hai cho chính repo đó).
  - Trong `tests/plugin-latency.test.ts` thêm: "p95 of the file hook from a parent folder is under 300 ms" (phiên ở thư mục cha, 30 lần chạm file ở repo đã chạm).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-multi-repo.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests && git commit -m "feat(plugin): the repo of a touched file, not of the session folder"`.

### Task 19: Ghi chú cho mọi repo phiên đã chạm

Theo spec R27.

**Files:**
- Modify: `plugin/core/events/stop.ts`, `plugin/core/events/session-end.ts`, `plugin/hooks/stop.ts`, `plugin/skills/note/SKILL.md`, `tests/plugin-multi-repo.test.ts`, `README.md`

**Interfaces:**
- Consumes: Task 18 (`sessionRoots`); `collectPendingNote`, `workNoteAsk`, `pendingNoteFile`, `runSessionEndJob` (Task 12).
- Produces:
  - `MAX_REPOS_PER_STOP = 5`.
  - `sessionRepos(cwd: string, sessionId: string): Promise<RepoContext[]>`: repo của thư mục mở phiên (nếu hub biết) rồi các repo trong `sessionRoots`, không trùng, mới nhất trước, tối đa `MAX_REPOS_PER_STOP`.
  - Hook dừng lượt: với mỗi repo của `sessionRepos` gọi `collectPendingNote`; khi `stop_hook_active` là false, gộp mọi repo có việc chưa ghi chú và tới hạn vào MỘT yêu cầu: mỗi repo một dòng gồm tên repo, số file, đường dẫn file ghi chú của repo đó; yêu cầu cho BA (logic cũ, theo thư mục mở phiên) vẫn gộp chung một `{"decision":"block"}`. `last_note_at` đặt riêng cho từng repo được nêu.
  - `runSessionEndJob(cwd, sessionId)`: chạy cho mọi repo trong `sessionRoots` và repo của thư mục mở phiên, không giới hạn 5.
  - Skill `note`: phiên chạm nhiều repo thì viết một file ghi chú cho mỗi repo, theo đường dẫn nêu trong khối trạng thái của repo đó hoặc trong yêu cầu của hook.

- [x] **Step 1: Viết test thất bại** (trong `tests/plugin-multi-repo.test.ts`):
  - "one stop asks once for two repos and names both note files".
  - "both notes are submitted on the next stop, each with its own files only".
  - "a seventh touched repo waits: one stop handles five repos, newest first".
  - "session end submits one auto note per touched repo".
  - "a stop in a session that touched nothing asks nothing".
  - "the work-note ask for two repos and the BA ask give one block".
  - "hub down: the stop hook exits 0 with empty stdout in under 2 s with five touched repos".
  - "existing stop tests still pass": Run `bun test tests/plugin-stop.test.ts tests/plugin-hooks.test.ts`.
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-multi-repo.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`** (làm việc ở thư mục cha chứa nhiều repo).
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests README.md && git commit -m "feat(plugin): work notes for every repo a session touched"`.

### Task 20: Các worktree của một repo không có remote dùng chung một định danh

Thêm 2026-11-17 từ finding #16 của review bổ sung (R2 phải đúng cả với repo không có remote). Hai trình bày khuyến nghị "định danh theo worktree chính"; Hai nhắn "làm tiếp đi em".

**Files:**
- Modify: `engine/enroll.ts`, `plugin/core/repo.ts`, `README.md`, `tests/engine-enroll.test.ts`, `tests/plugin-repo.test.ts`, `tests/plugin-multi-repo.test.ts`

**Interfaces:**
- Consumes: Task 16 (`local_path`, `enrollOne`, `resolveRepo`), `excludeFile` trong `plugin/core/repo.ts` (đọc `.git` dạng file, `gitdir`, `commondir` mà không chạy git).
- Produces:
  - Định danh theo đường dẫn của một repo git không có remote là thư mục gốc của worktree chính: thư mục chứa thư mục git chung (`git rev-parse --git-common-dir` ở engine; đọc `.git`/`commondir` ở plugin, không chạy tiến trình). Repo bare có worktree: chính thư mục git chung. Repo không phải worktree: như cũ (gốc repo).
  - `enroll --repo <worktree>` của một repo đã ghi danh theo đường dẫn: cập nhật cấu hình của repo đó (không tạo repo mới, không cần `--move`), và ghi `.ctxhub/repo.json` vào worktree đó với `local_path` là gốc worktree chính.
  - `resolveRepo` ở một worktree của repo không có remote: hỏi hub bằng `path=<gốc worktree chính>`; cache `repo.json` dùng được khi `local_path` bằng gốc worktree chính của thư mục đó.
  - Nhật ký phiên vẫn theo từng worktree (`<worktree>/.ctxhub/sessions/`); ghi chú mang nhánh của worktree đó.

- [x] **Step 1: Viết test thất bại**:
  - "a linked worktree of a remoteless repo enrols as the same repo" (engine): ghi danh repo chính rồi ghi danh worktree → hub có đúng một repo; `repo.json` của worktree có `local_path` của repo chính.
  - "enroll --all with a remoteless repo and its worktree gives one repo and exit 0".
  - "a session in a linked worktree of a remoteless repo gets the main repo's notes" (plugin): ghi chú nộp ở repo chính hiện trong khối trạng thái của worktree, cùng nhánh xếp trước.
  - "a worktree whose main repo is not enrolled stays silent".
  - "a copied folder of a remoteless repo is still a different repo" (bản sao độc lập có `.git` riêng không dùng chung).
  - "a parent-folder session that edits the main repo and its worktree files two notes on two branches of one repo" (multi-repo).
  - "the main-worktree lookup starts no process on the hot path" (đọc file, không gọi git; test độ trễ hiện có vẫn pass).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/engine-enroll.test.ts tests/plugin-repo.test.ts tests/plugin-multi-repo.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`** (worktree của repo không có remote dùng chung trí nhớ; bản sao độc lập thì không).
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add engine plugin tests README.md && git commit -m "feat: worktrees of a repo without a remote share one identity"`.

### Task 21: Lưu mục tri thức trên server

Bổ sung 2026-11-17 (2) theo spec R32, R33, R37 và phần trường `agent` của R39. Task 21–24 là lớp knowledge; Task 25–28 là Codex và Antigravity (R40).

**Files:**
- Create: `src/knowledge.ts`, `tests/server-knowledge.test.ts`
- Modify: `src/db.ts`, `src/mcp.ts`, `src/notes.ts`, `src/ingest.ts`, `tests/server-memory-http.test.ts` (chỉ thêm test, không sửa khẳng định cũ)

**Interfaces:**
- Consumes: `submissions`, `note_refs`, `redactLines` (engine/secrets), `requireRole`, `findProject`, `listRepos`.
- Produces:
  - `type KnowledgeKind = "decision" | "convention" | "fact" | "guide"`.
  - `type KnowledgeInput = { project: string; repo?: string; key?: string; kind: KnowledgeKind; title: string; body: string; refs?: { files?: string[]; features?: string[]; tickets?: string[] }; supersedes?: string; status?: "active" | "retired"; agent?: string }`.
  - `putKnowledge(db: Database, dataDir: string, user: AuthUser, input: KnowledgeInput): { key: string; version: number; created: boolean }`: vai `dev` hoặc `admin`; `title` 1–200 ký tự; `body` 1–2.000 ký tự (đếm theo code point); `key` khớp `^[a-z0-9][a-z0-9-]{0,63}$`, thiếu thì sinh từ tiêu đề (bỏ dấu tiếng Việt, chữ thường, khoảng trắng thành gạch ngang, cắt 64 ký tự); `repo` nếu có phải là repo đã ghi danh trong project; khoá duy nhất trong (project, repo) với mục của repo và trong (project) với mục của project. Ghi cùng khoá → phiên bản tăng 1, `created: false`. `supersedes` phải là khoá đang có trong cùng phạm vi, khác khoá của chính mục; mục bị thay thế chuyển trạng thái `superseded`. `status: "retired"` cho nghỉ mục đó (vẫn tạo phiên bản mới). Mỗi dòng của `title` và `body` qua `redactLines` trước khi lưu. Sai định dạng → `HttpError(422, "invalid_field:<tên>")` hoặc `missing_field:<tên>`; không ghi gì khi lỗi.
  - `type KnowledgeView = { key: string; kind: KnowledgeKind; title: string; body: string; repo?: string; status: "active" | "superseded" | "retired"; superseded_by?: string; version: number; updated_at: string; agent?: string; refs: { files: string[]; features: string[]; tickets: string[] }; source: Source }`.
  - `getKnowledge(db: Database, project: string, repo: string | undefined, key: string): (KnowledgeView & { versions: { version: number; updated_at: string; title: string; body: string; agent?: string }[] }) | null`.
  - Bảng mới `knowledge` (thêm bằng `CREATE TABLE IF NOT EXISTS`), mỗi phiên bản một dòng gắn với một `submissions` loại `knowledge`; tham chiếu ghi vào `note_refs`.
  - Tool `hub_submit` nhận thêm `kind: "knowledge"` cùng một đối tượng `knowledge` (các trường của `KnowledgeInput` trừ `project` lấy từ tham số sẵn có); số tool vẫn là 13.
  - Trường `agent?: string` (khớp `^[a-z0-9][a-z0-9-]{0,39}$`) trên `WorkNoteInput` và `KnowledgeInput`; lưu lại và trả ra trong view của ghi chú và của mục tri thức; thiếu thì không có trường này trong view.

- [x] **Step 1: Viết test thất bại**:
  - "put stores a decision for a repo and get returns it with refs".
  - "writing the same key again makes version 2 and keeps version 1 readable".
  - "a missing key is derived from a Vietnamese title": tiêu đề "Dùng PostgreSQL cho báo cáo" → khoá `dung-postgresql-cho-bao-cao`.
  - "the same key may exist once per repo and once for the project".
  - "supersedes marks the old item and must name an existing key in the same scope".
  - "retiring an item keeps its history".
  - "empty title, body over 2000 characters, bad key, bad kind and unknown repo are refused and nothing is written".
  - "a ba user cannot write knowledge".
  - "a password line in the body is redacted before it is stored" (dùng giá trị bịa).
  - "hub_submit with kind knowledge stores an item and tools/list still has 13 tools".
  - "a work note and a knowledge item keep the agent that wrote them; old notes have none".
  - "an existing database gets the knowledge table without losing data" (mở một db tạo bằng schema trước task này).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-knowledge.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): knowledge items with versions, supersede and retire"`.

### Task 22: Đọc mục tri thức qua truy vấn và tool sẵn có

Theo spec R35 (phần server), R36, R38.

**Files:**
- Modify: `src/queries/memory.ts`, `src/knowledge.ts`, `src/mcp.ts`, `src/api.ts`, `tests/server-knowledge.test.ts`, `tests/server-memory-queries.test.ts` (chỉ thêm test)

**Interfaces:**
- Consumes: Task 21; `repoState`, `fileHistory`, `recall` (Task 6); bảng `commits` cho dấu cũ/mới.
- Produces:
  - `type KnowledgeLine = { key: string; kind: KnowledgeKind; title: string; repo?: string; updated_at: string; source: Source }`.
  - `RepoStateView.knowledge: KnowledgeLine[]`: tối đa 5 mục `active`, mục của repo trước mục của project, trong mỗi nhóm mới cập nhật trước.
  - `FileView.knowledge: (KnowledgeLine & { first_line: string; stale?: string })[]`: mục `active` có tham chiếu tới file đó.
  - `recall` xét mục tri thức `active` của repo và của project theo cùng luật khớp rõ của ghi chú; mục tri thức đứng trước ghi chú công việc; `RecallItem` của mục tri thức có `kind: "knowledge"`, `title`, `body`, `key` dùng cho `exclude`; tổng vẫn tối đa 3 mục.
  - Dấu cũ/mới của mục có tham chiếu file, tính từ bảng `commits`: số commit chạm các file đó có ngày sau `updated_at` của mục; không có index thì "không kiểm được".
  - `hub_state`, `hub_file` trả thêm phần trên; `hub_search` tìm được mục tri thức mọi trạng thái, mục `superseded`/`retired` có nhãn trạng thái trong kết quả; `hub_get` với `source` của một mục tri thức trả nội dung đầy đủ và danh sách phiên bản.
  - `Source.kind` có thêm giá trị `"knowledge"`.

- [x] **Step 1: Viết test thất bại**:
  - "state lists at most five active items, repo items before project items, newest first".
  - "superseded and retired items are not in state, file or recall".
  - "file view lists the items that reference the file, with the first line of the body".
  - "recall puts a matching knowledge item before a matching note and honours exclude".
  - "a prompt that matches nothing clearly returns no knowledge item".
  - "an item with file refs reports the commits that touched those files since it was written".
  - "hub_search finds a superseded item and labels it"; "hub_get returns the body and both versions".
  - "items of another repo of the same project are not in this repo's state; project items are".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-knowledge.test.ts tests/server-memory-queries.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat(server): knowledge in state, file view, recall, search and get"`.

### Task 23: Plugin đưa và nhắc ghi mục tri thức

Theo spec R34, R35 (phần plugin), R36 (dấu cũ/mới tính trên máy), R39 (trường `agent`).

**Files:**
- Create: `plugin/skills/remember/SKILL.md`, `tests/plugin-knowledge.test.ts`
- Modify: `plugin/core/types.ts`, `plugin/core/render.ts`, `plugin/core/events/tool.ts`, `plugin/core/events/prompt.ts`, `plugin/core/events/stop.ts`, `plugin/skills/note/SKILL.md`, `plugin/.claude-plugin/plugin.json` (mô tả), `README.md`

**Interfaces:**
- Consumes: Task 22 (`RepoStateView.knowledge`, `FileView.knowledge`, `RecallItem` loại `knowledge`); `renderState`, `renderFileHint`, `renderRecall`, `capItems`, `localStale` (Task 9, 17); `noteBase` (Task 12); `AgentAdapter.id`.
- Produces:
  - `renderState`: sau các ghi chú công việc, một nhóm "Tri thức" tối đa 5 dòng, mỗi dòng `- [<loại>] <tiêu đề>` kèm dòng `source:`; không có nội dung. Khi vượt 4.096 byte, dòng tri thức bị bỏ trước ghi chú.
  - `renderFileHint`: mục tri thức tham chiếu file đứng trước ghi chú: loại, tiêu đề, dòng đầu nội dung, dấu cũ/mới (tính bằng `localStale` trên máy), `source:`; tổng tối đa 1.024 byte. `onTool` đưa gợi ý khi file có ghi chú công việc hoặc có mục tri thức.
  - `renderRecall`: mục tri thức hiện loại, tiêu đề, nội dung, `source:`; tổng tối đa 2.048 byte; khoá mục đã hiện ghi vào `journal.injected`.
  - Lời nhắc ghi chú khi dừng lượt có thêm đúng một dòng: quyết định hoặc quy ước dùng lâu dài thì ghi thành mục tri thức bằng `hub_submit` (loại `knowledge`).
  - Ghi chú do plugin nộp mang `agent` là `id` của adapter (`claude-code`).
  - Skill `remember`: hướng dẫn agent ghi một mục tri thức bằng `hub_submit` (chọn loại, đặt khoá ngắn, tiêu đề, nội dung tối đa 2.000 ký tự, phạm vi repo hoặc project, tham chiếu file), không trích nguyên văn hội thoại, không chép secret; nêu cách thay thế và cho nghỉ một mục.

- [x] **Step 1: Viết test thất bại**:
  - "the state block lists knowledge titles with sources and no bodies".
  - "knowledge lines are dropped before work notes when the block is full".
  - "the first touch of another repo shows that repo's knowledge titles" (phiên ở thư mục cha).
  - "a file with a knowledge item and no work note gets a hint once".
  - "the file hint puts the knowledge item before the note and stays within 1024 bytes".
  - "a prompt that names an item injects its body once in the session".
  - "the stop ask carries the knowledge line once, also when it names two repos".
  - "a note submitted by the plugin carries agent claude-code".
  - "the remember skill names hub_submit and the four kinds" (đọc file skill).
  - "p95 of the hooks is still under 300 ms with 50 knowledge items" (thêm vào `tests/plugin-latency.test.ts`).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/plugin-knowledge.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và cập nhật `README.md`** (mục tri thức: bốn loại, ghi thế nào, hiện ở đâu, thay thế và cho nghỉ).
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add plugin tests README.md && git commit -m "feat(plugin): knowledge in the state block, file hint, recall and the stop ask"`.

### Task 24: Tài liệu chuẩn dữ liệu

Theo spec R39.

**Files:**
- Create: `docs/data-format.md`, `src/format.ts`, `tests/data-format.test.ts`
- Modify: `src/server.ts` (hoặc `src/api.ts`), `README.md`

**Interfaces:**
- Consumes: bộ kiểm tra đầu vào của index (`isValidIndex`), ghi chú công việc (`ingestWorkNote`), mục tri thức (`putKnowledge`), ghi danh repo (`enrollRepo`).
- Produces:
  - `FORMAT_VERSION = "1"` trong `src/format.ts`; route mới `GET /api/format` (cùng xác thực với các route `/api` khác) trả `{ format_version, kinds }`. `GET /health` giữ nguyên `{ ok: true }` vì một khẳng định có sẵn ghim đúng thân đó (ruling Task 24).
  - `docs/data-format.md`: một mục cho mỗi loại dữ liệu hub nhận (index, ghi chú công việc, mục tri thức, ghi danh repo, tài liệu), mỗi mục một bảng trường (tên, kiểu, bắt buộc hay không, giới hạn), ghi rõ số phiên bản định dạng và quy tắc: không trường nào mang tên sự kiện hay tên tool của một agent; `agent` chỉ để biết nguồn.
  - `src/format.ts` xuất danh sách trường của từng loại (`FIELDS: Record<string, { name: string; required: boolean }[]>`), là nguồn duy nhất mà tài liệu được đối chiếu.

- [x] **Step 1: Viết test thất bại**:
  - "every field in docs/data-format.md is in FIELDS and every field in FIELDS is in the doc" (đọc bảng trong file tài liệu).
  - "a work note and a knowledge item built from FIELDS' required fields are accepted, and one with an unknown extra field is still accepted but the field is not stored".
  - "no field name contains an agent's event or tool name" (danh sách cấm: `SessionStart`, `UserPromptSubmit`, `PostToolUse`, `PreToolUse`, `Stop`, `SessionEnd`, `hook_event_name`, `tool_name`).
  - "GET /api/format reports format_version 1" (không có token thì bị từ chối; `/health` vẫn trả đúng `{ ok: true }`).
  - "a note written with agent codex is shown in a claude-code session's state block" (hook đầu phiên trên hub tạm).
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/data-format.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code và tài liệu.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Commit.** Run: `git add src docs tests README.md && git commit -m "docs: one agent-neutral data format, checked against the server"`.

### Task 25: Kiểm chứng hook và cấu hình của Codex CLI

Theo spec R40. Máy có `codex-cli 0.169.0`.

**Files:**
- Create: `scripts/hook-probe/codex/` (script thăm dò), mục "Codex CLI" trong `docs/hook-contract.md`

**Interfaces:**
- Produces: mục "Codex CLI <phiên bản>" trong `docs/hook-contract.md`, một bảng như của Claude Code, trả lời từng câu: (1) Codex có hook cho đầu phiên, mỗi prompt, sau khi dùng tool đọc/sửa file, khi dừng lượt, khi kết thúc phiên không; cấu hình ở đâu, định dạng stdin; (2) hook nào đưa được văn bản vào ngữ cảnh của model, bằng định dạng stdout nào; (3) hook dừng lượt có giữ agent làm tiếp được không; (4) thời gian tối đa của mỗi hook; (5) khai báo MCP server stdio ở đâu và theo định dạng nào; (6) file hướng dẫn và skill/prompt đặt ở đâu; (7) có `session_id` và thư mục làm việc trong dữ liệu hook không; (8) cách cài một gói cho Codex mà không sửa tay cấu hình của người dùng. Mỗi câu ghi: đạt hay không, bằng chứng (lệnh đã chạy, kết quả), hệ quả cho Task 26.

- [x] **Step 1: Đọc trợ giúp và tài liệu đi kèm bản cài** (`codex --help`, `codex <lệnh> --help`, file trong gói cài), không sửa `~/.codex` thật: mọi thử nghiệm dùng một thư mục cấu hình tạm (biến `CODEX_HOME`) và một repo tạm.
- [x] **Step 2: Viết script thăm dò và chạy.** Mỗi hook thăm dò ghi stdin nhận được vào một file trong thư mục tạm và in một chuỗi dấu hiệu riêng; một phiên `codex exec` ngắn trên repo tạm kiểm xem model có thấy chuỗi đó không. Expected: bảng 8 dòng có bằng chứng. Nếu `codex exec` không chạy được trong thư mục cấu hình tạm vì thiếu đăng nhập: dừng, ghi rõ, hỏi Hai trước khi dùng cấu hình thật.
- [x] **Step 3: Ghi mục "Codex CLI" vào `docs/hook-contract.md`** kèm danh sách phần tự động Codex có và không có.
- [x] **Step 4: Commit.** Run: `git add scripts docs && git commit -m "docs: verified Codex CLI hook and config contract"`.

### Task 26: Bộ chuyển và gói cài cho Codex

Theo spec R40 và kết quả Task 25.

**Files:**
- Create: `codex/` (gói cài: cấu hình MCP, hook nếu có, hướng dẫn, skill), `tests/codex-adapter.test.ts`
- Modify: `plugin/core/adapters.ts`, `plugin/hooks/hook.ts` (nếu cần), `README.md`, `docs/local-run.md`, `tests/plugin-adapters.test.ts` (đúng một khẳng định: bảng adapter không còn chỉ có `claude-code`)

**Interfaces:**
- Consumes: mục "Codex CLI" của `docs/hook-contract.md`; `AgentAdapter`; mọi handler trong `plugin/core/events/`; `plugin/bin/mcp-bridge.ts`.
- Produces:
  - `ADAPTERS["codex"]`: ánh xạ từng sự kiện Codex mà Task 25 xác nhận sang sự kiện chuẩn; sự kiện Codex không có thì không ánh xạ. Ghi chú do Codex nộp mang `agent: "codex"`.
  - `codex/`: khai báo MCP trỏ tới cầu nối stdio dùng chung (đọc địa chỉ và token từ thư mục cấu hình, R21); đăng ký hook gọi `hook.ts --agent codex` cho các sự kiện có; một đoạn hướng dẫn cho file hướng dẫn của Codex (gọi `hub_state` đầu phiên, nộp ghi chú bằng `hub_note` trước khi kết thúc, ghi mục tri thức bằng `hub_submit`) bù cho phần tự động Codex không có; lệnh cài và gỡ không ghi đè cấu hình sẵn có của người dùng.
  - README có bảng: Claude Code, Codex, Antigravity × (khối trạng thái đầu phiên, tra cứu theo prompt, gợi ý theo file, nhật ký sửa file, nhắc ghi chú khi dừng, ghi chú tự động cuối phiên, tool MCP).

- [x] **Step 1: Viết test thất bại**: mỗi sự kiện Task 25 xác nhận có một test chạy `hook.ts --agent codex` với stdin theo đúng mẫu đã ghi và kiểm đầu ra đúng định dạng Codex; "a note written through the codex adapter carries agent codex and is shown to a claude-code session"; "core/events still contain no agent event or tool names" (thêm tên sự kiện của Codex vào danh sách cấm); "installing the codex package into a temp config dir keeps an existing config entry"; "hub down: every codex hook exits 0 with empty stdout in under 2 s".
- [x] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/codex-adapter.test.ts`. Expected: FAIL.
- [x] **Step 3: Viết code, gói cài và tài liệu.**
- [x] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [x] **Step 5: Thử một phiên Codex thật trên repo tạm đã ghi danh vào hub tạm** (không dùng hub thật): đọc được ghi chú do Claude Code viết; ghi chú nó viết hiện ở phiên Claude Code. Ghi kết quả vào `docs/local-run.md`.
- [x] **Step 6: Commit.** Run: `git add codex plugin tests README.md docs && git commit -m "feat: Codex adapter and install package"`.

### Task 27: Kiểm chứng hook và cấu hình của Antigravity (`agy`)

Theo spec R40. Máy có `agy 1.5.9`.

**Files:**
- Create: `scripts/hook-probe/antigravity/`, mục "Antigravity" trong `docs/hook-contract.md`

**Interfaces:**
- Produces: mục "Antigravity <phiên bản>" trong `docs/hook-contract.md`, cùng 8 câu hỏi và cùng dạng bảng như Task 25.

- [ ] **Step 1: Đọc trợ giúp và tài liệu đi kèm bản cài** (`agy --help` và các lệnh con), không sửa cấu hình thật của Antigravity: thử nghiệm trong thư mục cấu hình tạm nếu `agy` cho phép; nếu không cho phép thì dừng, ghi rõ, hỏi Hai trước khi đụng cấu hình thật.
- [ ] **Step 2: Viết script thăm dò và chạy** như Task 25. Expected: bảng 8 dòng có bằng chứng.
- [ ] **Step 3: Ghi mục "Antigravity" vào `docs/hook-contract.md`.**
- [ ] **Step 4: Commit.** Run: `git add scripts docs && git commit -m "docs: verified Antigravity hook and config contract"`.

### Task 28: Bộ chuyển và gói cài cho Antigravity

Theo spec R40 và kết quả Task 27.

**Files:**
- Create: `antigravity/` (gói cài), `tests/antigravity-adapter.test.ts`
- Modify: `plugin/core/adapters.ts`, `README.md`, `docs/local-run.md`

**Interfaces:**
- Consumes: mục "Antigravity" của `docs/hook-contract.md`; như Task 26.
- Produces: `ADAPTERS["antigravity"]`, gói `antigravity/`, dòng Antigravity trong bảng của README; cùng quy tắc như Task 26 (ghi chú mang `agent: "antigravity"`; phần tự động nào không có thì bù bằng hướng dẫn và tool MCP).

- [ ] **Step 1: Viết test thất bại**: cùng bộ test như Task 26, cho adapter `antigravity`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/antigravity-adapter.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết code, gói cài và tài liệu.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Thử một phiên Antigravity thật trên repo tạm đã ghi danh vào hub tạm**; ghi kết quả vào `docs/local-run.md`.
- [ ] **Step 6: Commit.** Run: `git add antigravity plugin tests README.md docs && git commit -m "feat: Antigravity adapter and install package"`.
