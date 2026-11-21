# Plan: Bộ tool, hook, skill kiểu context-mode trong Context Hub (from spec.md 2026-11-21)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Hub có `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output` gộp kho + index code, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge` và skill đi kèm, để tắt hẳn context-mode.

**Architecture:** Mọi tool mới là tool cục bộ trong cầu nối MCP; mỗi tool một file dưới `plugin/core/tools/`, `local-tools.ts` chỉ còn là danh mục và bộ định tuyến. Kho SQLite cục bộ (`output-store.ts`) được nâng cấp (cột `kind`, bảng `usage_local`, bảng `current_session`). Tìm kiếm gộp gọi tool `hub` trên server qua `/mcp` song song với kho rồi xếp hạng tại cầu nối.

**Tech Stack:** Bun + TypeScript, `bun:sqlite` FTS5, Hono (server), hook Claude Code.

**Spec:** `sdlc/changes/2026-11-21-hub-context-tools/spec.md`

## Global Constraints

- Chỉ làm cho Claude Code. Codex và Antigravity giữ nguyên hành vi. (R1)
- Mọi câu trả lời tool tối đa 4.096 byte (tính trên chuỗi gửi agent); `hub_resume` tối đa 2.048 byte.
- Mọi nội dung vào kho đi qua bộ che secret; không đọc/cất `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*`; output thô không lên server; server chỉ nhận kích thước. (R13)
- Hook vẫn dưới 300 ms p95; hook lỗi thì cho qua. (R14)
- Viết lại từ hành vi, không chép mã context-mode (Elastic License 2.0). (R15)
- `hub_exec`, `hub_batch`, `hub_fetch`, `hub_purge` không được cho phép sẵn và không mang `readOnlyHint`; `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor` mang `readOnlyHint: true`. (R12)
- `plugin/` không import npm package hay file ngoài `plugin/`; `src/` không import `plugin/` (khai báo lại hằng nếu cần, có test so khớp).
- Dữ liệu runtime và test dùng thư mục tạm (`CTXHUB_CONFIG_DIR`, `CTXHUB_DATA`, `HOME` tạm); không chạy trên dữ liệu thật.
- Không dùng `python`, `timeout`, `curl`, `wget` trong mã và test; không đặt tên helper `declare`.
- Test đỏ thì sửa code, không sửa hay xóa test (test cũ chỉ đổi khi spec đổi hành vi, ghi lý do trong report).

## Review Focus

1. Script `hub_exec` in ra vài trăm MB hoặc treo → bị cắt ở 50 MB / giết cả nhóm tiến trình khi hết giờ, câu trả lời vẫn ≤ 4 KB.
2. Hub tắt hoặc chậm khi `hub_find_output` → trả phần kho trong ≤ 1,2 s + lý do thiếu phần code, không treo.
3. `hub_fetch` tới URL chuyển hướng sang `127.0.0.1`/`169.254.169.254` → bị từ chối ở bước chuyển hướng.
4. DB kho của bản 0.3.0 (chưa có cột `kind`) → mở được và nâng cấp tại chỗ, dữ liệu cũ còn tìm được.
5. `hub_purge` gọi thiếu `confirm` hoặc nhiều hơn một phạm vi → lỗi, không xóa gì.

## Files that change

| File | Việc |
|---|---|
| `plugin/core/output-store.ts` | Kho: thêm `kind`, thay theo nhãn, `usage_local`, `current_session`, tìm nhiều id, xếp ứng viên, xóa theo phạm vi |
| `plugin/core/script-run.ts` (mới) | Chạy một script (shell/js/ts) từ file tạm, cắt 50 MB, hết giờ, trả output gốc |
| `plugin/core/sandbox-run.ts` | Chọn đoạn trích ≤ 4 KB từ output (giữ `buildExcerpt`), bỏ đường `command/path` cũ |
| `plugin/core/tools/exec.ts` (mới) | `hub_exec` |
| `plugin/core/tools/batch.ts` (mới) | `hub_batch` |
| `plugin/core/tools/index.ts` (mới) | `hub_index` |
| `plugin/core/tools/fetch.ts` (mới) | `hub_fetch` + kiểm địa chỉ |
| `plugin/core/tools/find.ts` (mới) | `hub_find_output` gộp |
| `plugin/core/tools/resume.ts` (mới) | `hub_resume` |
| `plugin/core/tools/ops.ts` (mới) | `hub_stats`, `hub_doctor`, `hub_purge` |
| `plugin/core/local-tools.ts` | Danh mục tool, định tuyến, `reportUsage`, mở kho; gỡ `hub_run` |
| `plugin/core/sandbox-policy.ts` | Lời gọi thay thế trỏ `hub_exec`; gỡ `runnable`; hằng tên tool |
| `plugin/core/adapters.ts`, `plugin/core/events/sandbox.ts` | Ghi `hub_exec`/`hub_batch` vào sổ phiên; hook ghi `current_session` |
| `plugin/core/config.ts` | Đọc `fetch_allow` từ `config.json` |
| `plugin/bin/mcp-bridge.ts` | Truyền `projectDir`, hàm gọi server cho tìm kiếm gộp |
| `plugin/skills/doctor/SKILL.md`, `plugin/skills/stats/SKILL.md` (mới), `plugin/skills/ask/SKILL.md` | Skill |
| `src/allow-run-tool.ts`, `src/admin.ts`, `src/api.ts` | `init` cho phép sẵn 5 tool; `USAGE_TOOLS` thêm tên mới |
| `bench/run.ts`, `bench/configs.ts`, `bench/sample-questions.json`, `bench/README.md` | Xen kẽ, làm nóng, quyền tool mới, câu mẫu output lớn |
| `AGENTS.md`, `docs/local-run.md`, `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, `package.json` | Tài liệu, version 0.4.0 |
| `tests/plugin-store-v2.test.ts`, `tests/plugin-script-run.test.ts`, `tests/plugin-tool-*.test.ts`, `tests/bench-run.test.ts`, `tests/server-admin-init.test.ts`, `tests/server-usage-route.test.ts` | Test |

## Order of work

### Task 1: Nâng cấp kho cục bộ

**Files:**
- Modify: `plugin/core/output-store.ts`
- Test: `tests/plugin-store-v2.test.ts`

**Interfaces:**
- Consumes: kho hiện có (`openStore`, `put`, `find`, `chunk`, `cleanup`)
- Produces:
  - `type OutputKind = "exec" | "batch" | "file" | "url" | "text" | "mcp"`
  - `put(o: { session: string; label: string; text: string; kind?: OutputKind }): Promise<{ id: string; bytes: number; chunks: number } | null>` — `kind` mặc định `"exec"`; với `kind` `file|url|text` thì cùng `label` + `kind` thay mục cũ
  - `find(q: string, opts?: { id?: string; ids?: string[]; cursor?: string; maxBytes?: number; limit?: number }): FindResult` — `limit` (mặc định như cũ) cho phép lấy tới 100 ứng viên
  - `recordUsage(u: { session: string; tool: string; served: number; source: number }): void`; `usageSince(sinceMs: number, session?: string): { tool: string; calls: number; served: number; source: number }[]` — bảng `usage_local` giữ 30 ngày, `cleanup` xóa dòng cũ hơn 30 ngày
  - `setCurrentSession(repoRoot: string, session: string): void`; `currentSession(repoRoot: string): string | null`
  - `purge(scope: { session: string } | { label: string } | { all: true }): { removed: number }` — không đụng `usage_local`
  - `stats(): { outputs: number; bytes: number; byKind: Record<string, number> }`

- [x] **Step 1: Viết test**

```ts
test("a 0.3.0 store without kind opens, upgrades and old rows stay searchable", async () => { /* create old schema by hand, insert a row */ expect(openStore(dir).find("legacy").hits.length).toBe(1); });
test("re-indexing the same label and kind replaces the old entry", async () => { await s.put({ session: "a", label: "doc", text: "one", kind: "file" }); await s.put({ session: "a", label: "doc", text: "two", kind: "file" }); expect(s.find("one").hits.length).toBe(0); expect(s.find("two").hits.length).toBe(1); });
test("exec outputs with the same label are kept side by side", async () => { await s.put({ session: "a", label: "bun test", text: "x1" }); await s.put({ session: "a", label: "bun test", text: "x2" }); expect(s.stats().outputs).toBe(2); });
test("find over several ids", async () => { /* put a,b,c */ expect(s.find("needle", { ids: [a, b] }).hits.every((h) => [a, b].includes(h.id))).toBe(true); });
test("usage_local survives purge and is cut after 30 days", () => { s.recordUsage({ session: "a", tool: "hub_exec", served: 10, source: 100 }); s.purge({ all: true }); expect(s.usageSince(0)[0].calls).toBe(1); s.cleanup(Date.now() + 31 * 86_400_000); expect(s.usageSince(0)).toEqual([]); });
test("current session per repo", () => { s.setCurrentSession("/r", "s1"); s.setCurrentSession("/r", "s2"); expect(s.currentSession("/r")).toBe("s2"); expect(s.currentSession("/x")).toBeNull(); });
test("purge by session, by label, all", async () => { /* put session a (2), b (1, label L) */ expect(s.purge({ session: "a" }).removed).toBe(2); expect(s.purge({ label: "L" }).removed).toBe(1); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-store-v2.test.ts` — Expected: FAIL
- [x] **Step 3: Viết thay đổi trong `output-store.ts`** (nâng cấp lược đồ bằng `PRAGMA table_info` rồi `ALTER TABLE outputs ADD COLUMN kind TEXT DEFAULT 'exec'`)
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-store-v2.test.ts tests/plugin-sandbox-store.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/output-store.ts tests/plugin-store-v2.test.ts && git commit -m "feat(plugin): output store v2"` — Expected: một commit

### Task 2: Chạy script

**Files:**
- Create: `plugin/core/script-run.ts`
- Modify: `plugin/core/sandbox-run.ts` (giữ và export `buildExcerpt`; gỡ `runInSandbox` khi Task 3 không còn dùng — Task 3 làm)
- Test: `tests/plugin-script-run.test.ts`

**Interfaces:**
- Produces:
  - `type Language = "shell" | "javascript" | "typescript"`
  - `SCRIPT_TIMEOUT_MS = 120_000`, `SCRIPT_TIMEOUT_MAX_MS = 600_000`, `SCRIPT_MAX_OUTPUT = 50 * 1024 * 1024`
  - `runScript(o: { language: Language; code: string; cwd: string; timeoutMs?: number; maxOutputBytes?: number; tmpDir?: string }): Promise<{ output: string; exit_code: number; timed_out: boolean; capped: boolean }>` — ghi code ra file tạm trong `tmpDir` (mặc định `<configDir()>/sandbox/tmp`), chạy `/bin/sh <file>` hoặc `bun <file>` (đuôi `.js`/`.ts`), gộp stdout+stderr, `timeoutMs` kẹp vào [1, 600000], hết giờ giết cả nhóm và `exit_code` 124, vượt trần thì dừng và nối `"\n…[dừng: output vượt 50 MB]"`, xóa file tạm sau khi chạy
  - `buildExcerpt(text: string, intent: string, budget: number, pool?: string[]): string` (export từ `sandbox-run.ts`, hành vi như hiện có: khớp intent, đầu, dòng lỗi, cuối)

- [x] **Step 1: Viết test**

```ts
test("shell script output and exit code", async () => { const r = await runScript({ language: "shell", code: "echo hi; exit 3", cwd }); expect(r).toMatchObject({ output: "hi\n", exit_code: 3, timed_out: false }); });
test("javascript and typescript run with bun", async () => { expect((await runScript({ language: "javascript", code: "console.log(1+1)", cwd })).output).toBe("2\n"); expect((await runScript({ language: "typescript", code: "const n: number = 3; console.log(n)", cwd })).output).toBe("3\n"); });
test("runs in cwd", async () => expect((await runScript({ language: "shell", code: "pwd", cwd })).output.trim()).toBe(realpathSync(cwd)));
test("timeout kills the group and reports 124", async () => { const r = await runScript({ language: "shell", code: "sleep 30 & sleep 30", cwd, timeoutMs: 300 }); expect(r).toMatchObject({ exit_code: 124, timed_out: true }); });
test("output cap stops a runaway script", async () => { const r = await runScript({ language: "shell", code: "yes", cwd, maxOutputBytes: 100_000 }); expect(r.capped).toBe(true); expect(r.output.endsWith("…[dừng: output vượt 50 MB]")).toBe(true); });
test("temp script file is removed", async () => { await runScript({ language: "shell", code: "true", cwd, tmpDir }); expect(readdirSync(tmpDir)).toEqual([]); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-script-run.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `runScript` trong `script-run.ts`**, export `buildExcerpt` từ `sandbox-run.ts`
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-script-run.test.ts tests/plugin-sandbox-run.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin/core/script-run.ts plugin/core/sandbox-run.ts tests/plugin-script-run.test.ts && git commit -m "feat(plugin): script runner"` — Expected: một commit

### Task 3: `hub_exec` thay `hub_run`

**Files:**
- Create: `plugin/core/tools/exec.ts`
- Modify: `plugin/core/local-tools.ts` (danh mục, định tuyến, gỡ `hub_run`), `plugin/core/sandbox-policy.ts` (lời gọi thay thế, gỡ `runnable`, hằng `EXEC_TOOL`), `plugin/core/sandbox-run.ts` (gỡ `runInSandbox`), `plugin/bin/mcp-bridge.ts` (truyền `projectDir`)
- Test: `tests/plugin-tool-exec.test.ts`; sửa `tests/plugin-sandbox-tools.test.ts`, `tests/plugin-sandbox-policy.test.ts`, `tests/plugin-sandbox-run.test.ts` cho hành vi mới (spec R2/R3 đổi hành vi)

**Interfaces:**
- Consumes: `runScript`, `buildExcerpt` (Task 2); `put`, `recordUsage` (Task 1); `bashRuleFor`, `isInside`
- Produces:
  - `type ToolCtx = { cwd: string; projectDir: string; session: string; store: () => OutputStore | null; replyLimit?: number; callHub?: (args: object) => Promise<unknown> }` (export từ `local-tools.ts`, mọi tool sau dùng)
  - `execTool(args: { language: Language; code: string; intent?: string; cwd?: string; timeout_ms?: number }, ctx: ToolCtx): Promise<ToolResult>` — trả JSON `{ id?, exit_code, bytes, stored, excerpt, more? }` ≤ 4.096 byte; output ≤ 4.096 byte thì trả nguyên, không cất
  - `EXEC_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_exec"` trong `sandbox-policy.ts`; `RUN_TOOL` bị gỡ
  - Lời từ chối của hook: `EXEC_TOOL({"language":"shell","code":"<lệnh gốc>","cwd":"<cwd hook>","intent":"<điều cần tìm>"})`, vẫn ≤ 600 byte

Quy tắc: `cwd` phải trong `projectDir` ("cwd phải nằm trong thư mục dự án"); shell khớp luật deny → "từ chối: lệnh bị cấm bởi luật Bash trong settings"; ask → "lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh"; shell nhắc file secret (`isSensitiveCommand`) → "từ chối: file chứa secret"; JS/TS không kiểm luật (chỉ che output khi cất). Không còn danh sách trắng.

- [x] **Step 1: Viết test**

```ts
test("tools/list has hub_exec, not hub_run, and hub_exec has no readOnlyHint", async () => { const names = (await listTools(b)).map((t) => t.name); expect(names).toContain("hub_exec"); expect(names).not.toContain("hub_run"); expect(LOCAL_TOOLS.find((t) => t.name === "hub_exec")!.annotations?.readOnlyHint).toBeUndefined(); });
test("small output comes back whole", async () => { const r = JSON.parse(text(await call(b, "hub_exec", { language: "shell", code: "echo hi" }))); expect(r).toMatchObject({ exit_code: 0, stored: false, excerpt: "hi\n" }); });
test("large output is stored, reply ≤ 4096 and names hub_find_output", async () => { const t = text(await call(b, "hub_exec", { language: "javascript", code: "for (let i=0;i<50000;i++) console.log(i)", intent: "49999" })); expect(Buffer.byteLength(t)).toBeLessThanOrEqual(4096); expect(JSON.parse(t).excerpt).toContain("49999"); expect(t).toContain("hub_find_output"); });
test("formerly blocked forms now run (prompt is the guard)", async () => { expect(JSON.parse(text(await call(b, "hub_exec", { language: "shell", code: "echo a | sort" }))).exit_code).toBe(0); });
test("deny rule and secret file still refused for shell", async () => { /* Bash(git push:*) in project settings */ expect((await call(b, "hub_exec", { language: "shell", code: "git push" })).result.isError).toBe(true); expect((await call(b, "hub_exec", { language: "shell", code: "cat .env" })).result.isError).toBe(true); });
test("cwd outside the project is refused", async () => expect((await call(b, "hub_exec", { language: "shell", code: "pwd", cwd: "/tmp" })).result.isError).toBe(true));
test("hook deny names hub_exec with the hook cwd", () => { const d = decidePre("Bash", { command: "bun test" }, repo)!; expect(d.reason).toContain(`${EXEC_TOOL}({"language":"shell","code":"bun test","cwd":"${repo}"`); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-exec.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `exec.ts`, đổi danh mục và lời gọi thay thế, gỡ `hub_run`/`runnable`/`runInSandbox`, cập nhật test cũ theo hành vi mới (ghi trong report)**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-*.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub_exec replaces hub_run"` — Expected: một commit

### Task 4: `hub_batch`

**Files:**
- Create: `plugin/core/tools/batch.ts`
- Modify: `plugin/core/local-tools.ts` (danh mục)
- Test: `tests/plugin-tool-batch.test.ts`

**Interfaces:**
- Consumes: `runScript`, kiểm luật/secret/cwd như `execTool` (tách hàm `checkShell(code, ctx): string | null` trong `exec.ts` để dùng chung), `put` (kind `"batch"`), `find({ ids })`
- Produces: `batchTool(args: { commands: { label: string; command: string }[]; queries?: string[]; cwd?: string; timeout_ms?: number }, ctx: ToolCtx): Promise<ToolResult>` — tối đa 20 lệnh, chạy lần lượt; trả JSON `{ commands: { label, exit_code, bytes, id? }[], results: { query, hits: { label, text }[] }[] }` ≤ 4.096 byte; một lệnh bị từ chối thì dừng trước khi chạy bất kỳ lệnh nào và trả lỗi nêu lệnh đó

- [x] **Step 1: Viết test**

```ts
test("runs commands in order, stores each, answers queries over them", async () => { const r = JSON.parse(text(await call(b, "hub_batch", { commands: [{ label: "a", command: "seq 1 30000" }, { label: "b", command: "echo needle-9; exit 2" }], queries: ["needle-9"] }))); expect(r.commands.map((c: any) => [c.label, c.exit_code])).toEqual([["a", 0], ["b", 2]]); expect(r.results[0].hits[0].label).toBe("b"); });
test("reply ≤ 4096 bytes", async () => { /* 20 large commands */ expect(Buffer.byteLength(t)).toBeLessThanOrEqual(4096); });
test("a denied command stops the batch before anything runs", async () => { /* deny git push; first command touches a file */ expect((await call(b, "hub_batch", { commands: [{ label: "x", command: "touch made" }, { label: "y", command: "git push" }] })).result.isError).toBe(true); expect(existsSync(join(repo, "made"))).toBe(false); });
test("more than 20 commands is an error", async () => expect((await call(b, "hub_batch", { commands: Array.from({ length: 21 }, (_, i) => ({ label: String(i), command: "true" })) })).result.isError).toBe(true));
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-batch.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `batch.ts`**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-tool-batch.test.ts tests/plugin-tool-exec.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub_batch"` — Expected: một commit

### Task 5: `hub_index` và `hub_fetch`

**Files:**
- Create: `plugin/core/tools/index.ts`, `plugin/core/tools/fetch.ts`
- Modify: `plugin/core/local-tools.ts`, `plugin/core/config.ts` (`fetch_allow?: string[]` trong `HubConfig`)
- Test: `tests/plugin-tool-index.test.ts`, `tests/plugin-tool-fetch.test.ts`

**Interfaces:**
- Produces:
  - `indexTool(args: { path?: string; text?: string; label: string }, ctx: ToolCtx): Promise<ToolResult>` — đúng một trong `path`/`text`; `path` (realpath) phải trong `projectDir`, không phải file secret, không nhị phân, tối đa 50 MB; kind `file`/`text`; trả `{ id, label, chunks, bytes }`
  - `fetchTool(args: { url: string; label?: string }, ctx: ToolCtx, deps?: { fetch?: typeof fetch; resolve?: (host: string) => Promise<string[]> }): Promise<ToolResult>` — chỉ `http:`/`https:`; mỗi bước (tối đa 5 chuyển hướng, `redirect: "manual"`) phân giải tên miền và từ chối địa chỉ loopback, link-local, RFC1918, IPv6 ULA/link-local, IPv4-mapped, `0.0.0.0` — trừ khi host nằm trong `fetch_allow`; chỉ nhận `text/*`, `application/json`, `application/xml`, `*+json`, `*+xml`; tối đa 5 MB, 15 s; HTML bỏ `script`/`style` và thẻ; kind `url`, `label` mặc định là URL; trả `{ id, label, chunks, bytes, status }`
  - `isBlockedAddress(ip: string): boolean` (export để test)

- [x] **Step 1: Viết test**

```ts
test("index a project file and find it", async () => { const r = JSON.parse(text(await call(b, "hub_index", { path: "docs/a.md", label: "a" }))); expect(r.chunks).toBeGreaterThan(0); expect(text(await call(b, "hub_find_output", { q: "unique-word-a" }))).toContain("unique-word-a"); });
test("index refuses outside paths, secrets, binaries", async () => { for (const path of ["/etc/hosts", ".env", "bin.dat"]) expect((await call(b, "hub_index", { path, label: "x" })).result.isError).toBe(true); });
test("hub_index is pre-allowable (no network), hub_fetch has no readOnlyHint", () => { expect(LOCAL_TOOLS.find((t) => t.name === "hub_fetch")!.annotations?.readOnlyHint).toBeUndefined(); });
test("blocked addresses", () => { for (const ip of ["127.0.0.1", "10.1.2.3", "192.168.1.1", "172.16.0.1", "169.254.169.254", "::1", "fc00::1", "fe80::1", "::ffff:127.0.0.1", "0.0.0.0"]) expect(isBlockedAddress(ip)).toBe(true); expect(isBlockedAddress("93.184.216.34")).toBe(false); });
test("redirect to a blocked address is refused at the redirect", async () => { /* fake fetch: 302 to http://127.0.0.1/; resolve map */ expect((await fetchTool({ url: "https://ok.example/" }, ctx, deps)).isError).toBe(true); });
test("fetch_allow lets an internal host through", async () => { /* config fetch_allow: ["gitlab.medviet.local"], resolves to 10.0.0.5 */ expect((await fetchTool({ url: "https://gitlab.medviet.local/x" }, ctx, deps)).isError).toBeFalsy(); });
test("non-text content and over 5 MB are refused; HTML is stripped", async () => { /* fake fetch responses */ });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-index.test.ts tests/plugin-tool-fetch.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `index.ts`, `fetch.ts`, `fetch_allow` trong config**
- [x] **Step 4: Chạy, thấy xanh** — cùng lệnh — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub_index and hub_fetch"` — Expected: một commit

### Task 6: Tìm kiếm gộp `hub_find_output`

**Files:**
- Create: `plugin/core/tools/find.ts`
- Modify: `plugin/core/local-tools.ts`, `plugin/bin/mcp-bridge.ts` (cung cấp `ctx.callHub`: POST `tools/call` tool `hub` tới `/mcp` với token, chờ tối đa 1,2 s, trả `null` khi lỗi/quá giờ/chưa cấu hình)
- Test: `tests/plugin-tool-find.test.ts`

**Interfaces:**
- Consumes: `find({ limit: 100, ids? })` (Task 1), `ctx.callHub`
- Produces:
  - `findTool(args: { q: string; id?: string; cursor?: string }, ctx: ToolCtx): Promise<ToolResult>` — trả JSON `{ output: { hits: { id, label, seq, text }[], next? }, code: { items: object[] } | { reason: string } }` ≤ 4.096 byte; phần output ≈ 2.400 byte, phần code ≈ 1.600 byte; có `id` thì không gọi server và không có `code`; `q` giống tên định danh (`/^[A-Za-z_][\w.]*$/`) hoặc `file:dòng` thì gọi `hub` mode `symbol`, còn lại mode `find`
  - `rankHits(hits: StoreHit[], terms: string[]): StoreHit[]` — điểm = thứ tự gốc (mới trước) + ưu tiên đoạn chứa tên file/symbol lấy từ phần code hoặc nhắc trong `q`, và đoạn chứa `đường_dẫn:dòng` khớp file trong phần code
  - cursor là vị trí trong danh sách đã xếp (chuỗi số)

- [x] **Step 1: Viết test**

```ts
test("one query returns store hits and code items", async () => { /* fake hub returns symbol AddPrescription in src/rx.ts; store has two outputs mentioning it */ const r = JSON.parse(text(await call(b, "hub_find_output", { q: "AddPrescription" }))); expect(r.output.hits.length).toBeGreaterThan(0); expect(JSON.stringify(r.code.items)).toContain("src/rx.ts"); });
test("hits mentioning a code file are ranked first", () => { const out = rankHits([{ id: "1", label: "a", seq: 0, text: "noise" }, { id: "2", label: "b", seq: 0, text: "at src/rx.ts:42 failed" }], ["src/rx.ts"]); expect(out[0].id).toBe("2"); });
test("hub down: store part within 1.5 s and a reason", async () => { const t0 = Date.now(); const r = JSON.parse(text(await call(bridgeHubDown, "hub_find_output", { q: "x" }))); expect(Date.now() - t0).toBeLessThan(1500); expect(r.code.reason).toBeTruthy(); });
test("slow hub is cut at 1.2 s", async () => { /* fake hub sleeps 5 s */ });
test("with id, no server call", async () => { await call(b, "hub_find_output", { q: "x", id }); expect(hubSaw("tools/call")).toBe(0); });
test("reply ≤ 4096 bytes and cursor pages", async () => { /* 60 matching chunks */ });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-find.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `find.ts`, `callHub` trong cầu nối**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-tool-find.test.ts tests/plugin-sandbox-tools.test.ts tests/plugin-bridge.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): unified hub_find_output"` — Expected: một commit

### Task 7: Sổ phiên và `hub_resume`

**Files:**
- Create: `plugin/core/tools/resume.ts`
- Modify: `plugin/core/adapters.ts` (claude-code: `command()` nhận `hub_exec` shell và `hub_batch` → bản ghi command có nhãn, mã thoát, id output; không ghi code), `plugin/core/events/sandbox.ts` hoặc handler tool hiện có (ghi `setCurrentSession(repoRoot, session_id)` mỗi PostToolUse/SessionStart, trong try/catch), `plugin/core/local-tools.ts`
- Test: `tests/plugin-tool-resume.test.ts`, thêm ca vào `tests/plugin-latency.test.ts`

**Interfaces:**
- Consumes: `loadJournal`, `RepoContext`/`resolveRepo`, `currentSession` (Task 1)
- Produces: `resumeTool(args: { seq?: number; cursor?: string }, ctx: ToolCtx): Promise<ToolResult>` — không `seq`: khối ≤ 2.048 byte gồm các mục "Đang làm", "File đã sửa", "Lệnh gần nhất" (nhãn + mã thoát), "Lỗi đang mở" (lệnh mới nhất mã thoát ≠ 0 chưa có lần thành công sau, cùng nhãn/lệnh); dòng > 160 ký tự thay bằng `… (seq N)`; có `seq`: nguyên bản ghi, ≤ 2.048 byte, dài hơn thì `cursor`; `seq` không còn → "đã trôi khỏi sổ"; phiên lấy từ `currentSession(repoRoot)`, không có thì sổ sửa gần nhất của repo; repo chưa ghi danh → lý do rõ

- [x] **Step 1: Viết test**

```ts
test("state block ≤ 2048 bytes with the four sections", async () => { /* journal with edits, commands, a failing then passing command, a still-failing one */ const t = text(await call(b, "hub_resume", {})); expect(Buffer.byteLength(t)).toBeLessThanOrEqual(2048); for (const h of ["Đang làm", "File đã sửa", "Lệnh gần nhất", "Lỗi đang mở"]) expect(t).toContain(h); });
test("open error excludes a command that later passed", async () => { expect(t).toContain("bun test b"); expect(t).not.toContain("bun test a"); });
test("long line becomes a seq pointer and seq returns it whole", async () => { expect(t).toMatch(/seq \d+/); expect(text(await call(b, "hub_resume", { seq: n }))).toContain(longText.slice(0, 500)); });
test("aged-out seq", async () => expect(text(await call(b, "hub_resume", { seq: 999999 }))).toContain("đã trôi khỏi sổ"));
test("hub_exec is journaled without its code", async () => { await runHook(post("mcp__plugin_medviet-context-hub_context-hub__hub_exec", "OUT", { language: "shell", code: "bun test SECRETCODE" })); expect(journalText()).not.toContain("SECRETCODE"); });
test("hook records the current session for the bridge", async () => { await runHook({ ...post("Read", "x", { file_path: "a.ts" }), session_id: "sess-7" }); expect(openStore(dir).currentSession(repo)).toBe("sess-7"); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-resume.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `resume.ts`, sửa adapter và hook**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-*.test.ts tests/codex-adapter.test.ts tests/antigravity-adapter.test.ts` — Expected: PASS (latency p95 < 300 ms)
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub_resume and session tracking"` — Expected: một commit

### Task 8: `hub_stats`, `hub_doctor`, `hub_purge`

**Files:**
- Create: `plugin/core/tools/ops.ts`
- Modify: `plugin/core/local-tools.ts` (mỗi tool ghi `recordUsage` cục bộ cạnh `reportUsage`)
- Test: `tests/plugin-tool-ops.test.ts`

**Interfaces:**
- Consumes: `usageSince`, `stats`, `purge` (Task 1), `sandboxMode`, `readConfig`, `readToken`
- Produces:
  - `statsTool(args: {}, ctx: ToolCtx): Promise<ToolResult>` — các dòng: phiên này và 7 ngày (gốc / agent nhận / tỉ lệ giữ lại, theo tool), kho (số mục, dung lượng theo kind); dòng server riêng nếu `callHub` lấy được, không cộng gộp
  - `doctorTool(args: {}, ctx: ToolCtx, home?: string): Promise<ToolResult>` — mỗi dòng `ĐẠT <mục>` hoặc `LỖI <mục>: <lệnh sửa>` cho: cấu hình + token, hub tới được, kho mở được + FTS5, hook hub đã bật trong `enabledPlugins`, context-mode đang bật (`CHÚ Ý`: hộp cách ly đứng ngoài), 5 tool được cho phép sẵn trong `permissions.allow`
  - `purgeTool(args: { confirm?: boolean; session?: string; label?: string; all?: boolean }, ctx: ToolCtx): Promise<ToolResult>` — thiếu `confirm: true` hoặc không đúng một phạm vi → lỗi, không xóa; trả `{ removed }`

- [x] **Step 1: Viết test**

```ts
test("stats shows session and 7-day lines and never sums server numbers", async () => { /* recordUsage a few */ const t = text(await call(b, "hub_stats", {})); expect(t).toContain("phiên này"); expect(t).toContain("7 ngày"); });
test("doctor flags missing token with a fix command", async () => { /* config without token */ expect(text(await call(b, "hub_doctor", {}))).toMatch(/LỖI .*token.*bun .*admin/); });
test("doctor notes context-mode", async () => { /* enabledPlugins context-mode@x: true in temp HOME */ expect(t).toContain("context-mode"); });
test("purge needs confirm and exactly one scope", async () => { expect((await call(b, "hub_purge", { all: true })).result.isError).toBe(true); expect((await call(b, "hub_purge", { confirm: true, all: true, session: "a" })).result.isError).toBe(true); expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, session: "a" }))).removed).toBe(2); });
test("read-only annotations", () => { for (const n of ["hub_stats", "hub_doctor", "hub_resume", "hub_find_output"]) expect(LOCAL_TOOLS.find((t) => t.name === n)!.annotations).toEqual({ readOnlyHint: true }); expect(LOCAL_TOOLS.find((t) => t.name === "hub_purge")!.annotations?.readOnlyHint).toBeUndefined(); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-tool-ops.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `ops.ts`**
- [x] **Step 4: Chạy, thấy xanh** — cùng lệnh — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub_stats, hub_doctor, hub_purge"` — Expected: một commit

### Task 9: Skill, quyền `init`, server, tài liệu, 0.4.0

**Files:**
- Create: `plugin/skills/doctor/SKILL.md`, `plugin/skills/stats/SKILL.md`
- Modify: `plugin/skills/ask/SKILL.md`, `src/allow-run-tool.ts`, `src/admin.ts`, `src/api.ts` (`USAGE_TOOLS`), `AGENTS.md`, `docs/local-run.md`, `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, `package.json`
- Test: `tests/server-admin-init.test.ts`, `tests/server-usage-route.test.ts`, `tests/plugin-hooks.test.ts` (skill có frontmatter `name`, `description`)

**Interfaces:**
- Produces:
  - `PREALLOWED_TOOLS` trong `src/allow-run-tool.ts` = tên đầy đủ của `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_index`; `allowRunTool` thêm cả 5 (giữ nguyên hành vi an toàn: sao lưu một lần, ghi nguyên tử, bỏ qua file hỏng/sai kiểu); test so khớp với tên trong `plugin/core/local-tools.ts`
  - `USAGE_TOOLS` = `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge`, `hook_deny`, `hook_replace` (bỏ `hub_run`)
  - Skill `doctor`: kích hoạt khi hỏi "kiểm tra cài đặt hub", "hub có chạy không"; gọi `hub_doctor`, giải thích từng LỖI. Skill `stats`: "hub tiết kiệm được bao nhiêu", "thống kê hub"; gọi `hub_stats`. Skill `ask` thêm: output lớn → `hub_exec`/`hub_batch`, tra lại → `hub_find_output` (kho + code), sau nén → `hub_resume`.
  - AGENTS.md: đoạn hộp cách ly mô tả tool mới, quyền (5 cho phép sẵn, 4 hỏi), `fetch_allow`; version 0.4.0

- [x] **Step 1: Viết test**

```ts
test("init pre-allows exactly the five tools", () => { allowRunTool(p); expect(readJson(p).permissions.allow.sort()).toEqual([...PREALLOWED_TOOLS].sort()); });
test("PREALLOWED_TOOLS match plugin tool names", () => { for (const n of PREALLOWED_TOOLS) expect(LOCAL_TOOLS.map((t) => FULL_PREFIX + t.name)).toContain(n); });
test("usage route accepts the new names and refuses hub_run", async () => { expect((await post("/api/usage", { tool: "hub_exec", served: 1, source: 2 }, token)).status).toBe(200); expect((await post("/api/usage", { tool: "hub_run", served: 1, source: 2 }, token)).status).toBe(400); });
test("doctor and stats skills have name and description", () => { for (const s of ["doctor", "stats"]) expect(readFileSync(`plugin/skills/${s}/SKILL.md`, "utf8")).toMatch(/^---\nname: .+\ndescription: .+/m); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/server-admin-init.test.ts tests/server-usage-route.test.ts tests/plugin-hooks.test.ts` — Expected: FAIL
- [x] **Step 3: Viết thay đổi**
- [x] **Step 4: Chạy toàn bộ** — Run: `bunx tsc --noEmit && bun test` — Expected: tsc sạch, 0 fail (ca độ trễ chập chờn khi máy tải: chạy riêng và ghi số)
- [x] **Step 5: Commit** — Run: `git add -A plugin src AGENTS.md docs .claude-plugin package.json tests && git commit -m "feat: skills, permissions, docs, 0.4.0"` — Expected: một commit

### Task 10: Bộ đo công bằng

**Files:**
- Modify: `bench/run.ts`, `bench/configs.ts`, `bench/sample-questions.json`, `bench/README.md`
- Test: `tests/bench-run.test.ts`, `tests/bench-configs.test.ts`

**Interfaces:**
- Produces:
  - `runBench` mới: với mỗi agent, chạy `opts.warmup ?? 1` lượt làm nóng cho mỗi cấu hình (câu đầu tiên, không tính, ghi `raw/...-warmup.txt`), rồi theo thứ tự lượt `r = 1..runs` → câu → cấu hình (xen kẽ), không chạy hết một cấu hình rồi mới tới cấu hình khác; cờ CLI `--warmup <n>`; mặc định `runs` 5
  - Báo cáo giữ cột hiện có (trung vị, min–max) và thêm dòng tổng theo cấu hình (trung vị tổng chi phí các câu)
  - `bench/configs.ts`: cấu hình có hub cho phép `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`; bỏ `hub_run`
  - `bench/sample-questions.json`: thêm 3 câu mẫu trên fixture `tests/fixtures/mini-his` bắt buộc output lớn (chạy test có lỗi bằng fixture script, tìm một dòng trong log lớn sinh sẵn, tải trang từ server fixture cục bộ qua `hub_exec`)

- [x] **Step 1: Viết test**

```ts
test("runs are interleaved across configs", async () => { const order: string[] = []; await runBench({ ...opts, configs: ["hub", "real"], runs: 2, warmup: 1, spawn: fakeSpawn(order) }); expect(order.filter((x) => !x.endsWith("warmup"))).toEqual(["hub-q1-1", "real-q1-1", "hub-q1-2", "real-q1-2"]); });
test("warm-up runs are not counted", async () => { /* report rows have runs.length === runs */ });
test("report has a per-config total line", async () => { expect(report).toMatch(/tổng/i); });
test("hub configs allow the new tools and not hub_run", () => { const cmd = buildCommand(hubConfig).join(" "); expect(cmd).toContain("hub_exec"); expect(cmd).not.toContain("hub_run"); });
```

- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/bench-run.test.ts tests/bench-configs.test.ts` — Expected: FAIL
- [x] **Step 3: Viết thay đổi**
- [x] **Step 4: Chạy, thấy xanh** — cùng lệnh — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add bench tests && git commit -m "feat(bench): interleaved runs with warm-up"` — Expected: một commit

### Task 11: Đo thật trên máy anh Hai (controller chạy, cần Hai)

**Files:**
- Create: `~/.ctxhub/bench/<ngày>-tools/` ngoài repo: 5 câu cũ + ≥ 3 câu bắt buộc output lớn trên repo thật (không đưa vào repo)
- Modify: `sdlc/changes/2026-11-21-hub-context-tools/progress.md` (bảng đo)

**Interfaces:**
- Consumes: bộ đo Task 10, plugin của nhánh qua `--plugin-dir`

- [x] **Step 1: Hỏi Hai cho chạy (tài khoản Claude, ước tính chi phí)**
- [x] **Step 2: Chạy** — Run: `bun bench/run.ts --questions <dir>/questions.json --out <dir>/run --cwd ~/MedViet --runs 5 --warmup 1 --agents claude --configs hub,real --hub-plugin $PWD/plugin --hub-server ctxhub` — Expected: status ok mọi hàng
- [x] **Step 3: Ghi báo cáo** (R16: báo cáo, không chặn merge): trung vị tổng và min–max mỗi cấu hình; số lần gọi `hub_exec`/`hub_batch`/`hub_find_output` ở câu output lớn
- [x] **Step 4: Commit** — Run: `git commit -m "sdlc(hub-context-tools): measurements" -- sdlc/changes/2026-11-21-hub-context-tools/progress.md` — Expected: một commit

## Risks

- **Gỡ `hub_run` làm vỡ test cũ và hook**: Task 3 sửa test cũ có lý do theo spec R3; hook lời gọi thay thế có test.
- **Tìm kiếm gộp chậm vì server**: chờ tối đa 1,2 s, có test hub chậm/tắt.
- **SSRF qua DNS rebinding**: chấp nhận và ghi lại (spec); kiểm từng bước chuyển hướng.
- **Nâng cấp lược đồ kho làm mất dữ liệu cũ**: test DB 0.3.0 mở và tìm được.
- **Hook chậm thêm vì ghi `current_session`**: ghi trong try/catch, ca độ trễ ở Task 7.
- **Đo dao động**: 5 lượt + làm nóng + xen kẽ; R16 chỉ báo cáo.

## Proof

- R1: test adapter Codex/Antigravity sẵn có xanh sau Task 7
- R2: `tests/plugin-tool-exec.test.ts`, `tests/plugin-script-run.test.ts`
- R3: `plugin-tool-exec` "tools/list has hub_exec, not hub_run", "hook deny names hub_exec"
- R4: `tests/plugin-tool-batch.test.ts`
- R5: `tests/plugin-tool-index.test.ts`, `tests/plugin-tool-fetch.test.ts`
- R6: `tests/plugin-tool-find.test.ts`
- R7: `tests/plugin-tool-resume.test.ts`
- R8: `tests/plugin-tool-ops.test.ts` "stats …"
- R9: `plugin-tool-ops` "doctor …"
- R10: `plugin-tool-ops` "purge …", `plugin-store-v2` "purge …"
- R11: `plugin-hooks` skill test; diff `plugin/skills/`
- R12: `plugin-tool-ops` "read-only annotations", `plugin-tool-fetch`/`exec` annotations, `server-admin-init` "pre-allows exactly the five tools"
- R13: `plugin-tool-exec` secret/deny, `plugin-tool-index` refusals, `plugin-tool-resume` "journaled without its code", `server-usage-route`
- R14: `tests/plugin-latency.test.ts` (ca Task 7)
- R15: review cuối
- R16: `tests/bench-run.test.ts` + Task 11 báo cáo

## Bổ sung 2026-11-21: script gọi hub (R17–R19)

### Task 12: Đối tượng `hub` trong script

**Files:**
- Create: `plugin/core/script-sdk.ts` (preload: định nghĩa `globalThis.hub`)
- Modify: `plugin/core/script-run.ts` (JS/TS chạy `process.execPath --preload <script-sdk.ts> <file>`; truyền `CTXHUB_SDK_PROJECT=<projectDir>`, `CTXHUB_SDK_SESSION=<session>` qua env), `plugin/core/tools/exec.ts` (mô tả tool nêu `hub.*`)
- Test: `tests/plugin-script-sdk.test.ts`

**Interfaces:**
- Consumes: `openStore` (Task 1), `isBlockedAddress`/logic tải của `tools/fetch.ts` (Task 5; tách hàm dùng chung `fetchText(url, cfg): Promise<{text, status}>` nếu cần), `isSensitivePath`, `isInside`, `readConfig`/`readToken`
- Produces (trong script): `hub.find(q: string): Promise<unknown>`, `hub.symbol(name: string): Promise<unknown>`, `hub.impact(name: string): Promise<unknown>` — POST `tools/call` tool `hub` (mode find|symbol|impact, kèm project/repo suy từ `CTXHUB_SDK_PROJECT` như cầu nối) tới `/mcp`, chờ tối đa 5 s, trả `result` đã parse JSON; `hub.search(q: string, opts?: {id?: string}): {hits: {id,label,seq,text}[]}`; `hub.read(path: string, opts?: {offset?: number; limit?: number}): string` (trong dự án, từ chối secret, tối đa 50 MB); `hub.fetch(url: string): Promise<{text: string; status: number}>`. Lỗi → `throw new Error("<thông báo tiếng Việt>")`.

- [x] **Step 1: Viết test** — script `console.log((await hub.find("AddPrescription")).items.length)` với hub giả trả 2 mục → in `2`; `hub.search` tìm được output đã cất; `hub.read(".env")` ném lỗi secret; `hub.read("../x")` ném lỗi ngoài dự án; `hub.fetch("http://127.0.0.1/")` ném lỗi địa chỉ nội bộ; hub tắt → `hub.find` ném lỗi trong ≤ 6 s; shell script không có `hub` (không đổi hành vi).
- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/plugin-script-sdk.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `script-sdk.ts`, nối preload**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-script-sdk.test.ts tests/plugin-tool-exec.test.ts tests/plugin-script-run.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add plugin tests && git commit -m "feat(plugin): hub object in scripts"` — Expected: một commit

### Task 13: Lưu và lấy lại kết quả có tên

**Files:**
- Modify: `plugin/core/output-store.ts` (bảng `named(project, name, value, bytes, updated_at)`; `saveNamed`, `loadNamed`, `listNamed`; dọn 7 ngày trong `cleanup`), `plugin/core/script-sdk.ts` (`hub.save/load/list`), `plugin/core/tools/resume.ts` (mục "Đã lưu" liệt kê tên)
- Test: `tests/plugin-script-sdk.test.ts`, `tests/plugin-store-v2.test.ts`, `tests/plugin-tool-resume.test.ts`

**Interfaces:**
- Produces: `saveNamed(project: string, name: string, value: unknown): Promise<{bytes: number} | null>` (che secret trên chuỗi JSON; > 1 MB → throw; tên 1–80 ký tự `[\w.-]`), `loadNamed(project: string, name: string): unknown | undefined`, `listNamed(project: string): {name: string; bytes: number; updated_at: number}[]`; trong script `hub.save(name, value)`, `hub.load(name)`, `hub.list()`

- [x] **Step 1: Viết test** — script A `hub.save("endpoints", [..])`, script B `console.log(hub.load("endpoints").length)` in đúng; giá trị > 1 MB ném lỗi; tên sai ném lỗi; secret trong giá trị bị che khi load; khác dự án không thấy nhau; `hub_resume` có mục "Đã lưu" với tên; `cleanup` sau 8 ngày xóa.
- [x] **Step 2: Chạy, thấy đỏ**
- [x] **Step 3: Viết thay đổi**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/plugin-script-sdk.test.ts tests/plugin-store-v2.test.ts tests/plugin-tool-resume.test.ts`
- [x] **Step 5: Commit** — `feat(plugin): named results for scripts`

### Task 14: Skill, tài liệu, đo lại (controller chạy phần đo, cần Hai)

**Files:**
- Modify: `plugin/skills/ask/SKILL.md` (tra cứu nhiều bước → một `hub_exec` javascript dùng `hub.*`, lưu bằng `hub.save`), `AGENTS.md`, `docs/local-run.md`
- Test: `tests/plugin-hooks.test.ts` (skill ask nhắc `hub.find`, `hub.save`)

- [ ] **Step 1: Viết test skill** — Expected: FAIL rồi PASS sau khi sửa
- [ ] **Step 2: Sửa skill và tài liệu; chạy `bunx tsc --noEmit && bun test`** — Expected: 0 fail
- [ ] **Step 3: Commit** — `docs: hub scripts`
- [ ] **Step 4 (controller, hỏi Hai): đo lại** bộ 8 câu như Task 11, 5 lượt + làm nóng, ghi bảng so sánh vào progress.md
