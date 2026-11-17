# Plan: Context Hub hợp nhất, lát 0 và lát 1 (from spec.md 2026-11-18)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Có một bộ đo lặp lại được, và mọi câu trả lời của tool đọc trong hub gọn dưới 4.096 byte, tìm được tính năng theo từ khóa, để câu hỏi về code qua hub rẻ hơn tự grep.

**Architecture:** Bộ đo nằm ở `bench/` (bun, không thêm gói). Phần gọn câu trả lời làm ở lớp tool (`src/mcp.ts`) bằng một hàm phân trang dùng chung; các hàm truy vấn mà REST và hook cùng dùng (`repoState`, `fileHistory`, `recall`, `search`, `getFeature`, `listProjects`) giữ nguyên hình dạng. Tra tính năng theo từ khóa dùng một bảng văn bản tìm kiếm theo project, dựng khi nạp index và dựng bù khi mở cơ sở dữ liệu cũ.

**Tech Stack:** Bun, TypeScript, Hono, SQLite (FTS5), `@modelcontextprotocol/sdk`, zod.

**Spec:** `sdlc/changes/2026-11-18-hub-hop-nhat/spec.md`

## Global Constraints
- Runtime: Bun + TypeScript, không có bước build. Không thêm gói npm.
- `src` được import từ `engine`; chiều ngược lại thì không. `plugin/` không import gì ngoài `plugin/`.
- Dữ liệu runtime chỉ nằm dưới `CTXHUB_DATA`; test dùng thư mục tạm, không chạy trên dữ liệu thật, không nối tới hub thật ở 127.0.0.1:7777.
- Test đỏ thì sửa mã, không sửa hay xóa test. Ngoại lệ duy nhất, anh Hai đã cho phép ngày 2026-11-18: các khẳng định mâu thuẫn trực tiếp với R9, R12, R13, liệt kê đầy đủ ở mục "Khẳng định được phép đổi" dưới đây. Ngoài danh sách đó không đụng khẳng định cũ nào.
- Token chỉ lưu dạng hash; log tool ghi kích thước payload, không ghi nội dung.
- Không dùng `python`, `timeout`, `curl`, `wget`. Không đặt tên helper là `declare`.
- 13 tool, tên giữ nguyên; tool đọc mang `readOnlyHint: true`; giới hạn byte của hook (4.096, 2.048, 1.024) và p95 hook dưới 300 ms giữ nguyên.
- Câu hỏi và đáp án về repo của MedViet không vào repo này. Không tên chủ repo, email, token hay đường dẫn thư mục nhà trong file commit.
- Không task nào chạy `claude`, `codex` hay `agy` thật, trừ Task 18 do controller chạy.

### Khẳng định được phép đổi (đầy đủ)
- R12: `tests/server-http.test.ts` dòng 261–263 (lấy `source` từ `endpoints[0]` của `hub_feature` rồi gọi `hub_get`).
- R13: `tests/server-knowledge.test.ts` dòng 671, 673, 683–684, 693, 696 (đọc `source` từ kết quả `hub_search`); `tests/data-format.test.ts` dòng 439 (đưa kết quả `hub_search` vào danh sách `sources`).
- R9: không có. `listProjects` giữ nguyên; phần gọn làm ở lớp tool.
Số dòng là tại commit d98756f; task nào đổi khẳng định nào thì ghi lại nguyên văn trước và sau vào báo cáo của task.

## Review Focus
1. Dữ liệu đổi giữa hai lần gọi (index mới nộp giữa trang 1 và trang 2) → trang sau không lỗi, không lặp vô hạn; con trỏ cũ hoặc bị sửa tay trả lỗi có tên trường.
2. Một mục đơn lớn hơn 4.096 byte (ghi chú sáu phần dài, thân hàm dài) → được trả một mình kèm dấu hiệu bị cắt theo ký tự, không vượt trần, không cắt giữa ký tự nhiều byte.
3. Cơ sở dữ liệu đã có dữ liệu của anh Hai mở bằng mã mới → bảng tìm kiếm tính năng được dựng bù một lần, không mất gì, không dựng lại ở mỗi lần mở, không giữ khóa ghi khi không cần.
4. Từ khóa có ký tự đặc biệt của FTS (`"`, `*`, `:`, `(`) hoặc rất dài trong `hub_features` → không lỗi, không trả rác.
5. Câu trả lời vừa trong trần phải giữ đúng hình dạng cũ (mảng trần, hoặc đối tượng không có `more`); `hub_state` vẫn bằng `GET /api/state` khi nhỏ.

## Files that change

| File | Việc duy nhất của file |
|---|---|
| `bench/score.ts` (tạo) | Chấm một câu trả lời theo danh sách mục phải có |
| `bench/report.ts` (tạo) | Gom nhiều lượt chạy thành trung vị, nhỏ nhất, lớn nhất và in bảng |
| `bench/guard-git.ts` (tạo) | Hook trước tool: chỉ cho lệnh `git` chỉ đọc |
| `bench/configs.ts` (tạo) | Dòng lệnh của từng agent cho từng cấu hình |
| `bench/collect.ts` (tạo) | Đọc luồng JSON của Claude Code và Codex thành một bộ số chung |
| `bench/run.ts` (tạo) | Chạy câu hỏi × cấu hình × số lần, ghi kết quả thô |
| `bench/sample-questions.json`, `bench/README.md` (tạo) | Bộ câu hỏi mẫu trên `mini-his` và cách chạy |
| `src/reply.ts` (tạo) | Trần 4.096 byte, phân trang, con trỏ |
| `src/text.ts` (tạo) | Tách tên định danh thành từ; gấp dấu; dựng câu truy vấn FTS |
| `src/feature-search.ts` (tạo) | Bảng văn bản tìm kiếm của tính năng: dựng, dựng bù, tra |
| `src/ref.ts` (tạo) | Mã hóa và giải mã `ref`; dựng chuỗi `at` |
| `src/mcp.ts` (sửa) | Lớp tool: phân trang, hình dạng gọn, tham số mới, mô tả ngắn |
| `src/queries/code.ts` (sửa) | `listFeatures` tra theo bảng tìm kiếm; thêm `featureSummary`, `featureSection` |
| `src/queries/search.ts`, `src/queries/source.ts` (sửa) | `offset` cho tìm kiếm; `getSource` theo khoảng dòng và tự điền repo, nhánh, commit |
| `src/db.ts`, `src/ingest.ts`, `src/knowledge.ts`, `src/submissions.ts` (sửa) | Schema bảng mới; gọi dựng lại văn bản tìm kiếm ở mỗi nơi ghi |
| `plugin/skills/ask/SKILL.md`, `README.md`, `docs/data-format.md` (sửa) | Tài liệu theo hình dạng mới |
| `tests/bench-*.test.ts`, `tests/server-reply.test.ts`, `tests/server-text.test.ts`, `tests/server-feature-search.test.ts`, `tests/server-features-tool.test.ts`, `tests/server-ref.test.ts`, `tests/server-tools-size.test.ts`, `tests/server-read-caps.test.ts`, `tests/hub-synthetic.ts` (tạo) | Test mới và helper dựng hub tổng hợp |

## Order of work

### Task 1: Chấm điểm và bảng kết quả

**Files:**
- Create: `bench/score.ts`, `bench/report.ts`
- Test: `tests/bench-score.test.ts`, `tests/bench-report.test.ts`

**Interfaces:**
- Produces: `scoreAnswer(answer: string, expected: string[] | undefined): { score: number; found: string[]; missing: string[] } | { score: null }`; `type RunStats = { wallSeconds: number; rounds: number; inputTokens: number; cachedTokens: number; outputTokens: number; cost: number; costKind: "usd" | "tokens"; toolCalls: Record<string, number>; gitDenied: number; broken: boolean; answer: string }`; `summarize(values: number[]): { median: number; min: number; max: number }`; `renderTable(rows: { agent: string; config: string; question: string; runs: RunStats[]; scores: (number | null)[] }[]): string`.

- [ ] **Step 1: Viết test thất bại**: `scores the share of expected items present` (3 mục, câu trả lời có 2 → 2/3); `matches without regard to case or Vietnamese diacritics`; `a question without an answer key is not scored`; `median with min and max of an even and an odd count`; `the table prints "chưa chấm" for an unscored question`; `the table flags a broken run`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/bench-score.test.ts tests/bench-report.test.ts`. Expected: FAIL, không tìm thấy module.
- [ ] **Step 3: Viết `bench/score.ts` và `bench/report.ts`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/bench-score.test.ts tests/bench-report.test.ts && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add bench tests && git commit -m "feat(bench): score answers and print a summary table"`.

### Task 2: Hook chặn `git` ghi

**Files:**
- Create: `bench/guard-git.ts`
- Test: `tests/bench-guard.test.ts`

**Interfaces:**
- Produces: `decideBash(command: string): { allow: true } | { allow: false; reason: string }`; khi chạy như script, đọc JSON hook `PreToolUse` của Claude Code từ stdin và in quyết định từ chối theo đúng dạng ghi trong `docs/hook-contract.md` (mục Claude Code), còn lại thoát 0 không in gì.
- Lệnh con chỉ đọc: `log`, `show`, `diff`, `status`, `branch` (không kèm tham số tạo hay xóa), `ls-files`, `grep`, `blame`, `rev-parse`, `shortlog`, `describe`.

- [ ] **Step 1: Viết test thất bại**: `allows git log`; `allows git -C <path> log and git --no-pager -c k=v show`; `denies git -C <path> push`; `denies a write hidden after && ; | or inside $( )`; `denies git branch -D`; `leaves a command without git alone`; `the script prints a deny decision for a write and nothing for a read`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/bench-guard.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết `bench/guard-git.ts`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/bench-guard.test.ts && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add bench tests && git commit -m "feat(bench): read-only git guard hook"`.

### Task 3: Cấu hình và đọc luồng kết quả

**Files:**
- Create: `bench/configs.ts`, `bench/collect.ts`
- Test: `tests/bench-configs.test.ts`, `tests/bench-collect.test.ts`

**Interfaces:**
- Consumes: đường dẫn `bench/guard-git.ts` (Task 2); `RunStats` (Task 1).
- Produces: `type Agent = "claude" | "codex"`; `type ConfigName = "none" | "hub" | "real"`; `buildCommand(agent: Agent, config: ConfigName, question: string, opts: { cwd: string; hubPlugin: string; extraPlugins: string[]; settingsFile: string; model?: string }): { cmd: string[]; env: Record<string, string> }`; `parseClaudeStream(text: string): RunStats`; `parseCodexStream(text: string): RunStats`.
- Cờ đã kiểm ngày 2026-11-18 (xem `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/bench.ts` và `ask.ts`): Claude Code `-p <q> --setting-sources "" --output-format stream-json --verbose --no-session-persistence --model <m> --disallowedTools Edit Write NotebookEdit Agent --allowedTools … --plugin-dir <dir> --settings <file>` với biến môi trường `ENABLE_CLAUDEAI_MCP_SERVERS=false`; Codex `exec -s read-only -C <dir> --json --ephemeral <q>`. Chi phí Claude = `total_cost_usd`; chi phí Codex = `input_tokens − cached_input_tokens + output_tokens`. Số vòng của Codex = số mục `reasoning` cộng `agent_message` (ghi rõ trong bảng).

- [ ] **Step 1: Viết test thất bại**: `every claude configuration switches off user settings and claude.ai connectors`; `none loads no plugin, hub loads only the hub plugin, real loads hub plus the extra plugins`; `claude gets the git guard as a pre-tool hook and cannot edit`; `Bash is allowed for git and the read-only shell commands only`; `codex runs in its read-only sandbox`; `claude cost is the reported dollars`; `codex cost is uncached input plus output, cached tokens kept separately`; `tool calls are counted by tool name for both agents`; `a denied read-only git command marks the run broken`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/bench-configs.test.ts tests/bench-collect.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết `bench/configs.ts` và `bench/collect.ts`.** Tên trường tool trong mục `mcp_tool_call` của Codex là `server` và `tool` (đã thấy trong luồng thật ngày 2026-11-18).
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/bench-configs.test.ts tests/bench-collect.test.ts && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add bench tests && git commit -m "feat(bench): agent command lines and stream parsing"`.

### Task 4: Bộ chạy và bộ câu hỏi mẫu

**Files:**
- Create: `bench/run.ts`, `bench/sample-questions.json`, `bench/README.md`
- Test: `tests/bench-run.test.ts`

**Interfaces:**
- Consumes: Task 1–3.
- Produces: `type Question = { key: string; text: string; expected?: string[] }`; `loadQuestions(path: string): Question[]`; `runBench(opts: { questionsFile: string; outDir: string; cwd: string; runs?: number; agents: Agent[]; configs: ConfigName[]; spawn?: (cmd: string[], env: Record<string, string>, cwd: string) => Promise<{ stdout: string; code: number; seconds: number }> }): Promise<string>` (trả bảng); dòng lệnh `bun bench/run.ts --questions <file> --out <dir> --cwd <dir> [--runs 3] [--agents claude,codex] [--configs none,hub,real]`.
- `bench/sample-questions.json`: ba câu trên `tests/fixtures/mini-his` với đáp án `POST api/M02F00720/CUPrescription`, `GET api/M02F00720/GetPrescription`, `M02_Prescription`, `GET api/IAMF40030/GetUsers`.

- [ ] **Step 1: Viết test thất bại** (dùng `spawn` giả in luồng mẫu): `reads questions from a file outside the repository`; `runs every question the asked number of times for each agent and configuration`; `writes the raw output of each run under the output directory`; `the default number of runs is 3`; `the table has one row per agent, configuration and question`; `the sample question file parses and every question has an answer key`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/bench-run.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết `bench/run.ts`, file câu hỏi mẫu và `bench/README.md`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test tests/bench-run.test.ts && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add bench tests && git commit -m "feat(bench): runner and sample question set"`.

### Task 5: Trần câu trả lời, phân trang, con trỏ

**Files:**
- Create: `src/reply.ts`, `tests/hub-synthetic.ts`
- Modify: `src/mcp.ts` (`resultCount`)
- Test: `tests/server-reply.test.ts`

**Interfaces:**
- Produces: `MAX_REPLY_BYTES = 4096`; `type More = { tool: string; args: Record<string, unknown> }`; `encodeCursor(tool: string, start: number): string`; `decodeCursor(tool: string, cursor: string | undefined): number` (ném `HttpError(422, "invalid_field:cursor")`); `pageItems<T>(items: T[], call: { tool: string; args: Record<string, unknown> }, start?: number): T[] | { items: T[]; more?: More; truncated?: true }`; `pageObject<T extends object>(base: T, lists: Record<string, unknown[]>, call: { tool: string; args: Record<string, unknown> }, start?: number): T & { more?: More }`; `cutText(text: string, maxBytes: number): string` (cắt theo ký tự).
- Quy tắc: vừa trong trần thì trả đúng mảng hoặc đối tượng cũ, không thêm khóa. Không vừa thì mảng thành `{ items, more }`, đối tượng thêm khóa `more`. Một mục đơn lớn hơn trần được trả một mình, các trường văn bản dài bị cắt bằng `cutText`, kèm `truncated: true`. `more.args` là tham số cũ cộng `cursor`.
- `resultCount` đếm `items` của dạng `{ items, more }`.
- `tests/hub-synthetic.ts`: `syntheticHub(opts: { features?: number; endpointsPerFeature?: number; repos?: number; branchesPerRepo?: number }): { db: Database; app: ReturnType<typeof createApp>; token: string; call: (name: string, args?: object) => Promise<{ data: any; isError: boolean; text: string }> }` (dựng mới, theo mẫu `syntheticIndex` ở `tests/server-queries.test.ts`; không sửa file test cũ).

- [ ] **Step 1: Viết test thất bại**: `a list that fits is returned as the plain list`; `a reply never exceeds 4096 bytes of JSON`; `no item is cut`; `more holds the same tool and arguments plus a cursor`; `two pages in a row neither repeat nor skip an item`; `a cursor made for another tool is refused naming the field`; `a cursor that was tampered with is refused naming the field`; `Vietnamese text is counted in bytes, not characters`; `one item larger than the cap comes alone, cut on a character boundary, marked truncated`; `an object that fits gains no key`; `resultCount counts the items of a paged reply`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-reply.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết `src/reply.ts`, `tests/hub-synthetic.ts`, sửa `resultCount`.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: reply cap, paging and cursors for read tools"`.

### Task 6: Mốc kích thước khai báo tool và `hub_projects` gọn

**Files:**
- Modify: `src/mcp.ts` (`hub_projects`)
- Test: `tests/server-tools-size.test.ts`

**Interfaces:**
- Consumes: `pageItems` (Task 5); `listProjects` hiện có, không đổi.
- Produces: `hub_projects` nhận `repo?: string` và `cursor?: string`. Không có `repo`: `{ slug, name, default_branch, repos: string[] }[]` (tên repo không lặp). Có `repo`: các nhánh của repo đó `{ repo, branch, commit, submitted_at, divergent, warnings }[]`.
- Spec R9 nói chi tiết một repo lấy bằng `hub_state`, nhưng `hub_state` không liệt kê nhánh và phải giữ bằng `GET /api/state`; vì vậy danh sách nhánh lấy bằng `hub_projects` kèm `repo` (Claude quyết).
- `tests/server-tools-size.test.ts` ghi `BASELINE_BYTES = 15722` (đo tại commit d98756f bằng `Buffer.byteLength(JSON.stringify(result.tools))`) và khẳng định `bytes <= 0.7 * BASELINE_BYTES`, đặt trong `test.todo` cho tới Task 16; test thứ hai chạy ngay: 13 tên tool không đổi.

- [ ] **Step 1: Viết test thất bại**: `hub_projects lists each repo name once, without per-branch detail`; `a hub with 23 repos on 37 branches answers in under 1500 bytes`; `hub_projects with a repo lists its branches without a source object`; `an unknown repo gives an empty answer with a reason`; `the 13 tool names are unchanged`; `test.todo: tool declarations are at least 30% smaller than 15722 bytes`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-tools-size.test.ts`. Expected: FAIL ở ba test `hub_projects`.
- [ ] **Step 3: Sửa `hub_projects` trong `src/mcp.ts`.** Dòng trong `INSTRUCTIONS` nhắc "xem hub_projects" để lấy commit và ngày đổi thành `hub_state`; giữ 11 dòng và các cụm từ test đang ghim.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS, 1 todo.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_projects answers with repo names; branches on request"`.

### Task 7: Tách từ và bảng tìm kiếm tính năng

**Files:**
- Create: `src/text.ts`, `src/feature-search.ts`
- Modify: `src/db.ts` (schema, gọi `ensureFeatureSearch` cuối `openDb`), `src/ingest.ts` (`record()`)
- Test: `tests/server-text.test.ts`, `tests/server-feature-search.test.ts`

**Interfaces:**
- Produces (`src/text.ts`): `splitIdentifier(s: string): string[]` (`AddPrescription` → `["add","prescription"]`; `M02F00720Controller` → `["m02f00720","controller"]`; `CUPrescription` → `["cu","prescription"]`; gạch dưới và gạch ngang là chỗ tách); `foldText(s: string): string` (dùng `fold` của `src/queries/common.ts`); `ftsTerms(query: string): string | null` (từng từ đã gấp dấu, đặt trong ngoặc kép, nối bằng OR; rỗng thì `null`).
- Produces (`src/feature-search.ts`): bảng `feature_search(id INTEGER PRIMARY KEY, project_id, code, text, UNIQUE(project_id, code))` và `feature_search_fts(text)` cùng rowid; `rebuildFeatureSearch(db: Database, projectId: number, codes?: string[]): void`; `ensureFeatureSearch(db: Database): void` (không có gì thiếu thì trả về mà không mở giao dịch ghi; theo mẫu `ensureKnowledgeChunks`); `searchFeatureCodes(db: Database, projectId: number, query: string): { code: string; score: number }[]`.
- Văn bản của một tính năng, đã gấp dấu: mã, module, tên controller và method đã tách từ, các đoạn của route, tên handler và request đã tách từ, tên bảng của entity gắn với tính năng, tiêu đề (`heading`) của các đoạn tài liệu mang mã đó. `src/feature-search.ts` không import `src/db.ts`.

- [ ] **Step 1: Viết test thất bại**: bốn test tách từ nêu trên; `text with and without Vietnamese diacritics folds to the same string, đ included`; `a query of punctuation only gives null`; `quotes, stars, colons and brackets in a query do not break the search`; `ingesting an index builds search text for each of its features`; `"prescription" finds M02F00720 on mini-his through its endpoint and handler names`; `"chi dinh" finds M02F00720 through its document title`; `a database from before the table gets it on open, without re-indexing`; `opening twice rebuilds nothing`; `a project's features do not appear in another project's search`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-text.test.ts tests/server-feature-search.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết code.** Nếu lấy tên entity qua `tableLinks` làm test độ trễ hoặc test quy mô chậm đi rõ rệt, bỏ tên entity khỏi văn bản và ghi lại trong báo cáo.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: per-feature search text, built on ingest and backfilled on open"`.

### Task 8: Tên gọi tính năng và giữ văn bản tìm kiếm đúng

**Files:**
- Modify: `src/knowledge.ts` (`putKnowledge`), `src/ingest.ts` (`ingestDocument`), `src/submissions.ts` (`deleteSubmission`), `src/feature-search.ts`
- Test: `tests/server-feature-search.test.ts`

**Interfaces:**
- Consumes: `rebuildFeatureSearch` (Task 7).
- Produces: văn bản của tính năng gồm thêm tiêu đề của mọi mục tri thức đang active, phiên bản mới nhất, có `refs.features` chứa mã đó (so mã không phân biệt hoa thường); `featureNames(db: Database, projectId: number, code: string): { title: string; agent?: string; updated_at: string }[]`.

- [ ] **Step 1: Viết test thất bại**: `a knowledge item that references a feature makes its title find the feature`; `two items by two agents with two titles both find it`; `featureNames returns each title with its agent and time`; `a superseded item stops matching and its successor matches`; `a retired item stops matching`; `a lower-case code in refs still attaches`; `a newly submitted document that carries the code adds its heading`; `deleting the submission removes its name`; `a name set on one project does not find a feature of another`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-feature-search.test.ts`. Expected: FAIL ở các test mới.
- [ ] **Step 3: Viết code**: gọi `rebuildFeatureSearch` cho đúng các mã bị ảnh hưởng tại ba nơi ghi.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: a feature is found by the names knowledge items give it"`.

### Task 9: `hub_features` tra theo từ khóa, có phân trang

**Files:**
- Modify: `src/queries/code.ts` (`listFeatures`), `src/mcp.ts` (`hub_features`)
- Test: `tests/server-features-tool.test.ts`

**Interfaces:**
- Consumes: `searchFeatureCodes`, `featureNames` (Task 7, 8); `pageItems` (Task 5); `syntheticHub` (Task 5).
- Produces: `listFeatures(db, project, opts)` giữ chữ ký và vẫn trả đủ danh sách; khi có `query`, thứ tự theo điểm của `searchFeatureCodes`, và phép lọc cũ theo mã và tên vẫn chạy để không mất kết quả nào trước đây có. Ở lớp tool, mỗi mục là `{ code, module?, name?, names?: string[], counts }` (không có `source`), `hub_features` nhận thêm `cursor?`.

- [ ] **Step 1: Viết test thất bại**: `"prescription" returns M02F00720 among the first five`; `"kê đơn" finds nothing before a name exists and finds the feature after`; `"ke don" without diacritics finds the Vietnamese name`; `a code query still works`; `no query keeps the order by code`; `300 features come in pages of at most 4096 bytes that together hold each feature once`; `items carry no source object`; `an empty answer still gives a reason`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-features-tool.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS (test 300 tính năng ở `tests/server-queries.test.ts` vẫn xanh).
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_features finds a feature by keyword and pages its list"`.

### Task 10: `ref` và `hub_get` theo `ref`

**Files:**
- Create: `src/ref.ts`
- Modify: `src/mcp.ts` (`hub_get`), `src/queries/source.ts` (`getSource`)
- Test: `tests/server-ref.test.ts`

**Interfaces:**
- Produces: `encodeRef(s: Source): string` (dạng `<chữ cái loại>.<submission_id>.<dòng hoặc 0>.<file mã hóa base64url>`); `decodeRef(ref: string): Source` (ném `HttpError(422, "invalid_field:ref")`); `atOf(s: Source): string` (code: `<repo>@<7 ký tự commit>:<file>:<dòng>`; tài liệu: `<file>#<dòng>`; ghi chú: `note:<repo>`; commit: `<repo>@<7 ký tự>`; tri thức: `knowledge:<key>`); `getSource` điền `repo`, `branch`, `commit` từ dòng submission khi nguồn không mang; `hub_get` nhận đúng một trong `ref` hoặc `source`.

- [ ] **Step 1: Viết test thất bại**: `a ref round-trips for code, doc, note, commit and knowledge sources`; `at reads as repo@commit:file:line for code and has a short form for each other kind`; `hub_get with a ref returns the same text as with the source object`; `hub_get still accepts the old source object`; `hub_get with both or neither is refused naming the field`; `a ref to a deleted submission gives an empty answer with a reason`; `a malformed ref is refused naming the field`; `meta of a ref lookup carries repo, branch and commit`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-ref.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: short source refs; hub_get reads by ref"`.

### Task 11: Kết quả `hub_search` gọn

**Files:**
- Modify: `src/mcp.ts` (`hub_search`), `docs/data-format.md` (bảng `search-hit`), `tests/server-knowledge.test.ts` (dòng 671, 673, 683–684, 693, 696), `tests/data-format.test.ts` (dòng 439)
- Test: `tests/server-ref.test.ts`

**Interfaces:**
- Consumes: `encodeRef`, `atOf` (Task 10); `pageItems` (Task 5). `search()` không đổi (vẫn trả `source`, vẫn tối đa `SEARCH_MAX` = 20).
- Produces: mỗi kết quả của tool `hub_search` là `{ kind, title, snippet, score, ref, at, status? }`; `hub_search` nhận `cursor?`; phân trang trong 20 kết quả đầu.
- Đổi khẳng định (được phép): ở các dòng nêu trên, `hit.source` thành nguồn giải từ `hit.ref` (`decodeRef`), `hub_get({ source })` thành `hub_get({ ref })`; ở `tests/data-format.test.ts` dòng 439 bỏ `...hits` khỏi danh sách `sources`. Trong `docs/data-format.md`, hàng `source` của bảng `search-hit` thành hai hàng `ref` và `at`; không thêm bảng cấp `###` mới.

- [ ] **Step 1: Viết test thất bại**: `a search hit carries ref and at and no source object`; `hub_get with the ref of a hit returns its text, for each kind of hit`; `twenty hits come in pages of at most 4096 bytes that follow the ranking`; `a limit above 20 is still capped at 20`; `a knowledge hit keeps its status`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-ref.test.ts`. Expected: FAIL ở các test mới.
- [ ] **Step 3: Viết code, sửa các khẳng định được phép, sửa tài liệu.** Ghi nguyên văn trước và sau của từng khẳng định vào báo cáo.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests docs && git commit -m "feat: hub_search hits carry a short ref instead of a source object"`.

### Task 12: `hub_feature` trả tóm tắt trước

**Files:**
- Modify: `src/queries/code.ts`, `src/mcp.ts` (`hub_feature`), `tests/server-http.test.ts` (dòng 261–263)
- Test: `tests/server-features-tool.test.ts`

**Interfaces:**
- Consumes: `pageItems`, `pageObject` (Task 5); `encodeRef` (Task 10); `featureNames` (Task 8). `getFeature` không đổi.
- Produces: `type FeatureSection = "endpoints" | "handlers" | "services" | "entities" | "migrations" | "tests" | "reports" | "docs" | "commits"`; `featureSummary(db, project, code, branch?): { feature: { code, module?, name?, names?: string[] }; repos: { repo: string; branch: string; other_branches: string[] }[]; endpoints: { verb: string; route: string }[]; counts: Record<Exclude<FeatureSection, "endpoints">, number>; sections: FeatureSection[] } | Empty`; `featureSection(db, project, code, section: FeatureSection, branch?): { ref: string; at: string; title: string; text?: string }[] | Empty`; tool `hub_feature` nhận `section?` và `cursor?`.
- Chọn nhánh cho mỗi repo: nhánh được hỏi; nếu không có thì nhánh mặc định của project; nếu repo không có nhánh đó thì nhánh nộp gần nhất (đây là cách `selectStates` đang làm). `other_branches` là các nhánh khác của repo đó có cùng mã tính năng.
- Endpoint trong bản tóm tắt chỉ có verb và đường dẫn (44 endpoint kèm `ref` sẽ vượt trần); `ref` của từng endpoint nằm ở `section: "endpoints"`.
- Đổi khẳng định (được phép): `tests/server-http.test.ts` dòng 261–263 lấy `ref` của endpoint đầu từ `hub_feature` với `section: "endpoints"` rồi gọi `hub_get({ ref })`, thay cho `hub_get({ source: r.data.endpoints[0].source })`.

- [ ] **Step 1: Viết test thất bại**: `the summary of a feature with 17 endpoints holds all of them in one reply under 4096 bytes`; `a feature with 44 endpoints fits in one reply`; `counts equal the lengths getFeature returns`; `a feature present on three branches of one repo is answered from one branch and names the other two`; `the branch asked for wins, then the project default, then the latest`; `each section pages under 4096 bytes and covers every row once`; `a doc section row carries a ref that hub_get resolves`; `an unknown section is refused naming the field`; `names given by knowledge items appear in the summary`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-features-tool.test.ts`. Expected: FAIL ở các test mới.
- [ ] **Step 3: Viết code, sửa khẳng định được phép.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_feature answers with a summary; sections on request"`.

### Task 13: Trần cho `hub_symbol` và `hub_impact`

**Files:**
- Modify: `src/mcp.ts`
- Test: `tests/server-read-caps.test.ts`

**Interfaces:**
- Consumes: `pageObject`, `encodeRef`, `atOf` (Task 5, 10). `getSymbol`, `impact` không đổi.
- Produces: `hub_symbol` và `hub_impact` nhận `cursor?`; các danh sách bên trong (`candidates`, `callers`, `callees`, `notes`; `symbols`, `endpoints`, `features` của từng mức) được xếp vào trang theo thứ tự hiện có; các khóa cấp trên (`reason`, `resolution`, `target`, `feature`) có mặt ở mọi trang; mỗi mục mang `ref` và `at` thay cho `source`; thân hàm (`body`) không nằm trong câu trả lời của `hub_symbol`, lấy bằng `hub_get`.

- [ ] **Step 1: Viết test thất bại**: `a symbol with 200 callers is answered in pages under 4096 bytes that cover each caller once`; `an ambiguous name with many candidates is paged and keeps reason "ambiguous" on each page`; `impact pages keep target and resolution and cover each level's symbols once`; `a small answer has no more key`; `the symbol body is fetched with hub_get by its ref`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-read-caps.test.ts`. Expected: FAIL.
- [ ] **Step 3: Viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_symbol and hub_impact answer within the reply cap"`.

### Task 14: Trần cho `hub_timeline`, `hub_state`, `hub_file`

**Files:**
- Modify: `src/mcp.ts`
- Test: `tests/server-read-caps.test.ts`

**Interfaces:**
- Consumes: `pageObject`, `cutText` (Task 5). `timeline`, `repoState`, `fileHistory` không đổi.
- Produces: ba tool nhận `cursor?`. Khi vừa trong trần, câu trả lời y hệt hiện nay (`hub_state` bằng `GET /api/state`). Khi không vừa: các danh sách được xếp theo thứ tự khóa hiện có (`hub_timeline`: `submissions` rồi `commits`; `hub_state`: `notes`, `knowledge`, `unwritten`; `hub_file`: `notes`, `knowledge`, `commits`, `features`, `symbols`), mục nguyên vẹn, kèm `more`.

- [ ] **Step 1: Viết test thất bại**: `a small state is byte-for-byte what GET /api/state returns`; `a state with three long notes comes in pages and no note is cut unless it alone exceeds the cap`; `one note larger than the cap comes alone, marked truncated`; `a timeline cursor continues from submissions into commits without repeating`; `hub_file pages its commits and symbols`; `every page of the three tools is at most 4096 bytes`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-read-caps.test.ts`. Expected: FAIL ở các test mới.
- [ ] **Step 3: Viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS (`tests/server-memory-http.test.ts` vẫn xanh).
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_timeline, hub_state and hub_file answer within the reply cap"`.

### Task 15: `hub_get` theo khoảng dòng

**Files:**
- Modify: `src/mcp.ts` (`hub_get`), `src/queries/source.ts`
- Test: `tests/server-ref.test.ts`

**Interfaces:**
- Consumes: `cutText`, `MAX_REPLY_BYTES` (Task 5); `hub_get` theo `ref` (Task 10).
- Produces: `hub_get` nhận `from_line?: number` (bắt đầu từ 1, tính trong văn bản của nguồn) và `cursor?`; trả các dòng nguyên vẹn vừa trong trần; `meta` thêm `from_line`, `to_line`, `total_lines`; còn dòng thì `more` chỉ tới dòng kế. Một dòng dài hơn trần được cắt theo ký tự, kèm `truncated: true`.

- [ ] **Step 1: Viết test thất bại**: `a source that fits is returned whole with no more key`; `a long source comes in line ranges that join back to the original text`; `from_line starts the answer at that line`; `meta carries the range and the total`; `a from_line past the end gives an empty answer with a reason`; `one line longer than the cap is cut on a character boundary and marked truncated`; `status, superseded_by and versions of a knowledge source stay on the first page`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-ref.test.ts`. Expected: FAIL ở các test mới.
- [ ] **Step 3: Viết code.**
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS.
- [ ] **Step 5: Commit.** Run: `git add src tests && git commit -m "feat: hub_get reads a source by line range within the reply cap"`.

### Task 16: Mô tả tool ngắn và tài liệu

**Files:**
- Modify: `src/mcp.ts` (mô tả, `EMPTY_HINT`, `INSTRUCTIONS`), `plugin/skills/ask/SKILL.md`, `README.md` (bảng tool), `docs/data-format.md` (văn xuôi về `more`, `ref`, `at`), `tests/server-tools-size.test.ts` (bỏ `todo`)
- Test: `tests/server-tools-size.test.ts`, `tests/server-read-caps.test.ts`

**Interfaces:**
- Consumes: mọi tham số mới của Task 6–15.
- Produces: `tools/list` nhỏ hơn hoặc bằng 11.005 byte (70% của 15.722). Giữ các cụm từ test đang ghim: "ambiguous", "candidates", "notes" trong mô tả `hub_symbol`; "hub chưa có thông tin này" trong mọi tool đọc; `INSTRUCTIONS` đúng 11 dòng với "hub chưa có thông tin này", "Gợi ý task cho dev", "resolution: by-name", "có thể", "hub_features", "hub_state", "hub_file", "hub_note". Mô tả nói: câu trả lời tối đa khoảng 4 KB, còn nữa thì gọi lại đúng `more`; tra tính năng bằng `hub_features` rồi `hub_feature`; đọc nguồn bằng `hub_get` với `ref`.

- [ ] **Step 1: Bỏ `todo` ở test kích thước; viết thêm test thất bại** `an empty answer of each read tool gives a reason`.
- [ ] **Step 2: Chạy, thấy thất bại.** Run: `bun test tests/server-tools-size.test.ts`. Expected: FAIL, kích thước lớn hơn 11.005 byte.
- [ ] **Step 3: Rút gọn mô tả và sửa tài liệu.** `plugin/` đang chạy trong phiên Claude Code của anh Hai: chỉ sửa file skill, không để file dở dang.
- [ ] **Step 4: Chạy, thấy pass.** Run: `bun test && bunx tsc --noEmit`. Expected: PASS, không còn todo.
- [ ] **Step 5: Commit.** Run: `git add src tests plugin README.md docs && git commit -m "docs: shorter tool descriptions; replies, refs and paging documented"`.

### Task 17: Kiểm cuối trong repo

**Files:**
- Test: `tests/server-read-caps.test.ts`

**Interfaces:**
- Consumes: mọi task trước.

- [ ] **Step 1: Viết test**: `every read tool on a large synthetic hub answers within 4096 bytes, first page and following pages`; `following more from the first page to the last visits every item once, for each list tool`; `the tool log stores sizes, not the cursor or ref contents beyond their bytes`; `every read tool is still marked read-only and all 13 tools are present`.
- [ ] **Step 2: Chạy.** Run: `bun test tests/server-read-caps.test.ts`. Expected: PASS; test nào đỏ thì sửa mã ở tool tương ứng.
- [ ] **Step 3: Chạy toàn bộ.** Run: `bun test && bunx tsc --noEmit && bun test tests/plugin-latency.test.ts`. Expected: PASS; dán output vào báo cáo.
- [ ] **Step 4: Commit.** Run: `git add tests src && git commit -m "test: every read tool stays within the reply cap"`.

### Task 18: Đo thật trên máy anh Hai (R18)

Do controller chạy, không giao subagent. Dùng tài khoản Claude và Codex của anh Hai (đã cho phép ngày 2026-11-18: 3 cấu hình, 5 câu, 3 lần, 2 agent).

**Files:**
- Create (ngoài repo): file câu hỏi và đáp án của MedViet; thư mục kết quả thô.
- Modify: `sdlc/changes/2026-11-18-hub-hop-nhat/progress.md` (bảng kết quả).

**Interfaces:**
- Consumes: `bun bench/run.ts` (Task 4); hub thật chạy mã của nhánh này.

- [ ] **Step 1: Lập file câu hỏi ngoài repo**: 5 câu đã dùng ngày 2026-11-18; đáp án cho câu "API kê đơn" là 17 endpoint của `M02F00720` lấy từ hub; đáp án câu "ảnh hưởng" là bản nháp, ghi rõ chưa được anh Hai xác nhận.
- [ ] **Step 2: Khởi động lại hub thật với mã của nhánh này và kiểm `/health`.**
- [ ] **Step 3: Chạy.** Run: `bun bench/run.ts --questions <file ngoài repo> --out <thư mục ngoài repo> --cwd ~/MedViet --runs 3 --agents claude,codex --configs none,hub,real`. Expected: bảng đủ 30 hàng, không lượt nào bị đánh dấu hỏng.
- [ ] **Step 4: Đối chiếu R18** và ghi vào progress.md: với Codex có hub ở câu "API kê đơn": điểm đúng, số lần gọi hub (trung vị), chi phí so với không hub; với Claude Code ở cấu hình thật: số câu trả lời của hub bị thay bằng con trỏ của context-mode (phải là 0). Không đạt thì ghi nguyên số đo, không sửa đích.

## Risks
- **Con trỏ và dữ liệu đổi giữa hai lần gọi**: con trỏ là vị trí trong một thứ tự ổn định; index mới nộp giữa chừng có thể làm lệch một mục. Chấp nhận, miễn không lỗi và không lặp vô hạn (Review Focus 1).
- **Tên entity trong văn bản tìm kiếm** cần `tableLinks`, là phép quét mọi thân hàm; có thể chậm trên index thật. Task 7 cho phép bỏ phần này.
- **Đích 30% của `tools/list`** phải đạt trong khi schema thêm tham số (`cursor`, `section`, `ref`, `from_line`, `repo`); nếu rút mô tả không đủ, Task 16 dừng và báo, không bỏ cụm từ test đang ghim.
- **Ngưỡng 4.096 byte** đo trên chuỗi JSON của kết quả; context-mode có thể đo trên chuỗi đã bọc. Task 18 kiểm điều này; nếu vẫn bị thay, hạ `MAX_REPLY_BYTES` là một dòng sửa.
- **Hub của anh Hai và các bản đã cài cho Codex, Antigravity** chạy mã ở worktree `agent-memory-hub`; nhánh này làm ở worktree riêng nên chúng không đổi cho tới Task 18 Step 2.
- **Hai commit 1b52932 và 03b0395** trên nhánh gốc chưa qua review toàn range; review của change này gộp chúng vào phạm vi.

## Proof
- R1: `tests/bench-run.test.ts` ("runs every question the asked number of times…", "the default number of runs is 3"); `bun bench/run.ts` ở Task 18.
- R2: `tests/bench-configs.test.ts` ("none loads no plugin, hub loads only the hub plugin, real loads hub plus the extra plugins").
- R3: `tests/bench-guard.test.ts`; `tests/bench-collect.test.ts` ("a denied read-only git command marks the run broken"); `tests/bench-report.test.ts` ("the table flags a broken run").
- R4: `tests/bench-score.test.ts`; `tests/bench-report.test.ts` ("…prints "chưa chấm"…").
- R5: `tests/bench-collect.test.ts` (hai test chi phí); `tests/bench-report.test.ts` (trung vị).
- R6: `tests/bench-run.test.ts` ("reads questions from a file outside the repository", "the sample question file parses…").
- R7: `tests/bench-run.test.ts` ("writes the raw output of each run…").
- R8: `tests/server-reply.test.ts`; `tests/server-read-caps.test.ts` ("every read tool on a large synthetic hub answers within 4096 bytes…").
- R9: `tests/server-tools-size.test.ts` (ba test `hub_projects`).
- R10: `tests/server-text.test.ts`; `tests/server-feature-search.test.ts`; `tests/server-features-tool.test.ts` (""prescription" returns M02F00720 among the first five").
- R11: `tests/server-feature-search.test.ts` (các test tên gọi); `tests/server-features-tool.test.ts` (""kê đơn" finds nothing before a name exists and finds the feature after").
- R12: `tests/server-features-tool.test.ts` (các test tóm tắt và phần).
- R13: `tests/server-ref.test.ts`.
- R14: `tests/server-read-caps.test.ts` (Task 13, 14); `tests/server-ref.test.ts` (Task 15).
- R15: `tests/server-read-caps.test.ts` ("an empty answer of each read tool gives a reason").
- R16: `tests/server-tools-size.test.ts`.
- R17: `bun test` toàn bộ; `tests/server-tool-annotations.test.ts`; `tests/plugin-latency.test.ts`; `tests/server-read-caps.test.ts` (log tool).
- R18: bảng của Task 18 trong progress.md.
