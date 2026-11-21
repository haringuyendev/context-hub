---
change: 2026-11-20-hub-sandbox
title: Hộp cách ly output trong Context Hub (thay context-mode)
owner: Hai
stage: done
next: không còn (merge vào master). Follow-up: đo lại với câu bắt buộc output lớn; quyết gỡ context-mode sau khi dùng thật.
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-20 }
  spec: { by: Hai, at: 2026-11-20 }
  plan: { by: Hai, at: 2026-11-20 }
  review: { by: Hai, at: 2026-11-21 }
---

## Log

### 2026-11-20 — Hai + Claude
Viết intent: hộp cách ly output trong Context Hub thay context-mode, chỉ cho Claude Code, hook chặn như context-mode, output gốc ở máy dev, server chỉ nhận số đo và kết luận ngắn. Hai duyệt. Còn mở cho spec: chặn những lệnh nào / theo ngưỡng; công tắc tắt chặn.

### 2026-11-20 — Hai + Claude (spec)
Viết spec.md (R1–R14): hai lớp chặn cho Claude Code, hub_run/hub_find_output trong cầu nối MCP, kho ở máy dev, ba công tắc. Builder check 10 câu: 8 tự trả lời (đánh dấu quyết định của Claude), 2 hỏi Hai: cho phép sẵn hub_run; không chặn Read file mã nguồn. Hai duyệt.

### 2026-11-20 — Hai + Claude (plan)
Viết plan.md 10 task (Task 1 thử hook, Task 10 đo thật cần Hai). Hai duyệt plan, cách làm subagent-driven (implementer Sonnet, Claude điều phối).
- 2026-11-20: worktree .claude/worktrees/hub-sandbox, nhánh change/hub-sandbox từ 3e6022d. Baseline: tsc sạch, 1161 pass / 2 fail: (1) package.json còn 0.1.0 trong khi plugin 0.2.0 (lỗi của lần phát hành 0.2.0) → sửa 272952e; (2) plugin-latency parent folder chập chờn khi máy tải, chạy riêng 3/3 pass.

### 2026-11-20 — Hai + Claude (build)
- Task 1 xong (fffe50c): deny tới model; updatedMCPToolOutput chỉ cho MCP, Bash không; Read offset/limit đủ để Edit. Ruling: Task 8 chỉ thay output MCP bên thứ ba.
- Sửa package.json 0.2.0 (272952e).
- Task 2 code xong (09f8d63, 8 test, suite 1171 pass/0 fail), chưa review. Dừng vì hết hạn mức sử dụng.

### 2026-11-20 — Hai + Claude (build, tiếp)
- Task 2 review sạch, complete (09f8d63).
- Task 3 code 33e92cf; review cần sửa 3 Important (cắt dòng dài bậc hai, find nuốt lỗi DB, nhãn chưa che secret) — chờ Task 4 xong mới sửa.
- Task 4 implementer đang chạy. Rủi ro: test plugin-latency chập chờn khi chạy cả suite.

### 2026-11-20 — Hai + Claude (build, tiếp 2)
- Task 4 code 7ebd1aa (runInSandbox; suite 1191 pass/0 fail), đang review.
- Task 3 vòng sửa 1 đang chạy (3 Important).
- Rủi ro: excerpt trả agent lấy từ output gốc chưa che (chỉ bản trong kho được che) — chờ review quyết.

### 2026-11-20 — Hai + Claude (build, tiếp 3)
- Task 3 complete sau vòng sửa 1 (08f8aab: cắt dòng tuyến tính, find chỉ nuốt lỗi cú pháp FTS, nhãn được che).
- Task 4 vòng sửa 1 đang chạy: test intent, nhánh kho null, nhánh không khớp, tiến trình nền báo nhầm 124, trần 50 MB, find không bọc, nhãn cắt trước khi che.

### 2026-11-20 — Hai + Claude (build, tiếp 4)
- Task 4 complete sau vòng sửa 1 (d3e1bde). Task 1–4 xong, đã tick plan.
- Task 5 (route /api/usage) đang chạy. Minor hoãn: tiến trình nền mồ côi sau khi lệnh xong; lệnh vượt trần báo 137.

### 2026-11-20 — Hai + Claude (build, chờ)
- Task 5 code xong, implementer đang chạy toàn bộ test; chưa review. Không có commit mới của controller.
- 2026-11-20: Task 5 suite đầy đủ có 2 fail, implementer đang chạy lại để xác định (có thể do tải máy). Chưa review.

### 2026-11-20 — Hai + Claude (build, tiếp 5)
- Task 5 complete (ef7a5f1, /api/usage). Task 6 complete (7a49617, hub_run + hub_find_output trong cầu nối; suite 1213 pass/0 fail). Ruling: giữ hai test cầu nối cũ đã sửa (14→16 tool; hub tắt vẫn trả tools/list) vì spec đổi hành vi — Hai xem ở finish.
- Task 7 (quy tắc chặn trước) đang chạy.

### 2026-11-20 — Hai + Claude (build, tiếp 6)
- Task 7 code 8fd50e1 (suite 1220/0); review cần sửa: lời gọi thay chỉ giữ đoạn khớp (cd x && build chạy sai thư mục) + chặn nhầm --version/--help. Chờ Task 8 xong mới sửa.
- Task 8 (nối hook) đang chạy suite.
- 2026-11-20: Task 8 suite đầy đủ có 3 fail, implementer đang chạy lại để xác định. Chưa commit/review Task 8.
- 2026-11-20: vẫn chờ Task 8 chạy lại suite; không có thay đổi mới.

### 2026-11-20 — Hai + Claude (build, tiếp 7)
- Task 7 complete (b66ae38: lời gọi thay giữ cả lệnh; --version/--help không chặn). Task 8 complete (fb4a6f3; controller chạy suite 1239 pass/0 fail, tsc sạch). Ruling: ghi hub_run vào sổ phiên ở adapters.ts thay record.ts.
- Task 9 code eaabfe6 (allowRunTool, bench, AGENTS.md, 0.3.0); review cần sửa: permissions sai kiểu bị ghi đè. Vòng sửa 1 đang chạy.

### 2026-11-20 — Hai + Claude (review)
- Task 9 complete (c2f0069). Suite trước review: 1247 pass/1 fail (latency khi tải 19), chạy riêng pass.
- Review toàn nhánh (Opus): With fixes — F1 hub_run chạy sai cwd, F2 hub_run cho phép sẵn bỏ qua luật quyền Bash (cần Hai quyết), F3 spec R3 cần sửa theo phạm vi MCP; 5 Nit.
- 2026-11-20: Hai chọn F2 "Cầu nối tự kiểm luật Bash"; spec R3 + quyền hub_run đã sửa (d1c4ded). Một implementer đang sửa F1, F2, F4, F5, F8 + bọc JSON.parse; F6, F7 won't fix. Sau đó re-review → Task 10 (cần Hai).
- 2026-11-20: vòng sửa sau review (fc00bdc): F1, F4, F5 fixed, suite 1265/0. Re-review (Opus): F2 vẫn lách được (env prefix, wrapper, &, cwd do agent chọn). Cần Hai quyết hướng F2.
- 2026-11-20: Hai chọn "Chỉ chạy loại lệnh hook chuyển" cho F2 (spec 393348a). Implementer đang làm; rủi ro: chặn quá chặt làm agent phải chạy Bash nhiều hơn.
- 2026-11-20: dc7ffa6 (hub_run chỉ chạy loại lệnh hook chuyển, suite 1272/0); re-review còn hở (đoạn không hợp lệ phía sau, lệnh viết trong nháy, ghi file, path ngoài dự án) → vòng danh sách trắng chặt đang chạy. Rủi ro chấp nhận cần Hai xem: npm run/bun --preload chạy code trong dự án.
- 2026-11-20: F2 đóng: dc7ffa6, 8abe0ee (danh sách trắng), fb8e17c (bỏ cho phép sẵn hub_run, Hai chốt sau khi so với context-mode). Suite 1274 pass/0 fail, tsc sạch. Còn Task 10.

### 2026-11-21 — Hai + Claude (Task 10: đo thật)
Bộ đo `~/.ctxhub/bench/2026-11-21-sandbox` (plugin nhánh fb8e17c qua --plugin-dir, Claude, 3 lượt/ô, cwd ~/MedViet). Trung vị chi phí:

| câu | chỉ hub (mới) | hub + context-mode |
|---|---|---|
| api | $0,18 (0,12–0,19) | $0,12 (0,09–0,13) |
| anh-huong | $0,34 (0,32–0,36) | $0,28 (0,25–0,35) |
| dang-do | $0,11 (0,09–0,19) | $0,12 (0,12–0,13) |
| lich-su | $0,14 (0,05–0,23) | $0,14 (0,14–0,15) |
| ngoai-le | $0,01 | $0,01 |
| **tổng 5 câu** | **$0,78** | **$0,67** |
| file-lon (mới) | $0,05, điểm 1 | $0,04, điểm 1 |

- R14 (chỉ hub ≤ $0,85): đạt ($0,78). Nhưng cùng ngày, hub + context-mode rẻ hơn ($0,67); chênh lệch nằm ở api và anh-huong, trong khoảng dao động của 3 lượt.
- Câu file-lon không kích hoạt lớp chặn: agent tự viết script nhỏ (python3) in đúng hai con số, output nhỏ, không có lệnh bị chặn, không gọi hub_run. Vậy lần đo này chưa đo được tiết kiệm của hộp cách ly; nó chỉ cho thấy hộp cách ly không làm tốn hơn mốc.
- Không chạy `init` trên máy thật (sẽ khởi tạo lại hub); hub_find_output đã có sẵn trong settings. Plugin 0.3.0 chưa cài vào Claude Code: sẽ cài khi merge/phát hành.

### 2026-11-21 — Hai + Claude (finish)
- Hai chọn merge vào master và cài 0.3.0. review.md: F1–F5 fixed/đóng, F6–F8 won't fix có lý do.
- Rulings I made:
  - Ruling: Task 6 bridge session id uses CLAUDE_SESSION_ID if present else random per bridge start — plan text; cost if wrong: hub_find_output not scoped by session, which plan does not require.
  - Task 1: Ruling: (a) deny reason reaches model → R2 as planned; (b) updatedMCPToolOutput works for MCP only, Bash ignored → Task 8 replaces only third-party MCP output, no pointer for Bash/Read/Grep — probe evidence; cost if wrong: missed savings on Bash output; (c) partial Read satisfies Edit → keep source-file exemption anyway (Hai's decision).
  - Task 4: Ruling: elevate two reviewer Minors into fix round 1 — (a) a command leaving a background child holding pipes is reported exit 124 after 120 s; (b) unbounded output accumulation in memory — both hit real hub_run use (`server &`, `yes`) — cost if wrong: one extra small fix.
  - Task 6: Ruling: accept implementer's edits to existing tests/plugin-bridge.test.ts (tool count 14→16; unreachable probe moved from tools/list to tools/call hub) — spec Design makes tools/list answer locally when hub down, so the old assertion encodes superseded behavior, not a red test being silenced — cost if wrong: reviewer flags it and we restore.
  - Task 7: Ruling: elevate Minor "BUILD regex blocks --version/-v/--help" into the fix round — spec Design says false positives are worse than false negatives — cost if wrong: tiny extra change.
  - Task 8: Ruling: accept edit of tests/plugin-server.test.ts hooks.json wiring expectation (adds PreToolUse + mcp__.* matcher) — the brief mandates those entries, old expectation encodes superseded wiring — cost if wrong: restore + reviewer flag. Title "five" stale → Task 9 docs pass.
  - Task 8: Ruling: accept hub_run recording in adapters.ts instead of record.ts — behavior and tests identical; keeps event names out of core/events (existing test bans them) — cost if wrong: one more file to look in.
  - Task 9: Ruling: accept src/allow-run-tool.ts (admin.ts runs CLI on import, untestable) and bench-configs count 11→13 edit (plan adds two allowed tools) — cost if wrong: trivial move.
  - Task 9: Ruling: elevate Minors into fix round — misleading "đã được cho phép" after invalid file; non-atomic settings write; AGENTS.md omits CTXHUB_SANDBOX=force and auto-off with context-mode — all touch user settings safety or user-facing docs — cost if wrong: small extra diff.
  - Ruling: run the whole-branch review before Task 10 — Task 10 needs Hai's real machine/config (stop reason c) and measures the reviewed code; reviewing first avoids measuring code that review will change — cost if wrong: re-measure after fixes anyway.
  - Final review F2 round 2: re-review found (a) non-useful segments allowed, (b) quoted/backslashed command word dodges deny, (c) redirects/tee write files, (d) hub_run path not contained. Ruling: one more targeted round implementing the same owner ruling as a strict whitelist (every segment useful or limiter) + curl GET-only + path containment; accepted risk listed for Hai: npm run <script>/mvn/go test -exec/bun --preload run project code — cost if wrong: another round.
  - Task 10: Ruling: R14 counted as met (0.78 ≤ 0.85) but reported with same-day real 0.67 and file-lon not exercising the sandbox; Step 3's 'at least one hub_run' not met — reported to Hai, not hidden — cost if wrong: Hai asks for a re-measure with a forced large-output question.
- Minor đã hoãn:
  - Task 2: minor (deferred): no tests for ctxhub.json sandbox:true/"false"/malformed, non-object enabledPlugins, cwd outside repo; readJson silent catch uncommented.
  - Task 3: minor (deferred): existsSync+writeFileSync 'w' first-open race truncates; put returns id evicted by its own cleanup; no size-cap eviction test; truncated hit has no marker; weak concurrency test; cursor rowid reuse after cleanup.
  - Task 4: minor (deferred): decoder not flushed; intent lines may repeat head/tail; timeout test doesn't prove group kill; excerpt raw vs stored masked (comment); raw ENOENT message; no cwd confinement; `as never` cast on timeoutMs.
  - Task 4: minor (deferred): background child orphaned after normal exit (kill group after grace); capped run exit 137 with marker only.
  - Task 5: minor (deferred): USAGE_TOOLS orphans text() doc comment; use Number.isSafeInteger; 400 vs 422 mix, no invalid-JSON test; extra-fields test lacks row-count assert.
  - Task 6: minor (deferred): existing bridge tests edited (plan-implied; Hai to see at finish); no red run first; oversized-reply error lacks id/cursor hint; local-tool notifications forwarded to hub.
  - Task 7: minor (deferred): 2>/dev/null counts as bounded; head/tail any flag bounded (disclosed); dump ignores preceding cd; loop instead of test.each.
  - Task 7: minor (deferred): -v as verbose (go test -v, cargo test -v) now bypasses block — fail-open direction.
  - Task 8: minor (deferred): pointer size trim cuts hub_find_output line last-first (unreachable today); Bun.sleep(20) after fire-and-forget report; withOutput JSON.parse outside try; no RED-first evidence.
  - Task 9: minor (deferred): init call site untested; capitalization AGENTS.md:76.
  - Task 9: minor (deferred): permissions:null / allow:null treated as absent and rewritten; JSDoc backup wording.
- Merge fast-forward vào master tại cae53ef. Trên master: tsc sạch; bun test 1276 pass/1 fail (latency p95 khi deja chiếm CPU), chạy lại riêng ca đó pass (session start 214, prompt 144, file 139 ms).
- 2026-11-21 (đính chính): hai lần đo ngày 2026-11-21 (`~/.ctxhub/bench/2026-11-21-sandbox` và `2026-11-21-tools`) chạy thiếu `--extra-plugins`, nên cấu hình "real" thực ra chỉ có hub, không có context-mode (raw không có lần nào nhắc context-mode; lần đo 2026-11-20 có). Các bảng so "hub + context-mode" ngày 2026-11-21 vì vậy là so hub với hub, không dùng để kết luận. Đo lại với `--extra-plugins ~/.claude/plugins/cache/context-mode/context-mode/2.2.0`.
