# Review: Context hub dùng chung cho mọi agent, model, user, máy
Range: f0dc0cb..0b8932f. Reviewer: claude-fable-5-1 (subagent, đọc lạnh). Ngày: 2026-10-28. Pass và mức độ theo REVIEW.md.

Reviewer đã chạy `bun test` (216 pass, 0 fail) và `bunx tsc --noEmit` (sạch), đọc diff trong ba lượt (server, engine, plugin/desktop/docs/tests), đối chiếu R1–R20 và toàn bộ 102 dòng ruling/minor trong ledger.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Compliance | Important | src/admin.ts | Admin không có cách xoá một gói nộp. R2, R3 và câu trả lời "Admin xoá gói sai bằng CLI" trong spec đều dựa vào lệnh này. Đây cũng là cách duy nhất gỡ một tài liệu nộp nhầm hoặc lỡ chứa dữ liệu bệnh nhân. Hiện chỉ gỡ được bằng tay trong SQLite và thư mục payload. Lỗi gốc ở plan: phần Proof của R3 nói đã có trong Task 8, nhưng danh sách lệnh của Task 8 không có. | fixed 279210b |
| 2 | Bugs | Nit | engine/extract/endpoints.ts:26 | Controller không mang mã chức năng trong tên file thì không sinh endpoint nào. Ví dụ `AuthController.cs`, `UseController.cs`. Hệ quả: câu hỏi về đăng nhập hay người dùng không tới được endpoint. | needs decision |
| 3 | Bugs | Nit | desktop/build.sh:5 | `npm install --prefix desktop` ghi lại `desktop/package.json` thành `^0.15.2` mỗi lần chạy. Script không idempotent như tài liệu nói, và làm bẩn repo. | needs decision |
| 4 | Compliance | Nit | plugin/hooks/stop.ts:46-50 | Lần Stop đầu tiên sau `setup` chỉ ghi mốc HEAD mà không chặn. Vì vậy các commit của phiên đầu tiên không bao giờ có session note. | needs decision |
| 5 | Compliance | Nit | (plan gap) | Hai dòng trong spec không vào plan và code: xoá dữ liệu index của nhánh không có gói mới trong 30 ngày; cảnh báo lệch minor version của engine trong phản hồi submit. Thiếu dòng đầu thì mỗi nhánh feature để lại dữ liệu trong SQLite mãi mãi. | needs decision |
| 6 | Compliance | Nit | AGENTS.md:21, src/mcp.ts:85 | AGENTS.md vẫn ghi `plugin/` và `desktop/` "chưa có". Server báo version `0.2.0` trong khi package, plugin và manifest đều là `0.1.0`. | needs decision |

Nit vượt cap (REVIEW.md cho tối đa 5): còn 6 nit khác.
- `search.ts:91`: kết quả tính năng không có file thì trích `file: ""`.
- `hub_submit.summary` ghi nguyên văn vào `tool_log`.
- `submit.ts:30`: `isFresh` tin `index.meta.json` cả sau `run --out`.
- `.ctxhub/cache` lớn mãi, không dọn.
- `auth.ts:51` chấp nhận token thiếu tiền tố `Bearer`.
- `features` trong timeline của tài liệu chỉ lấy từ đoạn đầu.

## Declined to judge
- Gzip bomb trên `/api/submit` (50MB gz giải nén trong bộ nhớ): cần token `dev`, nằm trong mô hình tin cậy nội bộ, spec không đề cập.
- `IGNORE = /example|placeholder|xxx/i` bỏ qua cả dòng: quy tắc plan ghi nguyên văn.
- Không có quét secret phía máy BA khi nộp tài liệu từ Claude Desktop: đường Desktop không có code phía client theo thiết kế, server là lớp quét duy nhất có thể.
- Mọi `dev` nộp được index cho bất kỳ project/repo/nhánh nào: mô hình tin cậy một công ty của spec, không có yêu cầu gắn user với project.
- `tool_log` giữ nguyên câu truy vấn của `hub_search`: spec yêu cầu ghi tham số.
- Task 15 Step 3 (cài `.mcpb` vào Claude Desktop thật) để Hai làm: phép thay `${AUTH_HEADER}` trong manifest là điều test cầu nối tự động không chứng minh được.
- Hỗ trợ Windows cho hook và `CTXHUB_TOKEN`: spec hoãn sang change sau.

## Verdict
Ready to merge: With fixes. Build vững, được kiểm trên SQLite, git và tree-sitter thật, và các quyết định lệch plan đều phục vụ spec tốt hơn chữ của plan. Chặn duy nhất là thiếu lệnh xoá gói nộp. Thêm `hub-admin submission delete` rồi merge; các nit có thể làm sau.
