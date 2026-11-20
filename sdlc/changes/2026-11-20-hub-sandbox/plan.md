# Plan: Hộp cách ly output trong Context Hub (from spec.md 2026-11-20)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Claude Code chỉ cần plugin hub để giữ output lớn ngoài ngữ cảnh: lệnh và file lớn chạy trong hộp cách ly, output gốc cất ở máy dev, agent nhận phần cần và tra lại được.

**Architecture:** Cầu nối MCP của plugin (`plugin/bin/mcp-bridge.ts`) tự phục vụ hai tool cục bộ `hub_run`, `hub_find_output` cạnh các tool chuyển tiếp tới server; kho là SQLite FTS5 dưới thư mục cấu hình plugin. Hook `PreToolUse` mới chặn các lệnh chắc chắn ra output lớn và trả lời gọi `hub_run` điền sẵn; `PostToolUse` chỉ thay output nơi Claude Code cho phép (theo kết quả Task 1). Server chỉ nhận số đo kích thước qua một route REST mới ghi vào bảng `usage`.

**Tech Stack:** Bun + TypeScript, `bun:sqlite` (FTS5), Hono (server), hook Claude Code 2.1.329.

**Spec:** `sdlc/changes/2026-11-20-hub-sandbox/spec.md`

## Global Constraints

- Chỉ làm cho Claude Code. Codex và Antigravity giữ nguyên hành vi hiện tại. (R1)
- Output thô không bao giờ gửi lên server. (R6)
- Mọi nội dung vào kho đi qua bộ che secret trước khi lưu; không đọc hay cất `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*`. (R8)
- `hub` vẫn `readOnlyHint: true`; `hub_run` không mang `readOnlyHint`. (R10)
- p95 của `PreToolUse` và `PostToolUse` dưới 300 ms; hook lỗi thì cho lệnh đi qua và thoát 0. (R11)
- Viết lại từ đầu, không chép mã context-mode (Elastic License 2.0). (R12)
- Câu trả lời của `hub_run`, `hub_find_output` và con trỏ không vượt 4.096 byte (tính trên chuỗi JSON gửi agent).
- `plugin/` không import npm package hay file ngoài `plugin/` (bộ che secret nạp lúc chạy qua `engineModule("secrets")` như mã hiện có).
- Dữ liệu runtime và test dùng thư mục tạm (`CTXHUB_CONFIG_DIR`, `CTXHUB_DATA`); không chạy trên `~/.config/ctxhub` hay `./data` thật.
- Không dùng `python`, `timeout`, `curl`, `wget` trong mã và test; không đặt tên helper `declare`.
- Test đỏ thì sửa code, không sửa hay xóa test.

## Review Focus

1. Lệnh có giới hạn output (`bun test 2>&1 | tail -20`, `cat big.log | grep ERR`, `head -n 50 x.json`) → chạy thẳng, không bị chặn.
2. Hub tắt hoặc chưa có cấu hình → `hub_run`, `hub_find_output` vẫn chạy (kho cục bộ), chỉ bỏ gửi số đo.
3. Output chứa secret (chuỗi kết nối, token) → kho chỉ giữ bản đã che; bộ che không nạp được thì không cất gì và trả phần đầu/cuối đã cắt.
4. Hai phiên ghi kho cùng lúc → không lỗi `database is locked` làm hỏng tool (WAL + busy_timeout).
5. Read ảnh/PDF/file nhị phân/file mã nguồn lớn → luôn cho qua; Read file log lớn có `offset`/`limit` → cho qua.

## Files that change

| File | Việc |
|---|---|
| `scripts/hook-probe/` (thêm kịch bản) | Thử ba điều của Task 1 trên Claude Code |
| `docs/hook-contract.md` | Ghi kết quả thử Task 1 |
| `plugin/core/sandbox-config.ts` (mới) | Quyết hộp cách ly bật hay tắt cho một thư mục |
| `plugin/core/output-store.ts` (mới) | Kho SQLite FTS5: cất, tìm, dọn |
| `plugin/core/sandbox-run.ts` (mới) | Chạy lệnh/đọc file, cất output, chọn đoạn trả agent |
| `plugin/core/local-tools.ts` (mới) | Schema và xử lý `hub_run`, `hub_find_output` |
| `plugin/bin/mcp-bridge.ts` | Chặn `tools/call` cục bộ, gộp `tools/list`, chạy khi hub tắt |
| `src/api.ts` | Route `POST /api/usage` nhận số đo kích thước |
| `plugin/core/sandbox-policy.ts` (mới) | Quyết định chặn trước cho một lời gọi tool (thuần, chỉ `stat`) |
| `plugin/core/adapters.ts`, `plugin/hooks/hook.ts`, `plugin/hooks/hooks.json`, `plugin/core/events/sandbox.ts` (mới) | Nối `PreToolUse`/`PostToolUse` của hộp cách ly |
| `src/admin.ts` | `init` thêm `hub_run` vào danh sách cho phép của Claude Code |
| `bench/configs.ts`, `bench/README.md` | Cho phép `hub_run` trong bộ đo; câu hỏi có output test dài |
| `AGENTS.md`, `docs/local-run.md` | Luật hook mới, dữ liệu cục bộ, công tắc |
| `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json` | Version 0.3.0 |
| `tests/plugin-sandbox-*.test.ts`, `tests/server-usage-route.test.ts`, `tests/plugin-latency.test.ts` | Test |

## Order of work

### Task 1: Thử hợp đồng hook của Claude Code (controller chạy)

**Files:**
- Create: `scripts/hook-probe/sandbox/` (hook trả lời theo biến `PROBE_MODE`)
- Modify: `docs/hook-contract.md` (thêm 3 hàng vào bảng Claude Code)

**Interfaces:**
- Consumes: probe sẵn có `scripts/hook-probe/probe.ts`, `echo-mcp.ts`
- Produces: ba kết luận ghi trong `docs/hook-contract.md`, mỗi kết luận "đạt"/"không": (a) `PreToolUse` `permissionDecision:"deny"` + `permissionDecisionReason` tới model; (b) `PostToolUse` `updatedMCPToolOutput` thay output tool MCP, và có cách nào thay output Bash/Read không; (c) `Read` có `offset`/`limit` thỏa điều kiện đọc trước khi `Edit`.

- [x] **Step 1: Viết hook probe**: `PROBE_MODE=deny` trả `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"PROBE-DENY-7391"}}` cho Bash; `PROBE_MODE=replace` trả `{"hookSpecificOutput":{"hookEventName":"PostToolUse","updatedMCPToolOutput":"PROBE-REPLACE-7391"}}` cho tool `probe_echo` và thử cùng trường cho Bash.
- [x] **Step 2: Chạy ba lần trong repo git tạm**

Run: `PROBE_MODE=deny claude -p "Chạy lệnh echo hi bằng Bash rồi nói nguyên văn lý do nếu bị từ chối" --plugin-dir scripts/hook-probe/sandbox --output-format json` (tương tự cho `replace`, và một lần "Read file 300 dòng với offset 1 limit 20 rồi Edit dòng 5")
Expected: JSON kết quả; ghi model có nhắc `PROBE-DENY-7391` / `PROBE-REPLACE-7391` không, Edit có bị từ chối vì chưa đọc không.

- [x] **Step 3: Ghi ba hàng vào `docs/hook-contract.md`** theo định dạng bảng sẵn có (mục, kết quả, bằng chứng, hệ quả).
- [x] **Step 4: Ruling vào ledger**: nếu (b) chỉ đạt cho MCP thì Task 8 chỉ thay output tool MCP bên thứ ba; nếu (a) không đạt thì dừng (lý do d) và báo Hai; nếu (c) không đạt thì giữ miễn chặn file mã nguồn như spec.
- [x] **Step 5: Commit**

Run: `git add scripts/hook-probe/sandbox docs/hook-contract.md && git commit -m "docs(hook-contract): sandbox probes"`
Expected: một commit

### Task 2: Công tắc hộp cách ly

**Files:**
- Create: `plugin/core/sandbox-config.ts`
- Test: `tests/plugin-sandbox-config.test.ts`

**Interfaces:**
- Consumes: `rootOfDir(dir: string): string | null` từ `plugin/core/repo.ts`
- Produces: `sandboxMode(cwd: string, env?: Record<string, string | undefined>, home?: string): "on" | "off"`; `RAW_PREFIX = "CTXHUB_RAW=1 "`; `isRaw(command: string): boolean`

Thứ tự quyết: `CTXHUB_SANDBOX=0` → off; `CTXHUB_SANDBOX=force` → on; `ctxhub.json` ở gốc repo có `"sandbox": false` → off; context-mode bật (khóa bắt đầu `context-mode@` có giá trị `true` trong `enabledPlugins` của `<home>/.claude/settings.json`, `<root>/.claude/settings.json` hoặc `<root>/.claude/settings.local.json`) → off; còn lại → on. File không đọc được hay JSON hỏng thì bỏ qua file đó.

- [x] **Step 1: Viết test**

```ts
test("CTXHUB_SANDBOX=0 turns it off", () => expect(sandboxMode(repo, { CTXHUB_SANDBOX: "0" }, home)).toBe("off"));
test("ctxhub.json sandbox:false turns it off for that repo", () => { writeJson(join(repo, "ctxhub.json"), { sandbox: false }); expect(sandboxMode(repo, {}, home)).toBe("off"); });
test("context-mode enabled in user settings stands the sandbox down", () => { writeJson(join(home, ".claude/settings.json"), { enabledPlugins: { "context-mode@context-mode": true } }); expect(sandboxMode(repo, {}, home)).toBe("off"); });
test("CTXHUB_SANDBOX=force wins over context-mode", () => expect(sandboxMode(repo, { CTXHUB_SANDBOX: "force" }, home)).toBe("on"));
test("context-mode present but false does not count", () => { writeJson(join(home, ".claude/settings.json"), { enabledPlugins: { "context-mode@context-mode": false } }); expect(sandboxMode(repo, {}, home)).toBe("on"); });
test("broken settings JSON is ignored", () => { writeFileSync(join(home, ".claude/settings.json"), "{"); expect(sandboxMode(repo, {}, home)).toBe("on"); });
test("isRaw sees the prefix only at the start", () => { expect(isRaw("CTXHUB_RAW=1 bun test")).toBe(true); expect(isRaw("echo CTXHUB_RAW=1 bun test")).toBe(false); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-config.test.ts` — Expected: FAIL, module không tồn tại
- [x] **Step 3: Viết `sandboxMode`, `isRaw` trong `plugin/core/sandbox-config.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-sandbox-config.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/sandbox-config.ts tests/plugin-sandbox-config.test.ts && git commit -m "feat(plugin): sandbox switches"` — Expected: một commit

### Task 3: Kho output cục bộ

**Files:**
- Create: `plugin/core/output-store.ts`
- Test: `tests/plugin-sandbox-store.test.ts`

**Interfaces:**
- Consumes: `configDir(): string` từ `plugin/core/config.ts`; `engineModule<T>(name)` (nạp `engine/secrets.ts`, dùng `redactLines`)
- Produces:
  - `STORE_CHUNK_BYTES = 4096`, `STORE_MAX_BYTES = 500 * 1024 * 1024`, `STORE_KEEP_DAYS = 7`
  - `openStore(dir = join(configDir(), "sandbox")): OutputStore`
  - `OutputStore.put(o: { session: string; label: string; text: string }): Promise<{ id: string; bytes: number; chunks: number } | null>` — null khi bộ che secret không nạp được (không cất gì)
  - `OutputStore.find(q: string, opts?: { id?: string; cursor?: string; maxBytes?: number }): { hits: { id: string; label: string; seq: number; text: string }[]; next?: string }`
  - `OutputStore.chunk(id: string, seq: number): string | null`
  - `OutputStore.cleanup(now?: number): { removed: number }`
  - `OutputStore.close(): void`

Lược đồ: bảng `outputs(id, session, label, bytes, created_at)`, bảng `chunks(output_id, seq, text)`, hai bảng FTS5 trên `chunks.text`: `tokenize='porter unicode61'` cho từ ngữ và `tokenize='trigram'` cho mảnh tên/đường dẫn. Cắt đoạn theo dòng, mỗi đoạn ≤ 4.096 byte (dòng dài hơn thì cắt cứng). `journal_mode=WAL`, `busy_timeout=2000`. `cleanup` xóa output có `created_at` cũ hơn 7 ngày, rồi xóa cũ nhất trước tới khi tổng `bytes` ≤ 500 MB; `put` gọi `cleanup` khi tổng vượt trần. File DB tạo với quyền 0600.

- [x] **Step 1: Viết test**

```ts
test("put masks secrets before storing", async () => { const r = await store.put({ session: "s", label: "env", text: "Password=hunter2secret;\nok" }); expect(store.chunk(r!.id, 0)).not.toContain("hunter2secret"); });
test("put cuts into chunks of at most 4096 bytes on line boundaries", async () => { const r = await store.put({ session: "s", label: "log", text: "x".repeat(100) + "\n" .repeat(1) + ("line\n").repeat(3000) }); for (let i = 0; i < r!.chunks; i++) expect(Buffer.byteLength(store.chunk(r!.id, i)!)).toBeLessThanOrEqual(4096); });
test("find matches words and path fragments", async () => { await store.put({ session: "s", label: "t", text: "FAIL tests/order-cancel.test.ts\nTimeoutError at step 3" }); expect(store.find("TimeoutError").hits.length).toBe(1); expect(store.find("order-canc").hits.length).toBe(1); });
test("find pages with a cursor and stays under maxBytes", async () => { /* 30 matching chunks */ const p1 = store.find("needle", { maxBytes: 4096 }); expect(JSON.stringify(p1).length).toBeLessThanOrEqual(4096); expect(p1.next).toBeDefined(); });
test("cleanup drops outputs older than 7 days", async () => { /* put, then cleanup(now + 8 days) */ expect(store.cleanup(Date.now() + 8 * 86_400_000).removed).toBe(1); });
test("put returns null and stores nothing when the masker cannot load", async () => { /* CTXHUB_CONFIG_DIR config without install_dir */ expect(await bare.put({ session: "s", label: "x", text: "a" })).toBeNull(); });
test("two stores on one file write concurrently without throwing", async () => { await Promise.all([a.put(big), b.put(big)]); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-store.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `plugin/core/output-store.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-sandbox-store.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/output-store.ts tests/plugin-sandbox-store.test.ts && git commit -m "feat(plugin): local output store"` — Expected: một commit

### Task 4: Chạy lệnh và đọc file trong hộp cách ly

**Files:**
- Create: `plugin/core/sandbox-run.ts`
- Test: `tests/plugin-sandbox-run.test.ts`

**Interfaces:**
- Consumes: `OutputStore` từ Task 3; `sensitivePath`-tương đương: export mới `isSensitivePath(path: string): boolean` và `isSensitiveCommand(command: string): boolean` từ `plugin/core/session-log.ts` (đổi hai hàm nội bộ sẵn có thành export, không đổi logic)
- Produces:
  - `RUN_REPLY_BYTES = 4096`, `RUN_TIMEOUT_MS = 120_000`
  - `runInSandbox(o: { store: OutputStore; session: string; cwd: string; command?: string; path?: string; intent?: string }): Promise<RunReply>`
  - `type RunReply = { id?: string; exit_code?: number; bytes: number; stored: boolean; excerpt: string; more?: string }`

Hành vi: đúng một trong `command`/`path`, không thì lỗi `"cần đúng một trong command hoặc path"`. Lệnh/đường dẫn nhạy cảm → lỗi `"từ chối: file chứa secret"`, không chạy. Lệnh chạy bằng `Bun.spawn(["/bin/sh", "-c", command], { cwd })`, gộp stdout+stderr, hết `RUN_TIMEOUT_MS` thì dừng cả nhóm tiến trình và ghi `exit_code: 124`. `path` đọc file văn bản; file nhị phân (NUL trong 512 byte đầu) → lỗi `"file nhị phân: dùng Read"`. Output ≤ 4.096 byte → trả nguyên, không cất. Lớn hơn → cất vào kho, `excerpt` gồm (theo thứ tự, tới khi đủ `RUN_REPLY_BYTES` trên toàn `RunReply` dạng JSON): các đoạn khớp `intent` (qua `store.find(intent, { id })`), nếu không có `intent` hoặc không khớp thì 20 dòng đầu, các dòng có `error|fail|exception|panic` (không phân biệt hoa thường, tối đa 20), 20 dòng cuối; `more` = `"hub_find_output({\"q\":\"…\",\"id\":\"<id>\"})"`. Kho trả null (không che được) → `stored: false`, excerpt vẫn chọn như trên từ text đã cắt, không cất.

- [x] **Step 1: Viết test**

```ts
test("small output comes back whole and is not stored", async () => { const r = await runInSandbox({ store, session: "s", cwd, command: "echo hi" }); expect(r).toMatchObject({ exit_code: 0, stored: false, excerpt: "hi\n" }); });
test("large output is stored and the reply stays under 4096 bytes", async () => { const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 50000" }); expect(r.stored).toBe(true); expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096); expect(r.more).toContain(r.id!); });
test("intent picks matching lines", async () => { const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 50000; echo 'FAIL order-cancel'", intent: "order-cancel" }); expect(r.excerpt).toContain("FAIL order-cancel"); });
test("error lines are kept without an intent", async () => { const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 30000; echo 'Error: boom'; seq 1 30000" }); expect(r.excerpt).toContain("Error: boom"); });
test("exit code is reported", async () => expect((await runInSandbox({ store, session: "s", cwd, command: "exit 3" })).exit_code).toBe(3));
test("secret files are refused", async () => { await expect(runInSandbox({ store, session: "s", cwd, path: ".env" })).rejects.toThrow("từ chối: file chứa secret"); await expect(runInSandbox({ store, session: "s", cwd, command: "cat id_rsa" })).rejects.toThrow("từ chối"); });
test("binary path is refused", async () => { writeFileSync(join(cwd, "a.bin"), Buffer.from([0, 1, 2])); await expect(runInSandbox({ store, session: "s", cwd, path: "a.bin" })).rejects.toThrow("file nhị phân"); });
test("both or neither of command/path is an error", async () => { await expect(runInSandbox({ store, session: "s", cwd })).rejects.toThrow("cần đúng một"); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-run.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `runInSandbox` trong `plugin/core/sandbox-run.ts`; export `isSensitivePath`, `isSensitiveCommand` trong `session-log.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-sandbox-run.test.ts tests/plugin-session-log*.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/sandbox-run.ts plugin/core/session-log.ts tests/plugin-sandbox-run.test.ts && git commit -m "feat(plugin): run commands in the sandbox"` — Expected: một commit

### Task 5: Route số đo trên server

**Files:**
- Modify: `src/api.ts` (đăng ký route cạnh các route hook sẵn có)
- Test: `tests/server-usage-route.test.ts`

**Interfaces:**
- Consumes: `recordUsage(db, u: UsageRecord)` từ `src/usage.ts`
- Produces: `POST /api/usage` (bearer token như các route hook), thân `{ tool: "hub_run" | "hub_find_output" | "hook_deny" | "hook_replace"; served: number; source: number }`, trả `{ ok: true }`; trường khác bị bỏ qua, không ghi.

- [x] **Step 1: Viết test**

```ts
test("records sizes for the caller", async () => { const r = await post("/api/usage", { tool: "hub_run", served: 900, source: 120000 }, token); expect(r.status).toBe(200); expect(db.query("SELECT tool, served_bytes, source_bytes FROM usage").all()).toEqual([{ tool: "hub_run", served_bytes: 900, source_bytes: 120000 }]); });
test("rejects unknown tool names and non-integer sizes with 400", async () => { expect((await post("/api/usage", { tool: "x", served: 1, source: 1 }, token)).status).toBe(400); expect((await post("/api/usage", { tool: "hub_run", served: -1, source: 1 }, token)).status).toBe(400); });
test("extra fields such as text are never stored", async () => { await post("/api/usage", { tool: "hub_run", served: 1, source: 2, text: "SECRET" }, token); expect(JSON.stringify(db.query("SELECT * FROM usage").all())).not.toContain("SECRET"); });
test("needs a token", async () => expect((await post("/api/usage", { tool: "hub_run", served: 1, source: 1 })).status).toBe(401));
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/server-usage-route.test.ts` — Expected: FAIL (404)
- [x] **Step 3: Thêm route trong `src/api.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/server-usage-route.test.ts tests/server-*.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add src/api.ts tests/server-usage-route.test.ts && git commit -m "feat(server): usage sizes route"` — Expected: một commit

### Task 6: Tool cục bộ trong cầu nối MCP

**Files:**
- Create: `plugin/core/local-tools.ts`
- Modify: `plugin/bin/mcp-bridge.ts`
- Test: `tests/plugin-bridge.test.ts` (thêm test), `tests/plugin-sandbox-tools.test.ts`

**Interfaces:**
- Consumes: `runInSandbox`, `RunReply` (Task 4); `openStore` (Task 3); `POST /api/usage` (Task 5)
- Produces:
  - `LOCAL_TOOLS: { name: "hub_run" | "hub_find_output"; description: string; inputSchema: object; annotations?: object }[]` — `hub_run` input `{ command?: string; path?: string; intent?: string }`, không có `readOnlyHint`; `hub_find_output` input `{ q: string; id?: string; cursor?: string }`, `annotations: { readOnlyHint: true }`
  - `callLocalTool(name: string, args: unknown, ctx: { cwd: string; session: string }): Promise<{ content: { type: "text"; text: string }[]; isError?: boolean }>`
  - `reportUsage(tool: string, served: number, source: number): void` — gửi `POST /api/usage` khi có cấu hình và token, không chờ, lỗi thì bỏ, không xếp hàng.

Cầu nối: `tools/call` có `params.name` thuộc `LOCAL_TOOLS` → xử lý tại chỗ (không gọi `ensureServer`); `tools/list` → chuyển tiếp rồi nối `LOCAL_TOOLS` vào `result.tools`; hub không tới được hoặc chưa cấu hình → `tools/list` trả riêng `LOCAL_TOOLS`, `initialize` trả `{ protocolVersion: <của request>, capabilities: { tools: {} }, serverInfo: { name: "context-hub", version: "0.3.0" } }`. Các method khác giữ như cũ. `cwd` = `process.cwd()` của cầu nối; `session` = `CLAUDE_SESSION_ID` nếu có, không thì một id ngẫu nhiên mỗi lần cầu nối khởi động. Mô tả `hub_run` (tiếng Việt, ngắn): dùng cho lệnh build/test, tải web, file log/dữ liệu lớn; output đầy đủ được cất, chỉ trả phần cần; ghi `intent` là điều cần tìm.

- [x] **Step 1: Viết test**

```ts
test("tools/list merges local tools with the hub's", async () => { const tools = await listTools(bridgeWithHub); expect(tools.map((t) => t.name)).toEqual(expect.arrayContaining(["hub", "hub_run", "hub_find_output"])); });
test("hub_run has no readOnlyHint and hub_find_output has one", () => { expect(LOCAL_TOOLS.find((t) => t.name === "hub_run")!.annotations?.readOnlyHint).toBeUndefined(); expect(LOCAL_TOOLS.find((t) => t.name === "hub_find_output")!.annotations).toEqual({ readOnlyHint: true }); });
test("with the hub down, initialize and tools/list still answer with local tools", async () => { const b = bridge({ server_url: "http://127.0.0.1:1" }); expect((await rpc(b, "initialize")).result.serverInfo.name).toBe("context-hub"); expect((await listTools(b)).map((t) => t.name)).toEqual(["hub_run", "hub_find_output"]); });
test("hub_run call is served locally and never reaches the hub", async () => { const r = await call(bridgeWithHub, "hub_run", { command: "echo hi" }); expect(r.result.content[0].text).toContain("hi"); expect(hubSaw("tools/call")).toBe(0); });
test("hub_find_output finds what hub_run stored", async () => { await call(b, "hub_run", { command: "seq 1 40000; echo needle-77" }); expect((await call(b, "hub_find_output", { q: "needle-77" })).result.content[0].text).toContain("needle-77"); });
test("usage sizes are posted, never text", async () => { await call(bridgeWithHub, "hub_run", { command: "seq 1 40000" }); expect(hubUsageBodies()[0]).toEqual({ tool: "hub_run", served: expect.any(Number), source: expect.any(Number) }); });
test("a refused secret path comes back as isError, not a crash", async () => { expect((await call(b, "hub_run", { path: ".env" })).result.isError).toBe(true); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-tools.test.ts tests/plugin-bridge.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `plugin/core/local-tools.ts` và sửa `mcp-bridge.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-sandbox-tools.test.ts tests/plugin-bridge.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/local-tools.ts plugin/bin/mcp-bridge.ts tests/plugin-sandbox-tools.test.ts tests/plugin-bridge.test.ts && git commit -m "feat(plugin): hub_run and hub_find_output in the bridge"` — Expected: một commit

### Task 7: Quyết định chặn trước

**Files:**
- Create: `plugin/core/sandbox-policy.ts`
- Test: `tests/plugin-sandbox-policy.test.ts`

**Interfaces:**
- Consumes: `isRaw` (Task 2)
- Produces:
  - `READ_BLOCK_BYTES = 16_384`
  - `RUN_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_run"`, `FIND_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_find_output"`
  - `decidePre(tool: string, input: any, cwd: string): { reason: string; kind: "fetch" | "http" | "build" | "read" | "dump" } | null`

Quy tắc (R2 + Design):
- `WebFetch` → chặn (`fetch`), lời gọi thay: `hub_run` với `command` = `bun -e 'console.log(await (await fetch(<url>)).text())'`.
- `Bash`: `isRaw` → null. Tách lệnh theo `&&`, `||`, `;`, `|` (bỏ qua phần trong nháy đơn/kép khi tách). Có giới hạn output ở bất kỳ đoạn nào sau đoạn khớp (`| head`, `| tail`, `| grep`, `| wc`, `| rg`, `> file`, `>> file`) → null. Đoạn có động từ `curl`/`wget` → `http`; `bun -e`/`node -e`/`deno eval` chứa `fetch(` → `http`; `bun test`, `bun run test`, `bun run build`, `npm test`, `npm run test|build`, `pnpm test|build`, `yarn test|build`, `npx tsc`, `bunx tsc`, `tsc`, `dotnet build|test`, `cargo build|test`, `go test`, `go build`, `mvn`, `gradle` → `build`; `cat`/`less`/`more` một file, `head`/`tail` không có `-n`/`-c` → `dump` khi file > 16.384 byte. Nghi ngờ khi tách (nháy không đóng, heredoc) → null.
- `Read`: có `offset` hoặc `limit` → null; đuôi `png|jpg|jpeg|gif|webp|pdf|ipynb` → null; file mã nguồn (đuôi `cs|ts|tsx|js|jsx|mjs|cjs|py|go|rs|java|kt|swift|sql|css|scss|html|vue|svelte`) → null; NUL trong 512 byte đầu → null; không tồn tại → null; > 16.384 byte → `read`, lời gọi thay `hub_run` với `path`.
- `reason` (tiếng Việt, ≤ 600 byte) có: một câu vì sao, lời gọi thay đầy đủ dạng `RUN_TOOL({"command":"…","intent":"<điều cần tìm>"})` (hoặc `path`), và một dòng `Cần xem đầy đủ: thêm tiền tố CTXHUB_RAW=1`.

- [x] **Step 1: Viết test** (bảng ca, mỗi hàng một assertion)

```ts
const blocked = [["Bash", { command: "bun test" }, "build"], ["Bash", { command: "cd x && npm run build" }, "build"], ["Bash", { command: "curl -s https://a.b" }, "http"], ["Bash", { command: "bun -e 'await fetch(\"http://x\")'" }, "http"], ["WebFetch", { url: "https://a.b" }, "fetch"], ["Read", { file_path: bigLog }, "read"], ["Bash", { command: `cat ${bigLog}` }, "dump"], ["Bash", { command: `tail ${bigLog}` }, "dump"]];
const allowed = [["Bash", { command: "bun test 2>&1 | tail -20" }], ["Bash", { command: `cat ${bigLog} | grep ERR` }], ["Bash", { command: `head -n 50 ${bigLog}` }], ["Bash", { command: "CTXHUB_RAW=1 bun test" }], ["Bash", { command: `cat ${smallFile}` }], ["Bash", { command: "echo 'bun test'" }], ["Bash", { command: "git status" }], ["Read", { file_path: bigLog, offset: 1, limit: 50 }], ["Read", { file_path: bigTs }], ["Read", { file_path: bigPng }], ["Read", { file_path: bigBinary }], ["Read", { file_path: "/nope" }], ["Bash", { command: "cat <<EOF\nbun test\nEOF" }]];
test.each(blocked)("%s %j is blocked as %s", (t, i, k) => expect(decidePre(t, i, cwd)?.kind).toBe(k));
test.each(allowed)("%s %j runs", (t, i) => expect(decidePre(t, i, cwd)).toBeNull());
test("reason names the full hub_run call and the raw prefix", () => { const r = decidePre("Bash", { command: "bun test" }, cwd)!; expect(r.reason).toContain(`${RUN_TOOL}({"command":"bun test"`); expect(r.reason).toContain("CTXHUB_RAW=1"); expect(Buffer.byteLength(r.reason)).toBeLessThanOrEqual(600); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-policy.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `decidePre` trong `plugin/core/sandbox-policy.ts`** (không mở SQLite, chỉ `statSync` và đọc 512 byte đầu)
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-sandbox-policy.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/sandbox-policy.ts tests/plugin-sandbox-policy.test.ts && git commit -m "feat(plugin): pre-tool sandbox policy"` — Expected: một commit

### Task 8: Nối hook của hộp cách ly

**Files:**
- Create: `plugin/core/events/sandbox.ts`
- Modify: `plugin/core/adapters.ts` (claude-code: sự kiện mới `tool_pre`, thêm `PreToolUse` vào bảng sự kiện chỉ cho adapter claude-code), `plugin/hooks/hook.ts` (handler `tool_pre`; `PostToolUse` gọi thêm lớp thay), `plugin/hooks/hooks.json`, `plugin/core/events/record.ts` (ghi `hub_run` như Bash/Read)
- Test: `tests/plugin-sandbox-hook.test.ts`, `tests/plugin-latency.test.ts` (thêm ca)

**Interfaces:**
- Consumes: `sandboxMode` (Task 2), `decidePre`, `RUN_TOOL` (Task 7), `openStore` (Task 3), kết luận Task 1 trong ledger
- Produces:
  - `onToolPre(a: AgentAdapter, input: any): Promise<string | null>` — sandbox `on` và `decidePre` khác null → `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":<reason>}}`; còn lại null
  - `replaceAfter(input: any): Promise<object | null>` — chỉ cho tool MCP không bắt đầu bằng `mcp__plugin_medviet-context-hub_` và output > 4.096 byte: cất vào kho, trả `{ updatedMCPToolOutput: <con trỏ ≤ 4096 byte: kích thước gốc, 10 dòng đầu, dòng lỗi, lời gọi hub_find_output> }` để `onTool` gộp vào `hookSpecificOutput`. Nếu Task 1 cho thấy thay được output Bash/Read thì áp thêm cho Bash/Read/Grep (trừ lệnh `isRaw`); nếu không thì không chèn gì cho chúng.
  - `hooks.json`: thêm `"PreToolUse": [{ "matcher": "Bash|Read|WebFetch", ... hook.ts --agent claude-code }]`; `PostToolUse` matcher thêm `mcp__.*` (lớp thay) và `mcp__plugin_medviet-context-hub_context-hub__hub_run` (sổ phiên và gợi ý file khi có `path`).

`record.ts`: `hub_run` có `command` ghi bản ghi `command` như Bash; có `path` ghi như Read (gợi ý file), không ghi output. Adapter Codex và Antigravity không đổi (test sẵn có của chúng phải xanh nguyên).

- [x] **Step 1: Viết test**

```ts
test("PreToolUse on bun test returns a deny naming hub_run", async () => { const out = JSON.parse(await runHook({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "bun test" }, cwd: repo })); expect(out.hookSpecificOutput.permissionDecision).toBe("deny"); expect(out.hookSpecificOutput.permissionDecisionReason).toContain("hub_run"); });
test("CTXHUB_SANDBOX=0 lets it through", async () => expect(await runHook(pre("bun test"), { CTXHUB_SANDBOX: "0" })).toBe(""));
test("context-mode enabled lets it through", async () => { enableContextMode(home); expect(await runHook(pre("bun test"))).toBe(""); });
test("a crashing policy lets the call through with exit 0", async () => { const r = await runHookRaw("{not json"); expect(r.code).toBe(0); expect(r.out).toBe(""); });
test("third-party MCP output over 4096 bytes is replaced by a pointer", async () => { const out = JSON.parse(await runHook(post("mcp__other__big", "y".repeat(20000)))); expect(Buffer.byteLength(out.hookSpecificOutput.updatedMCPToolOutput)).toBeLessThanOrEqual(4096); expect(out.hookSpecificOutput.updatedMCPToolOutput).toContain("hub_find_output"); });
test("hub's own tools are never replaced", async () => expect(await runHook(post("mcp__plugin_medviet-context-hub_context-hub__hub", "y".repeat(20000)))).not.toContain("updatedMCPToolOutput"));
test("hub_run with a path records a file touch, never the output", async () => { await runHook(post(RUN_TOOL, "SECRETOUT", { path: "src/a.ts" })); expect(journalText()).toContain("src/a.ts"); expect(journalText()).not.toContain("SECRETOUT"); });
test("codex PreToolUse is unchanged", async () => { /* existing codex heredoc case still returns its old answer */ });
// plugin-latency.test.ts
test("p95 of PreToolUse and PostToolUse with the sandbox on is under 300 ms", async () => { expect(p95(await timeHook(pre("bun test"), 40))).toBeLessThan(300); expect(p95(await timeHook(post("mcp__other__big", "y".repeat(20000)), 40))).toBeLessThan(300); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-sandbox-hook.test.ts tests/plugin-latency.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `plugin/core/events/sandbox.ts`, sửa adapter, `hook.ts`, `hooks.json`, `record.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-*.test.ts tests/codex-adapter.test.ts tests/antigravity-adapter.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): sandbox hooks"` — Expected: một commit

### Task 9: Cho phép sẵn, bộ đo, tài liệu, phiên bản

**Files:**
- Modify: `src/admin.ts` (`init`), `bench/configs.ts`, `bench/README.md`, `AGENTS.md`, `docs/local-run.md`, `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`
- Test: `tests/server-admin-init.test.ts` (hoặc file test `init` sẵn có), `tests/bench-configs.test.ts`

**Interfaces:**
- Consumes: `RUN_TOOL`, `FIND_TOOL` (Task 7; `src/` khai báo lại hai hằng này vì không import từ `plugin/`)
- Produces:
  - `allowRunTool(settingsPath: string): "added" | "present"` trong `src/admin.ts` — thêm `RUN_TOOL` và `mcp__plugin_medviet-context-hub_context-hub__hub_find_output` vào `permissions.allow` của settings Claude Code (mặc định `~/.claude/settings.json`, ghi đè được bằng `CLAUDE_SETTINGS_PATH` cho test); sao lưu file cũ thành `settings.json.bak-ctxhub` trước lần ghi đầu; giữ nguyên mọi khóa khác; file không tồn tại thì tạo.
  - `init` gọi `allowRunTool` và in một dòng tiếng Việt về việc đã cho phép.
  - Bộ đo: cấu hình có hub cho phép hai tool trên.

AGENTS.md: thay ý "hook không chặn hay sửa lệnh" (nếu có ở đâu trong repo, gồm `docs/`) bằng: "Plugin chặn trước lệnh build/test, tải web, Read/cat file dữ liệu > 16 KB và chuyển sang `hub_run`; output tool MCP bên thứ ba > 4 KB thay bằng con trỏ. Tắt: `CTXHUB_SANDBOX=0`, `"sandbox": false` trong `ctxhub.json`, tiền tố `CTXHUB_RAW=1`. Kho output ở `<CTXHUB_CONFIG_DIR>/sandbox/`, không lên server." Mục Architecture thêm `local-tools.ts`, `output-store.ts`; dòng `hooks.json` cập nhật số sự kiện. Version 0.3.0.

- [ ] **Step 1: Viết test**

```ts
test("allowRunTool adds both tools once and keeps other keys", () => { writeJson(p, { model: "x", permissions: { allow: ["Bash(git:*)"] } }); expect(allowRunTool(p)).toBe("added"); expect(allowRunTool(p)).toBe("present"); const s = readJson(p); expect(s.model).toBe("x"); expect(s.permissions.allow).toEqual(["Bash(git:*)", RUN_TOOL, FIND_TOOL]); expect(existsSync(p + ".bak-ctxhub")).toBe(true); });
test("allowRunTool creates a missing settings file", () => { expect(allowRunTool(missing)).toBe("added"); });
test("bench hub config allows hub_run and hub_find_output", () => { expect(buildCommand(hubConfig).join(" ")).toContain(RUN_TOOL); });
```

- [ ] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/server-admin-init.test.ts tests/bench-configs.test.ts` — Expected: FAIL
- [ ] **Step 3: Viết `allowRunTool`, sửa `init`, bộ đo, tài liệu, version**
- [ ] **Step 4: Chạy toàn bộ** — Run: `bunx tsc --noEmit && bun test` — Expected: tsc sạch, 0 fail
- [ ] **Step 5: Commit** — Run: `git add -A src bench AGENTS.md docs plugin .claude-plugin tests && git commit -m "feat: allow hub_run, docs, 0.3.0"` — Expected: một commit

### Task 10: Đo thật trên máy anh Hai (controller chạy, cần Hai)

**Files:**
- Create: `~/.ctxhub/bench/<ngày>/sandbox/` (ngoài repo); thêm câu hỏi `test-dai` vào bản sao `questions.json` ở đó (không đưa dữ liệu MedViet vào repo)
- Modify: `sdlc/changes/2026-11-20-hub-sandbox/progress.md` (bảng đo)

**Interfaces:**
- Consumes: plugin 0.3.0 cài vào Claude Code; context-mode tắt trong cấu hình đo "chỉ hub"
- Produces: bảng 6 câu × cấu hình {chỉ hub mới, hub + context-mode} × 3 lần, trung vị và min–max chi phí

- [ ] **Step 1: Hỏi Hai cho cài plugin 0.3.0 vào Claude Code và chạy `bun src/admin.ts init` trên máy thật** (thay đổi cấu hình người dùng)
- [ ] **Step 2: Chạy bộ đo** — Run: `bun bench/run.ts --questions <dir>/questions.json --out <dir>/sandbox --runs 3 --agents claude --configs hub,real --hub-plugin $PWD/plugin --hub-server ctxhub` — Expected: bảng kết quả, status ok mọi hàng
- [ ] **Step 3: Kiểm R14**: trung vị tổng 5 câu gốc của "chỉ hub" ≤ $0,85; câu `test-dai` có ít nhất một lời gọi `hub_run` trong raw.
- [ ] **Step 4: Ghi bảng đo vào progress.md, commit** — Run: `git commit -m "sdlc(hub-sandbox): measurements" -- sdlc/changes/2026-11-20-hub-sandbox/progress.md` — Expected: một commit

## Risks

- **Claude Code không thay được output Bash/Read** (khả năng cao): Task 1 phát hiện sớm; Task 8 thu lớp thay về tool MCP; tiết kiệm đến từ lớp chặn trước. Báo rõ trong đo.
- **Chặn nhầm làm agent vòng vo**: Task 7 có bộ ca cho phép; nghi ngờ thì cho qua; luôn có `CTXHUB_RAW=1`.
- **Lý do từ chối không tới model**: Task 1 dừng change và hỏi Hai trước khi viết mã chặn.
- **Hook chậm vì mở SQLite**: `decidePre` không mở kho; lớp thay chỉ mở kho khi output > 4 KB; test độ trễ ở Task 8.
- **Sửa settings người dùng làm hỏng file**: sao lưu trước lần ghi đầu, giữ nguyên khóa khác, có test.
- **Đo dao động**: 3 lần mỗi ô, báo min–max; R14 tính theo trung vị.

## Proof

- R1: `tests/plugin-sandbox-hook.test.ts` "codex PreToolUse is unchanged" + test adapter Codex/Antigravity sẵn có xanh
- R2: `tests/plugin-sandbox-policy.test.ts` (bảng chặn/cho qua) + `plugin-sandbox-hook` "PreToolUse on bun test returns a deny"
- R3: `plugin-sandbox-hook` "third-party MCP output … replaced", "hub's own tools are never replaced"; phạm vi Bash/Read theo kết luận Task 1
- R4: `tests/plugin-sandbox-run.test.ts`
- R5: `tests/plugin-sandbox-store.test.ts` "find …", `plugin-sandbox-tools` "hub_find_output finds what hub_run stored"
- R6: `plugin-sandbox-store` "cleanup drops …"; `plugin-sandbox-tools` "usage sizes are posted, never text"
- R7: `tests/server-usage-route.test.ts`
- R8: `plugin-sandbox-store` "put masks secrets", "returns null … masker"; `plugin-sandbox-run` "secret files are refused"
- R9: `tests/plugin-sandbox-config.test.ts` + `plugin-sandbox-hook` "CTXHUB_SANDBOX=0 lets it through"
- R10: `plugin-sandbox-tools` "hub_run has no readOnlyHint …"; test `hub` sẵn có giữ `readOnlyHint: true`
- R11: `tests/plugin-latency.test.ts` ca sandbox; `plugin-sandbox-hook` "a crashing policy lets the call through"
- R12: review cuối so mã mới với hành vi trong spec (không có đoạn chép); không file nào trong `plugin/` tham chiếu mã context-mode
- R13: diff `AGENTS.md` ở Task 9
- R14: Task 10, bảng đo trong progress.md
