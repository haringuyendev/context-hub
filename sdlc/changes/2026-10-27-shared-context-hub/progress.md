---
change: 2026-10-27-shared-context-hub
title: Context hub dùng chung cho mọi agent, model, user, máy
owner: Hai
stage: review
next: ai-native-sdlc:finish — Hai quyết 5 nit trong review.md và cách tích hợp nhánh
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-10-27 }
  spec: { by: Hai, at: 2026-10-27 }
  plan: { by: Hai, at: 2026-10-27, method: subagent-driven }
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
