---
name: ctxhub
description: Bộ nhớ dự án Context Hub cho Antigravity. Dùng ở đầu phiên làm việc trong repo đã ghi danh vào hub, trước khi sửa một file, khi hook dừng lượt yêu cầu viết ghi chú, trước khi kết thúc việc có sửa file, và khi có quyết định hay quy ước cần lưu lâu dài. Gọi `hub` (mode changes hoặc find) nếu chưa thấy khối "Context Hub"; gọi `hub` mode find trước khi sửa file; ghi chú bằng hub_note (agent "antigravity"); tri thức bằng hub_submit. Tool của hub gọi qua call_mcp_tool.
---
<!-- ctxhub: cài bởi antigravity/install.ts -->

# Context Hub trong Antigravity

Context Hub giữ trạng thái repo, ghi chú làm việc của các phiên trước (của Antigravity, Codex và Claude Code) và tri thức dự án. Tool của hub không hiện thành tool riêng mà qua `call_mcp_tool`: `ServerName` là server của hub (tên có dạng `ctxhub_context-hub`, xem danh sách server trong system prompt), `ToolName` là tên tool, `Arguments` là đối số.

Phần hook tự làm trong Antigravity: khối trạng thái ở đầu hội thoại mới, tra cứu theo prompt ở lần gọi model đầu tiên của mỗi tin nhắn, nhật ký file sửa bằng `edit_file` hoặc `write_file`, nhắc viết ghi chú khi dừng lượt. Phần Antigravity không tự làm được thì làm tay theo các bước dưới: không có gợi ý theo file, không có ghi chú tự động cuối phiên.

## Đầu phiên

- Nếu chưa thấy khối "Context Hub" (hub chưa chạy lúc đó, hoặc hội thoại được tiếp tục chứ không phải mới), gọi `hub` với `mode: "changes"`, `project`, `repo` đang làm và `head` (commit đang làm).

## Trước khi sửa một file

- Gọi `hub` với `{"mode": "find", "q": "src/x.cs", "project": "...", "repo": "..."}` (đường dẫn tương đối trong repo) để xem ghi chú, quyết định và tri thức cũ về file đó.
- Sửa file bằng `edit_file` hoặc `write_file`. Sửa bằng lệnh shell (`sed -i`, `>`, `tee`, patch...) không vào nhật ký sửa file của phiên; ghi chú chỉ thấy file đó qua so sánh file thay đổi của git, và chỉ ở repo git.

## Ghi chú làm việc, trước khi kết thúc

Antigravity không có hook cuối phiên, nên không có ghi chú tự động: ghi chú phải do bạn viết.
- Khi hook dừng lượt yêu cầu, viết ghi chú vào đúng file mà yêu cầu nêu. File được nộp ở lần dừng lượt kế tiếp rồi tự xoá; không cần gọi tool.
- Không có yêu cầu đó mà bạn đã sửa file (nhất là bằng lệnh shell), gọi `hub_note` trước khi kết thúc, với `agent: "antigravity"`, `project`, `repo`, `branch`, `commit`, `refs.files` và `sections`.
- Ghi chú gồm đủ 6 mục theo đúng tiêu đề, mục nào không có gì thì để trống, tổng tối đa 2.000 ký tự:

```
## Đang làm dở
## Đã xong
## Quyết định và lý do
## Đã thử rồi bỏ
## Chỗ cần biết
## Bước tiếp theo
```

- Không trích nguyên văn hội thoại; không chép token, mật khẩu, chuỗi kết nối, nội dung `.env`; không đưa dữ liệu bệnh nhân vào.
- Phiên chạm nhiều repo thì mỗi repo một file ghi chú, theo đường dẫn nêu cho repo đó.

## Tri thức dùng lâu dài

- Quyết định, quy ước hay nghiệp vụ cần giữ quá phạm vi một phiên: gọi `hub_submit` với `kind: "knowledge"` để ghi thành mục tri thức, với `agent: "antigravity"`.
