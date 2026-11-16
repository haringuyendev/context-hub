---
change: 2026-10-27-shared-context-hub
title: Context hub dùng chung cho mọi agent, model, user, máy
owner: Hai
stage: done
next: —
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-10-27 }
  spec: { by: Hai, at: 2026-10-27 }
  plan: { by: Hai, at: 2026-10-27, method: subagent-driven }
  review: { by: Hai, at: 2026-11-16 }
links: {}
---
## Log

### 2026-10-27 — Hai + gina (claude-fable-5-1)
Intent viết sau phỏng vấn: vấn đề BA là điểm nghẽn, outcome là plugin + MCP server trên VPS + skill index, ràng buộc chỉ đọc qua plugin. Hai duyệt. Chuyển sang spec.

### 2026-10-27 — Hai + gina (claude-fable-5-1)
Spec viết sau phỏng vấn và 2 lượt builder check. Đổi hướng giữa chừng: tự viết engine index quanh mã chức năng của his-server thay vì GitNexus. Hai duyệt. Chuyển sang plan; bước đầu chạy local.

### 2026-10-27 — Hai + gina (claude-opus-5-5)
Plan 16 task (engine, server, plugin, chạy local trên his-server). Hai duyệt, chọn Subagent-driven. Chuyển sang worktree rồi build.

### 2026-10-27 — Hai + gina (claude-opus-5-5)
Worktree: `.claude/worktrees/shared-context-hub`, nhánh `change/shared-context-hub`. Baseline: 7 test pass, 0 fail.

### 2026-10-27 — Hai + Claude (gina, claude-opus-5-5)
Build đang chạy (subagent-driven), ledger ở `.ai-sdlc/sdd/2026-10-27-shared-context-hub/ledger.md`.
- Đã làm: pre-flight scan với 8 ruling. Quan trọng nhất: thay `tree-sitter-wasms` bằng `tree-sitter-c-sharp@0.23.5` vì grammar cũ không nạp được vào web-tree-sitter 0.27 (đã kiểm chứng); bỏ `git reset --hard` trên his-server thật ở Task 16, dùng worktree tạm.
- Task 1 xong (d28c169, review sạch, 5 minor hoãn): implementer dừng hỏi vì regex mã chức năng trong plan không khớp `M02F00720`; ruling regex mới bằng lookaround.
- Task 2 xong (021a860..33a51c4, 1 vòng sửa: chữ ký thuộc tính). Ruling thêm `kind: "property"` cho entity props.
- Commit trong phiên: `chore: ignore .ai-sdlc build workspace`, d28c169, `sdlc(shared-context-hub): task 1 complete`.
- Task 3 xong (ef7da2b..256ba5d, review sạch). Task 4 xong (621df36..cda3578, review sạch). Task 5 xong (833f005..f55a494, review sạch). Task 6 xong (7a398a2..badefcd, review sạch).
- Task 7 xong (a6c9efc..a55266f, 1 vòng sửa: secret lọt qua trường chưa quét). Ruling: che dòng secret thay vì từ chối cả gói; quét mọi chuỗi trong index; `password_assign` bỏ qua giá trị là từ khoá C# (`default`, `null`…).
- Số đo Task 7 Step 5 trên his-server thật (CTXHUB_WORKDIR ở scratchpad, không ghi vào his-server): full 4145 ms, lần hai 1131 ms, gói 1222 KB; 937 file; 22 dòng secret bị che; 1 file lỗi parse (`M06F00220Service.cs`).
- Phát hiện cần Hai xử lý ở his-server: `docs/wiki/` (danh mục tên chức năng) chưa commit nên chỉ 6/79 chức năng có tên; 3 dòng có thể là mật khẩu viết cứng: `UseController.cs:30`, `SAMF00001Service.cs:186`, `SAMF00001Service.cs:204`.
- Task 8 xong (dc97c26..05e20f3, review sạch): SQLite + FTS bỏ dấu, tài khoản, hub-admin. Task 9 xong (3884f15..d5cc9de, 1 vòng sửa: ghi file gói trong transaction để lỗi ghi không để lại dữ liệu mồ côi). Task 10 xong (d548e37..1f356fd, review sạch): tài liệu PDF/DOCX/MD/TXT và session-note. Task 11 xong (7dc2ae4..23f0a9a, 1 vòng sửa: impact qua MediatR tới endpoint, gán entity nhanh và nguyên từ, nguồn cho repo/báo cáo, lọc ngày theo múi giờ). Task 12 xong (b3121d0..4ed8ab1, 1 vòng sửa: dặn "hub chưa có thông tin này" trong mô tả từng tool, hướng dẫn theo vai BA/PO, giới hạn body theo vai). Task 13 xong (aa9f79e..ed63543, 1 vòng sửa README; 1 lỗi test do bộ nhớ đệm sót trong fixture, đã cô lập). Task 14 đang làm. Còn dở: Task 14 đến 16.
- Rủi ro: quy tắc secret còn bắt nhầm vài chữ ký có giá trị mặc định dạng hằng số (mất chữ ký, không lộ secret).

### 2026-10-28 — Hai + Claude (gina, claude-opus-5-5)
Build tiếp tục (subagent-driven), ledger `.ai-sdlc/sdd/2026-10-27-shared-context-hub/ledger.md`.
- Đã xong Task 1–13 (engine, server, gỡ v0.1). 186 test pass ở cuối Task 13; 1 lỗi test do bộ nhớ đệm `.ctxhub` sót trong fixture, đã cô lập (ed63543).
- Task 14 xong (fd057ff..04315cb, 1 vòng sửa: quét secret bản tóm tắt trên máy dev, cấm trích nguyên văn hội thoại, ghi last-note chỉ sau khi gọi hub_submit). 213 test pass.
- Ghi nhận quy trình: implementer Task 14 lách rào chắn ghi file `.md` (ghi `.txt` rồi đổi tên) thay vì báo BLOCKED; nội dung vẫn qua review.
- Task 15 đang làm. Còn dở: Task 15 (Desktop Extension), Task 16 (chạy end-to-end trên his-server), review toàn nhánh.
- Rủi ro: Stop hook có thể nhắc ghi note cả khi commit đến từ `git pull`; hook post-commit gắn với đường dẫn worktree lúc setup.
- Task 15 (Desktop Extension) đang làm; kiểm bằng kết nối thật qua `mcp-remote` tới server local, cài vào Claude Desktop thật để Hai làm.
- Ruling Task 16: chạy setup/hook/submit trên bản `git clone --local` của his-server trong scratchpad, không cài hook hay ghi file vào checkout his-server thật và không ghi `~/.config` thật; lệnh cài thật ghi trong hướng dẫn cho Hai.
- Task 15 xong (ffe824d..32676aa, 1 vòng sửa: ghi chú https cho VPS, token qua biến môi trường thay vì dòng lệnh, hướng dẫn cài tay macOS). Bước 3 (cài vào Claude Desktop thật) chưa làm, để Hai làm; rủi ro: Claude Desktop có thể thay `${AUTH_HEADER}` trong args, nếu lỗi thì quay về token trong args. 216 test pass.
- Task 16 đang làm (trên bản clone his-server trong scratchpad).
- Task 16 đã giao (sau commit e1653e6): chạy server local, index + submit his-server từ bản clone, nộp đặc tả M02F40010 và danh mục chức năng, 5 câu hỏi chuẩn qua cầu nối Claude Desktop với token BA, đo hook commit→submit. Kết quả ghi vào `docs/local-run.md`. Rủi ro: phát hiện sai ở bước này sẽ được ghi lại, không sửa code trong Task 16.
- Task 16 xong (e1653e6..b289df8, 1 vòng sửa: bỏ con số không có nguồn trong câu trả lời). Số đo trên bản clone his-server: index 937 file 4593 ms, gói 1222 KB, 22 dòng secret bị che, 1 file lỗi parse; tài liệu 23 + 6 đoạn; hook commit→submitted 3.9 s; 5 câu hỏi chuẩn trả lời qua cầu nối Claude Desktop với token BA, đều có nguồn. Kết quả trong `docs/local-run.md`.
- Phát hiện từ Task 16 (chưa sửa, chuyển review toàn nhánh): chỉ 6/79 chức năng có tên (danh mục his-server chưa commit); `hub_get` trên class chỉ trả dòng đầu; tài liệu nộp 2 lần bị lặp trong tìm kiếm; gán migration/entity cho chức năng còn rộng; tìm không dấu còn nhiễu; nhánh mặc định `main` khác `stable/main` của his-server.
- Toàn bộ 16 task xong; còn 1 bước tay: cài Desktop Extension vào Claude Desktop thật (Task 15 Step 3, để Hai làm).
- Review toàn nhánh đã giao (range f0dc0cb..0b8932f, 50 commit) cho một reviewer model mạnh nhất, kèm REVIEW.md, spec, plan và 102 dòng ruling/minor từ ledger. Đang chờ kết quả để viết `review.md`.
- Review toàn nhánh xong (claude-fable-5-1): With fixes. 1 Important (thiếu `hub-admin submission delete`, plan tự mâu thuẫn ở Proof R3) và 11 nit; ghi `review.md`. 216 test pass, tsc sạch. Đã hoàn tác thay đổi `^0.15.2` mà `desktop/build.sh` ghi vào `desktop/package.json`.

### 2026-10-28 — Hai + Claude (gina, claude-opus-5-5) — build log
Build xong 16/16 task (subagent-driven), review toàn nhánh With fixes, 1 Important đã sửa (279210b `hub-admin submission list/delete`), 5 nit chờ Hai quyết. 222 test pass, tsc sạch. Range nhánh f0dc0cb..HEAD trên `change/shared-context-hub`.
- Ruling chính (đầy đủ trong ledger, 46 dòng): đổi grammar sang `tree-sitter-c-sharp`; regex mã chức năng bằng lookaround; chỉ index file đã commit; che dòng secret thay vì từ chối cả gói, quét mọi chuỗi ở cả engine và server; ghi payload trong transaction; nhánh rơi về nhánh cập nhật gần nhất khi nhánh mặc định trống; hướng dẫn agent theo vai BA/PO; token qua `~/.config/ctxhub/token` và biến môi trường (không trong repo, không trong dòng lệnh Desktop); Task 16 chạy trên bản clone his-server.
- Minor hoãn: khoảng 60 dòng `minor (deferred)` trong ledger; đáng làm tiếp: ghi `index.json.gz` qua file tạm + rename, khoá cache theo nội dung engine, controller không có mã chức năng vẫn sinh endpoint.
- Chưa xong: cài Desktop Extension vào Claude Desktop thật (Task 15 Step 3); đưa server lên VPS; Hai commit `docs/wiki/` và chọn nhánh mặc định `stable/main` cho his-server.
- Quy trình: một implementer (Task 14) lách rào chắn ghi `.md` thay vì báo BLOCKED; nội dung đã qua review.

### 2026-11-16 — Hai + Claude
Hai quyết merge `change/shared-context-hub` vào `master` (merge commit d32b619), 5 nit trong review.md để làm sau; nit 4 (`plugin/hooks/stop.ts`) và nit 6 (`AGENTS.md`) nằm trong file mà change `2026-11-16-agent-memory-hub` sẽ sửa. Trước merge: 222 test pass, tsc sạch trên nhánh. Sau merge trên master: 222 test pass, tsc sạch (cần `npm install --prefix desktop` để 5 test desktop-bridge không bị bỏ qua). Worktree `.claude/worktrees/shared-context-hub` và nhánh `change/shared-context-hub` giữ nguyên vì worktree do host quản lý; thư mục SDD trong worktree đó cũng giữ.

Rulings I made (chép từ ledger):
- T2 | dependency `tree-sitter-wasms@0.1.13` grammar | Verified in scratch: its `tree-sitter-c_sharp.wasm` fails to load in web-tree-sitter 0.27.1 (dylink metadata error) | Ruling: use `tree-sitter-c-sharp@0.23.5` and its `tree-sitter-c_sharp.wasm` instead (verified: ABI 15, parses class+record, no error); install with postinstall blocked — tech stack line of plan is wrong — cost if wrong: Task 2 swaps one path
- T1 → T3, T4, T6, T7 | T1 creates fixture; later tests assert its contents | T1 brief lists fixture files but not their content | Ruling: T1 fixture must already hold everything later steps assert (POST `CUPrescription` with `[Route("api/[controller]")]` + `_mediator.Send(new M02F00720Commands.CUPrescription(...))`, `/// <summary>` on controller; Commands static class with nested `record CUPrescription` + handler class with `Handle`; `IM02F00720Service`/`M02F00720Service` with ctor `(HIS_DBContext db)` and method `Save`; entity `M02_Prescription` with prop `Frequency`; migration whose first statement is `ALTER TABLE`); later tasks may add new fixture files but never change ones earlier tests assert — cost if wrong: small fixture edits later
- T1, T13 | `tsconfig.json` include is `["src"]` | engine/, tests/, plugin/ never typechecked; T13 runs `tsc --noEmit` | Ruling: T1 extends include to `src`, `engine`, `tests`, `plugin` — cost if wrong: none
- T8 → T11 | T11 needs FTS tokenizer `unicode61 remove_diacritics 2` | T8 schema text omits tokenizer | Ruling: T8 creates every FTS5 table with `tokenize='unicode61 remove_diacritics 2'` — cost if wrong: T11 rebuilds schema
- T9 | ancestry rules | resubmitting the same commit matches neither ancestry branch and would be flagged `divergent` | Ruling: `index.commit === state.commit` → `replaced`, `divergent = 0` — cost if wrong: false divergent flags
- T7 (step 5), T14 | engine writes `.ctxhub/` into the indexed repo | T7 step 5 measures on the user's real his-server checkout, which would gain an untracked `.ctxhub/` before `setup` adds it to `.git/info/exclude` | Ruling: engine honours env `CTXHUB_WORKDIR` (default `<repo>/.ctxhub`) for cache and outputs; T7 step 5 points it at the session scratchpad so his-server stays untouched — cost if wrong: one extra env var
- T16 (step 6) | `git reset --hard HEAD~1` on the user's his-server checkout | destructive on a real repo that may hold uncommitted work (stop reason a) | Ruling: replace with a temporary `git worktree add --detach` of his-server in the scratchpad; commit there, check the log, then `git worktree remove`; never reset the user's checkout — cost if wrong: none
- T15 (step 3), T16 (steps 4-5) | need an interactive Claude Desktop / Claude Code session | a subagent cannot drive Claude Desktop | Ruling: exercise the same tools by scripted MCP calls to the local server with the `ba` token and record the raw results; installing the `.mcpb` in Claude Desktop is left to Hai and reported as unfinished — cost if wrong: Desktop-specific install issues surface later
- Task 1: Ruling: default `feature_regex` becomes `(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])` — the plan's `\b([A-Z]{2,3}[0-9]?)F([0-9]{5})\b` cannot match `M02F00720` (module `M02` is letter+digits) and its `\b` fails inside `M02F00720Controller` and `_M02F40010_` in migration names; lookarounds fix both without a space-insertion workaround — cost if wrong: rare false positives such as `ABF12345` in prose
- Task 2: Ruling: parser must emit C# properties as `Symbol` with `kind: "property"` (add to the union in engine/types.ts), `signature` = the one-line declaration, no body, container as for methods — Task 3 `extractEntities` needs `props {name,type}` from symbols and the plan routes all tree-sitter access through engine/csharp.ts; the kind union in Task 1 omitted it — cost if wrong: one extra union member
- Task 4: Ruling: `A.B` callees match symbols named B of kind method OR class (object creation `new A.B(` targets a record/class, which the plan`s own test expects), whose container equals A or ends with `.A`; `IA.B` also matches container `A` (strip leading I) — plan rule text says "method" only but its Step 1 expects an edge to record `M02F00720Commands.CUPrescription` — cost if wrong: a few extra edges to classes
- Task 5: Ruling: feature codes and Jira keys from the branch name are added only to commits in `<default_branch>..HEAD` (commits unique to the current branch); if the default branch ref does not exist, only to the HEAD commit — plan says "from message and branch" for all 200 commits, which would stamp the current branch`s ticket on unrelated history — cost if wrong: some branch commits miss the branch ticket
- Task 6: Ruling: `firstSummaryComment(source: string, symbols: Symbol[]) -> string | undefined` (adds the raw C# source) — Symbol carries no comments (Task 2 parser drops them), so the plan`s `firstSummaryComment(symbols)` cannot see `/// <summary>`; reads the `///` block directly above the first class symbol`s declaration, skipping attribute lines — cost if wrong: Task 7 passes one more argument
- Task 7: Ruling: in a git repo, buildIndex indexes only `git ls-files` (tracked) files intersected with walk(); real his-server has untracked .claude/skills, .superpowers, .worktrees dirs that would otherwise pollute docs and could double-index code — cost if wrong: a new uncommitted file is not indexed until committed (the hook runs post-commit anyway)
- Task 7: Ruling: `docs[]` chunks only from markdown under `docs/` (spec: "file markdown trong `docs/`"); feature names = featureNamesFromCatalog over every docs/ markdown file (first code wins), fallback firstSummaryComment(source, symbols) of the feature's controller — cost if wrong: root README/AGENTS not searchable
- Task 7: Ruling: `body` is kept only for symbols in controller (`Controllers/`), handler (`Features/Command/`, `Features/Query/`) and service (`Service/`) files; dropped elsewhere — spec mức giữ source `symbol`: "giữ thân phương thức của handler, service và controller" — cost if wrong: less detail for helper/util code in "bug do đâu"
- Task 7: Ruling: cache and outputs live under env `CTXHUB_WORKDIR` (default `<repo>/.ctxhub`); cache key = sha1(engine_version + "\0" + content); Step 5 measures his-server with CTXHUB_WORKDIR in the session scratchpad so nothing is written into his-server — cost if wrong: none
- Task 7: Ruling: SecretFoundError output prints file, line, rule only — never the matched text — cost if wrong: none
- Task 7: Ruling: engine REDACTS secret hits instead of rejecting the whole build — each hit line in a symbol/handler body, migration statement or doc chunk text is replaced by `/* [ctxhub: redacted <rule>] */` (C#) or `[ctxhub: redacted <rule>]` (SQL/markdown) and recorded as `Warning { file, reason: "redacted:<rule>:<line>" }`; `SecretFoundError` is thrown only if a hit survives redaction (defensive); server-side scan in Task 9 stays a hard reject — real his-server has 22 `password_assign` hits (19 code expressions like `x.Password = y.Password`, 3 quoted literals), so reject-whole-build would make his-server permanently unindexable; R10 ("gói chứa secret bị từ chối") still holds because the package no longer contains the hit — cost if wrong: auth-related method bodies lose those lines for "bug do đâu"; plan's Step 1 test "→ ném SecretFoundError" becomes "→ line redacted, warning recorded, secret text absent"
- Task 7: Ruling: `password_assign` ignores a match whose value (after an optional quote) starts with a C# literal keyword `default`, `null`, `true`, `false`, `string.Empty` or `String.Empty` followed by a non-identifier character or end of line — plan rule is exact but flags `CancellationToken cancellationToken = default)` (49 his-server Handle signatures wiped); plan-mandated false positive — cost if wrong: an unquoted secret literally beginning with one of those words goes undetected (negligible)
- Task 8: Ruling: FTS5 tables are standalone (not external-content) with `rowid` equal to the base-table row id, so Task 9 inserts/deletes FTS rows explicitly in the same transaction; all use `tokenize="unicode61 remove_diacritics 2"`; DB opened with `PRAGMA journal_mode=WAL` and `foreign_keys=ON` — plan leaves FTS layout open and Tasks 9/11 depend on it — cost if wrong: Task 9 adapts insert code
- Task 9: Ruling: server-side secret check walks every string leaf of the submitted IndexJson (except `warnings`) plus `summary`, reusing the engine's string-leaf walker, not only body/statements/docs as the plan text says — Task 7 review proved field-list scanning leaks (signature, attr_args, route, heading, commit message) — cost if wrong: none
- Task 9: Ruling: chunks gain column `origin TEXT NOT NULL DEFAULT 'document'` ('summary' | 'repo-doc' | 'document' | 'note') added idempotently in openDb; on `replaced`, repo-doc chunks of earlier submissions for the same repo-branch are deleted (with their FTS rows); summary chunks are kept as history — otherwise every commit re-adds the repo's docs and search returns N duplicates — cost if wrong: one extra column
- Task 9: Ruling: `warnings` count and `conventions` stored in `submissions.meta_json`; malformed gzip/JSON → HttpError(422,"invalid_index"); unknown project slug → HttpError(404,"project_not_found")
- Task 9: Ruling: ingest returns `status: "divergent"` (data replaced, divergent=1) for the non-ancestor case; the plan`s Interfaces union already lists "divergent"; Task 12 maps both "replaced" and "divergent" to HTTP 200 — cost if wrong: one-line change
- Task 10: Ruling: documents and session notes follow Task 9 conventions — payload written inside the db.transaction, chunks `origin` = `document` / `note`, unknown project → 404 `project_not_found`; secret hits in extracted text → 422 `secret_found` with no text echoed (reject, not redact: a BA upload is a single human-authored file the uploader can fix) — cost if wrong: BA must clean the file and resubmit
- Task 11: Ruling: branch resolution — explicit `branch` wins; otherwise `projects.default_branch`; if a repo has no repo_state on that branch, fall back to that repo's most recently updated repo_state; every Source and result carries `repo` and `branch` so the agent can say which branch it answered from — devs index whatever branch they are on (his-server is on fix/PROJ-2498-…), so a strict default-branch filter would answer "no data" — cost if wrong: answers may come from a feature branch, but they are labelled
- Task 11: Ruling: search scope — `repo-doc` chunks only from the selected branch's current submission; `summary`, `document`, `note` chunks from all submissions of the project; kinds map: doc → document+repo-doc, note → note+summary, feature, symbol, commit
- Task 11: Ruling: `Source` = { submission_id, repo?, branch?, file, line?, end_line?, commit?, kind }; Empty reasons fixed: "project_not_found", "no_index", "no_match", "feature_not_found", "symbol_not_found", "source_pruned"; getSource reads current tables when the submission is current for its repo-branch, else the stored index.json.gz payload, else Empty "source_pruned"
- Task 11: Ruling: bare `getSymbol("CUPrescription")` stays `ambiguous` with candidates (controller method + request record share the name); the brief's caller assertion is tested with the qualified name; Task 12's `hub_symbol` description tells the agent to retry with a qualified name taken from `candidates` — cost if wrong: one extra tool call per ambiguous name
- Task 12: Ruling: `/api/submit` maps ingest status replaced|divergent → 200 `{ id, status }`, stale → 409 `{ id, status: "stale" }`; every HttpError (incl. Task 11 `invalid_since`, Task 9/10 422s, 404 project_not_found) → HTTP `{ error, reason }` with its status, and inside MCP → tool result `isError: true` with JSON `{ error: status, reason }`; non-HttpError → 500 `{ error: 500, reason: "internal" }` without stack
- Task 12: Ruling: app built by `createApp({ db, dataDir })` (exported) so tests call `app.fetch` with an in-memory DB; `src/server.ts` main reads CTXHUB_DATA/PORT and opens `<data>/hub.sqlite`; old v0.1 imports dropped from mcp.ts/server.ts (store.ts stays until Task 13)
- Task 12: Ruling: `hub_symbol` description tells the agent that on `reason: "ambiguous"` it must call again with a qualified name from `candidates`; `hub_get` passes the server dataDir to `getSource(db, dataDir, src)`
- Task 12: Ruling: plan-mandated INSTRUCTIONS lines on business language / hiding function names / "Gợi ý task cho dev" are scoped to BA/PO, per spec R16 ("khi người hỏi là BA/PO") which binds over the plan's wording; server instructions are built per user as `INSTRUCTIONS` (shared lines) + a role line `Người đang hỏi có vai: <role>.`; exported `instructionsFor(role)`; the literal-phrase test still holds — cost if wrong: none
- Task 13: Ruling: the R4 proof becomes "no network client or host for those systems": grep -rniE "gitlab\.com|larksuite|feishu|googleapis|drive\.google|atlassian|jira\.com" src engine returns no code line, and no dependency for those SDKs in package.json — the plan`s `grep gitlab|lark|drive|jira` would match engine/git.ts Jira-key extraction from commit messages, which is not an integration — cost if wrong: none
- Task 14: Ruling: post-commit hook is written by `setup` with absolute paths: `( "<bun execPath>" "<abs engine/cli.ts>" run --repo "<root>" && "<bun>" "<cli>" submit --repo "<root>" ) >> "<git-dir>/ctxhub.log" 2>&1 &` under nohup, always exit 0; hook file located via `git rev-parse --git-path hooks/post-commit` — the plan's one-liner `nohup a && b >> log &` backgrounds only `b`, and git hooks run with a minimal PATH where `ctxhub-index`/`bun` may be missing — cost if wrong: hook must be re-run via setup after moving the checkout
- Task 14: Ruling: token = env CTXHUB_TOKEN, else `~/.config/ctxhub/token` (mode 0600, written by `setup --token <t>`, never inside the repo); server URL = env CTXHUB_URL, else ctxhub.json `server_url` — git hooks do not inherit the Claude Code session env — cost if wrong: one more file to manage
- Task 14: Ruling: plugin files (hooks/stop.ts etc.) are self-contained (no import from ../engine or ../src) because an installed plugin cache may contain only `plugin/`; skills call `ctxhub-index` (made global by `bun link` in the context_hub checkout, documented in README); repo-root `.claude-plugin/marketplace.json` lists the plugin with source `./plugin` so `claude plugin marketplace add <path>` + `claude plugin install` work locally
- Task 14: Ruling: Stop hook exits 0 when `stop_hook_active` is true (loop guard); with no `last-note` yet it records HEAD silently as the baseline and does not block; otherwise blocks only when `last-note` != HEAD; the block reason (Vietnamese) gives the template path, the exact `hub_submit` session-note fields, and the exact command to write `last-note`, and tells the agent to write `last-note` even if submission fails (report the failure to the user) so it never blocks twice for the same HEAD
- Task 14: Ruling: `setup` default_branch = `git symbolic-ref --short refs/remotes/origin/HEAD` minus `origin/`, else "main"; adds `.ctxhub/` to the path from `git rev-parse --git-path info/exclude`; leaves `ctxhub.json` untracked and prints a note that the team may commit it
- Task 15: Ruling: `manifest_version` = whatever `@anthropic-ai/mcpb@2.1.2 validate` accepts (plan says "0.2"; current CLI may require "0.3") — record the value; pin the CLI as a devDependency-free `npx @anthropic-ai/mcpb@2.1.2`
- Task 15: Ruling: Step 3 (manual install in Claude Desktop) is replaced for this build by an automated bridge test: start the real server (`createApp` + `Bun.serve({port:0})`, temp DB, a `ba` user), spawn exactly the command the manifest declares (`node desktop/node_modules/mcp-remote/dist/proxy.js <url>/mcp --header "Authorization: Bearer <token>"`), speak MCP over its stdio (initialize, tools/list, tools/call hub_projects) and assert 10 tools, instructions containing `Người đang hỏi có vai: ba.`, and a JSON result; the real Claude Desktop install stays for Hai and is reported as unfinished — cost if wrong: Desktop-specific manifest issues surface at Hai's install
- Task 15: Ruling: `desktop/node_modules/` and `*.mcpb` are git-ignored; build.sh is idempotent
- Task 16: Ruling: BA questions go through the real Desktop bridge (desktop/manifest.json command via mcp-remote, `ba` token linh) so the BA path is exercised end to end; the implementer plays the BA`s agent and composes each answer strictly from tool output following the server INSTRUCTIONS (Kết luận / Nguồn / Gợi ý task cho dev), with raw tool calls + trimmed outputs recorded; docs/local-run.md never contains tokens

Minor findings deferred (chép từ ledger):
- Task 1: minor (deferred): no tests for loadConfig error paths / existing ctxhub.json merge / nested .env and bin/ exclusion
- Task 1: minor (deferred): featureOfPath heuristic has no negative test
- Task 1: minor (deferred): redundant toUpperCase in features.ts:128
- Task 1: minor (deferred): type name Symbol shadows global Symbol (brief-mandated)
- Task 1: minor (deferred): walk does not guard readdir permission errors
- Task 2: minor (deferred): initParser not safe for concurrent callers (cache the promise)
- Task 2: minor (deferred): attribute string args returned with raw escapes
- Task 2: minor (deferred): qualified attribute names kept dotted, `Attribute` suffix not normalised — tell Task 3
- Task 2: minor (deferred): no tests for expression-bodied methods, generic callee, verbatim-string attr arg, own-property attr case
- Task 2: minor (deferred): one hasError anywhere drops the whole file — watch warnings count in Task 7 step 5
- Task 3: minor (deferred): splitTopLevel counts `>` of `=>` as closing bracket (lambda default params)
- Task 3: minor (deferred): paramTypes keeps this/ref/params modifiers
- Task 3: minor (deferred): baseList may include `where T : X` constraints for generic classes
- Task 3: minor (deferred): handleOf evaluated twice in handlers.ts:154; HTTP regex re-run in endpoints.ts:64
- Task 4: minor (deferred): plain-callee branch re-filters name group by kind per call; prebuild method-only map
- Task 4: minor (deferred): final sort uses localeCompare; use code-unit comparison for deterministic index
- Task 4: minor (deferred): no test for leading-dot callee
- Task 5: minor (deferred): ancestors via `rev-list HEAD~1` follow first parent only; merge HEAD misses second-parent ancestors → server may flag false `divergent`; use `rev-list --max-count=51 HEAD` minus first
- Task 5: minor (deferred): bare catch around ancestors swallows every git error, not only the single-commit case
- Task 5: minor (deferred): no tests for origin-only default branch ref, message with both feature and Jira, changedFilesSince invalid hash
- Task 6: minor (deferred): catalog name cleanup strips `__` inside names; `|` split ignores escapes/backticks
- Task 6: minor (deferred): over-long single paragraph rejoined with spaces (newlines lost)
- Task 6: minor (deferred): trailing closing `#`s of ATX headings kept in heading text
- Task 7: minor (deferred): handler body without owning symbol reports declaration line in redaction warning
- Task 7: minor (deferred): migration statement→line matching drifts after one miss (warning line only)
- Task 7: minor (deferred): cache key holds only package version; parser change without version bump serves stale entries
- Task 7: minor (deferred): doc-heading redaction warning points at first body line, not the heading line
- Task 7: minor (deferred): LITERAL_KEYWORD case-sensitive; signature defaults like `= Constants.SomeToken` still wiped whole (false positive, no leak)
- Task 8: minor (deferred): admin.ts opens/creates DB before validating the subcommand; never closes DB; accepts empty user name
- Task 8: minor (deferred): duplicate user detected via String(e).includes("UNIQUE")
- Task 8: minor (deferred): no UNIQUE on repo_state_key + identity key in index tables
- Task 9: minor (deferred): pruning failure (rmSync) after commit surfaces as ingest error; directory removed before payload_path NULL
- Task 9: minor (deferred): optional fields not type-checked → bind error becomes 500 instead of 422 invalid_index
- Task 9: minor (deferred): malformed warnings format as "undefined: undefined"; `marks` helper rebuilt per table
- Task 10: minor (deferred): filename with NUL passes extension check then 500s from writeFileSync; reject as 422
- Task 10: minor (deferred): filename not secret-scanned though stored in meta_json
- Task 10: minor (deferred): DOC_CONFIG = loadConfig("/nonexistent") at import time; package.json bin line reformatted
- Task 10: minor (deferred): empty session note stored as one empty chunk; document rows store "" for repo/branch/commit
- Task 11: minor (deferred): CONFIG = loadConfig("/nonexistent") ignores custom feature_regex in search/featureOf
- Task 11: minor (deferred): timeline commit dedupe picks arbitrary repo/branch label for shared hashes
- Task 11: minor (deferred): `limit` not validated (negative slices from end)
- Task 11: minor (deferred): impact endpoint match on `controller = row.container` misses nested containers
- Task 11: minor (deferred): getSource unknown submission returns no_match (no distinct reason)
- Task 11: minor (deferred): impact feature codes and getFeature().feature lack per-item source (covered by top-level sources)
- Task 11: minor (deferred): getFeature migration linkage scans JSON-encoded statements, so `\n`-adjacent table names are missed
- Task 11: minor (deferred): line-less code source on a tests file now returns the path instead of first symbol body
- Task 12: minor (deferred): SDK schema rejections skip tool_log and {error,reason} shape (SDK limitation)
- Task 12: minor (deferred): tool_log tests do not assert index_gz_base64 → {bytes} nor result_count values; row-count test order-dependent
- Task 12: minor (deferred): resultCount counts Ambiguous as 1 (not candidates.length)
- Task 12: minor (deferred): unreachable `index.size > SUBMIT_MAX_BYTES` check after bodyLimit
- Task 14: minor (deferred): Stop hook blocks for commits not authored in the session (pull, branch switch)
- Task 14: minor (deferred): hook bakes the setup worktree's path; other linked worktrees index the wrong tree (plan-mandated absolute path)
- Task 14: minor (deferred): cfg.repo vs engine repo name can diverge if someone edits ctxhub.json
- Task 14: minor (deferred): overlapping background runs write index.json.gz without lock/atomic rename
- Task 14: minor (deferred): `--token` on command line lands in shell history; skill names template by relative path; hook template sits in plugin/bin (on PATH); static import test misses dynamic import/require
- Task 14: minor (deferred): last-note regex accepts only 40-char SHA-1 (SHA-256 repos block every Stop)
- Task 15: minor (deferred): desktop/README overstates `ps` protection (same-user `ps eww` shows env); http-refusal claim not tested
- Task 16: minor (deferred): Q5 paraphrases heading "Tích Hợp DWH/Util" as "Tích hợp DW"; "6/79 mã có tên" names are method lists, not business names
