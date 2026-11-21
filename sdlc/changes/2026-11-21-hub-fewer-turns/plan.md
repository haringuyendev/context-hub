# Plan: Chế độ gộp sẵn của tool `hub` (from spec.md 2026-11-21)

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Goal:** Tool `hub` trả lời câu "tính năng X" và "X ảnh hưởng gì" trong một lần gọi (mode `feature`, `overview`), agent được hướng tới hai mode này, đo lại số lượt.

**Architecture:** Hai hàm truy vấn mới trong `src/queries/` ghép dữ liệu thô từ `getFeature`, `listFeatures`, `getSymbol`, `findFlows`, `graphImpact`, `fileHistory`; `src/hub-tool.ts` thêm hai mode và cắt trả lời một lần bằng `pageObject` (4.096 byte, `more`). Mô tả tool, `instructionsFor`, skill `ask`, AGENTS.md cập nhật.

**Tech Stack:** Bun + TypeScript, SQLite, MCP SDK.

**Spec:** `sdlc/changes/2026-11-21-hub-fewer-turns/spec.md`

## Global Constraints

- Mỗi câu trả lời ≤ 4.096 byte; không cắt giữa một mục; phần dư vào `more`. (R2)
- Mọi khẳng định code có nguồn (repo/file/dòng/commit) và `staleness`; bảng của tính năng gắn `resolution: "by-name"`.
- Chỉ đọc; không thêm hook, không đổi quyền. (R6)
- Test dùng thư mục tạm/DB tạm; không dữ liệu MedViet trong repo; test đỏ thì sửa code.
- Không dùng python/timeout/curl/wget; không đặt tên helper `declare`.

## Review Focus

1. Tính năng có hàng trăm endpoint → trả lời ≤ 4 KB, endpoint đầu còn đủ nguồn, `more` lấy được phần sau.
2. Tên trùng (tính năng hoặc symbol) → `candidates`, không tự chọn.
3. Repo chưa có đồ thị → `graph: "absent"`, các phần khác vẫn có.
4. `overview` với `file:dòng` ngoài mọi symbol → lý do rõ, không lỗi.
5. Hub nhiều dự án, thiếu `project` → 422 như mode cũ.

## Files that change

| File | Việc |
|---|---|
| `src/queries/feature-overview.ts` (mới) | `featureView`: gom endpoint, handler, callees, flows, bảng, file |
| `src/queries/symbol-overview.ts` (mới) | `symbolOverview`: ba nhánh symbol / file / file:dòng |
| `src/hub-tool.ts` | Mode `feature`, `overview`; `MODE_BYTES`; mô tả tool |
| `src/mcp.ts` | `instructionsFor` thêm quy tắc chọn mode |
| `plugin/skills/ask/SKILL.md`, `AGENTS.md` | Hướng dẫn, số mode |
| `plugin/.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, `package.json` | 0.5.0 |
| `tests/server-hub-overview.test.ts` (mới), `tests/server-hub-tool.test.ts`, `tests/plugin-hooks.test.ts` | Test |

## Order of work

### Task 1: Mode `feature`

**Files:**
- Create: `src/queries/feature-overview.ts`
- Modify: `src/hub-tool.ts` (thêm `feature` vào `HubMode`, `HUB_MODES`, `MODE_BYTES` = 4096, nhánh xử lý)
- Test: `tests/server-hub-overview.test.ts`

**Interfaces:**
- Produces: `featureView(db: Database, project: string, q: string, branch?: string): FeatureView | Ambiguous | Empty` với `FeatureView = { feature: {code, name}, endpoints: {method, path, handler, source}[], callees: {name, source}[], flows: unknown[], graph?: "absent", tables: {name, resolution: "by-name", source}[], files: string[], staleness }`; `Ambiguous = { reason: "ambiguous", candidates: {code, name}[] }`. Mode `hub({mode:"feature", q})` dựng `lists` theo thứ tự endpoints, callees, flows, tables, files rồi `pageObject` một lần với 4.096 byte, cursor `hub:feature`.

- [x] **Step 1: Viết test** trên fixture `mini-his` đã nạp (theo cách test hub hiện có): mã tính năng → có endpoint với nguồn, callees của `Handle`, bảng `by-name`, `staleness`; tên khớp nhiều tính năng → `candidates`; tính năng 300 endpoint tổng hợp → ≤ 4.096 byte và `more` trả phần sau không trùng; repo không đồ thị → `graph: "absent"`; thiếu project trên hub 2 dự án → 422.
- [x] **Step 2: Chạy, thấy đỏ** — Run: `bun test tests/server-hub-overview.test.ts` — Expected: FAIL
- [x] **Step 3: Viết `featureView` và nhánh mode**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/server-hub-overview.test.ts tests/server-hub-tool.test.ts` — Expected: PASS
- [x] **Step 5: Commit** — Run: `git add src tests && git commit -m "feat(server): hub mode feature"` — Expected: một commit

### Task 2: Mode `overview`

**Files:**
- Create: `src/queries/symbol-overview.ts`
- Modify: `src/hub-tool.ts`
- Test: `tests/server-hub-overview.test.ts`

**Interfaces:**
- Consumes: `getSymbol`, `graphImpact`, `fileHistory`
- Produces: `symbolOverview(db, project, q, scope): SymbolOverview | Ambiguous | Empty` với `SymbolOverview = { target: {kind: "symbol"|"file", name?, file, line?}, callers, callees, impact: {risk, counts, flows, routes, cross_repo, epistemic, depth1}, changes: {commit, date, message}[] (≤5), notes, knowledge, features, staleness }`. Nhánh: đường dẫn (có `/` và đuôi file, tồn tại trong `files`) → file; `path:dòng` → symbol bao dòng (lý do rõ khi không có); còn lại → symbol. Mode `hub({mode:"overview", q})` cắt một lần 4.096 byte, cursor `hub:overview`.

- [x] **Step 1: Viết test** — symbol → callers, impact tầng 1, ≤5 thay đổi, nguồn; đường dẫn → lịch sử file + impact tối đa 3 symbol; `file:dòng` trong một method → symbol đó; dòng ngoài mọi symbol → lý do; tên trùng → `candidates`; câu trả lời lớn ≤ 4.096 và `more` hoạt động.
- [x] **Step 2: Chạy, thấy đỏ**
- [x] **Step 3: Viết `symbolOverview` và nhánh mode**
- [x] **Step 4: Chạy, thấy xanh** — Run: `bun test tests/server-hub-overview.test.ts tests/server-hub-tool.test.ts`
- [x] **Step 5: Commit** — `feat(server): hub mode overview`

### Task 3: Hướng dẫn, tốc độ, phiên bản

**Files:**
- Modify: `src/hub-tool.ts` (mô tả: "Câu về một tính năng → mode feature; 'sửa X ảnh hưởng gì / X dùng ở đâu' → mode overview; gọi một lần trước khi tự nối nhiều mode hay grep", đặt trước danh sách mode cũ), `src/mcp.ts` `instructionsFor` (cùng quy tắc, một dòng), `plugin/skills/ask/SKILL.md` (cùng quy tắc, sửa chỗ ghi số mode), `AGENTS.md`, version 0.5.0 ở ba manifest
- Test: `tests/server-hub-tool.test.ts` (mô tả nhắc `feature` và `overview`), `tests/plugin-hooks.test.ts` (skill ask nhắc hai mode), `tests/server-hub-overview.test.ts` (tốc độ)

- [x] **Step 1: Viết test** — mô tả tool và instructions chứa "mode feature" và "mode overview"; skill ask chứa cả hai; trên dữ liệu `tests/hub-synthetic.ts`, p95 của 20 lần gọi mỗi mode < 1.000 ms.
- [x] **Step 2: Chạy, thấy đỏ**
- [x] **Step 3: Sửa mô tả, instructions, skill, AGENTS.md, version**
- [x] **Step 4: Chạy toàn bộ** — Run: `bunx tsc --noEmit && bun test` — Expected: 0 fail (ca thời gian chập chờn khi máy tải: chạy riêng, ghi số)
- [x] **Step 5: Commit** — `feat: guide agents to hub feature/overview; 0.5.0`

### Task 4: Đo lại (controller chạy)

- [x] **Step 1: Chạy** — Run: `bun bench/run.ts --questions ~/.ctxhub/bench/2026-11-21-tools/questions.json --out <dir> --cwd ~/MedViet --runs 5 --warmup 1 --agents claude --configs hub,real --hub-plugin $PWD/plugin --extra-plugins ~/.claude/plugins/cache/context-mode/context-mode/2.2.0 --hub-server ctxhub` (hub đang chạy phải là code của nhánh) — Expected: ok mọi hàng; kiểm raw real có context-mode
- [x] **Step 2: Ghi báo cáo** — số lượt, token đọc lại, chi phí theo câu; số lần gọi mode feature/overview; model; so với 2026-11-21-tools2 (cùng model)

## Risks

- Agent vẫn không chọn mode mới: Task 4 đo đúng điều này; mô tả đặt quy tắc lên đầu.
- `tableLinks` chậm trên hub lớn: test tốc độ ở Task 3.
- Hub thật chạy code master: đo phải khởi động lại hub bằng code nhánh (Task 4 ghi rõ).

## Proof

- R1: `tests/server-hub-overview.test.ts` (Task 1–2)
- R2: ca 300 endpoint và câu trả lời lớn + `more`
- R3: ca `candidates`, `graph: "absent"`
- R4: `tests/server-hub-tool.test.ts` mô tả + instructions
- R5: `tests/plugin-hooks.test.ts` skill ask
- R6: diff không có hook/quyền mới
- R7: ca tốc độ Task 3
- R8: Task 4 báo cáo
- R9: không đổi gói Codex/Antigravity (diff)
