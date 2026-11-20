# Review: hub-sandbox

Range: 3e6022d..b88c3f2 · Reviewer: Claude Opus 5.5 (subagent, whole branch) · Date: 2026-11-20
Kiểm khi review: `bunx tsc --noEmit` sạch; `bun test` 1248 pass, 5 skip, 0 fail.

## Findings

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| F1 | Bugs | Important | plugin/bin/mcp-bridge.ts:55; plugin/core/sandbox-policy.ts | `hub_run` luôn chạy ở thư mục khởi động của cầu nối; lời gọi thay không mang `cwd` của hook. Sau `cd engine`, `bun test` bị chặn rồi chạy lại ở gốc repo → test nhầm chỗ. Sửa: thêm tham số `cwd` cho `hub_run`, điền từ `input.cwd`, `path` tính theo nó. | fixed fc00bdc |
| F2 | Security | Important | src/admin.ts; src/allow-run-tool.ts | `hub_run` (chạy shell bất kỳ) được cho phép sẵn, hook chuyển lệnh Bash bị chặn sang đó → luật allow/deny/ask của Bash trong Claude Code không còn áp dụng. Mâu thuẫn spec dòng 37 ("quyền hỏi vẫn áp dụng") với dòng 50 (Hai: "Cho phép sẵn"). | fixed fb8e17c — Hai chốt bỏ cho phép sẵn hub_run (Claude Code hỏi quyền như ctx_execute của context-mode); danh sách trắng dc7ffa6/8abe0ee giữ làm lớp phụ; cách lách cấp tham số còn lại là Nit vì bước hỏi quyền là lớp bảo vệ chính |
| F3 | Compliance | Important | spec.md R3 | R3 còn ghi thay output Bash/Read/Grep; code chỉ thay output MCP bên thứ ba theo kết quả thử Task 1 (hook-contract hàng 11). Sửa spec R3 trỏ tới bằng chứng. | fixed d1c4ded (spec) |
| F4 | Bugs | Nit | plugin/core/local-tools.ts:83 | Trả lời > 4096 B báo lỗi sau khi lệnh đã chạy và đã cất, không kèm id. | fixed fc00bdc |
| F5 | Bugs | Nit | plugin/core/sandbox-run.ts readTextFile | Đọc file không giới hạn kích thước (lệnh có trần 50 MB). | fixed fc00bdc |
| F6 | Security | Nit | plugin/core/sandbox-run.ts | Dòng đầu/lỗi/cuối trong excerpt lấy từ output gốc chưa che (giống Bash thường, không phải hồi quy). | won't fix: agent thấy đúng nội dung Bash thường sẽ thấy; chỉ bản lưu kho cần che (R8) |
| F7 | Compliance | Nit | plugin/core/sandbox-policy.ts | R2: chưa nhận `requests.` (Python HTTP inline). | won't fix: máy không có python; bỏ sót là hướng cho qua an toàn |
| F8 | Compliance | Nit | tests/plugin-server.test.ts | Kiểm lại tiêu đề test còn "five" (Task 9 báo đã đổi thành "eight"). | won't fix: tiêu đề đã là "eight" |

Khuyến nghị (không thành dòng): bọc `JSON.parse` trong `withOutput`; thêm test `ctxhub.json` sandbox `"false"`/hỏng; thêm test cwd hook khác cwd cầu nối.

## Declined to judge
- R12 (không chép mã context-mode): cần so với mã nguồn context-mode, không có trong repo.
- Hook chặn khi MCP `hub_run` không kết nối được ở phía client: spec không nói tới; lối thoát duy nhất là `CTXHUB_RAW=1`.

## Verdict
With fixes. Thiết kế đúng, nghiêng về cho qua, build và test xanh. Chặn merge: F1 (hub_run sai thư mục), F2 (cần Hai quyết về quyền Bash), F3 (sửa spec R3 cho khớp phạm vi đã chốt).
