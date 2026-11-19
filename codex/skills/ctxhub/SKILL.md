---
name: ctxhub
description: Bộ nhớ dự án Context Hub cho Codex. Dùng ở đầu mỗi phiên làm việc trong repo đã ghi danh vào hub, trước khi sửa một file, khi hook dừng lượt yêu cầu viết ghi chú, và khi có quyết định hay quy ước cần lưu lâu dài. Gọi `hub` (mode changes hoặc find) nếu chưa thấy khối "Context Hub" đầu phiên; gọi `hub` mode find trước khi sửa file; sửa file bằng apply_patch; ghi chú bằng hub_note (agent "codex"); tri thức bằng hub_submit.
---
<!-- ctxhub: cài bởi codex/install.ts -->

# Context Hub trong Codex

Context Hub giữ trạng thái repo, ghi chú làm việc của các phiên trước (của Codex và Claude Code) và tri thức dự án. Tool MCP nằm trong server `ctxhub` (tên tool đầy đủ `mcp__ctxhub__<tool>`).

Phần hook tự làm trong Codex: khối trạng thái đầu phiên, tra cứu theo prompt, nhật ký file sửa bằng `apply_patch`, nhắc ghi chú khi dừng lượt, ghi chú tự động cuối phiên. Phần Codex không tự làm được thì làm tay theo các bước dưới.

## Đầu phiên

- Nếu đầu phiên chưa thấy khối "Context Hub" (hub chưa chạy lúc đó, hoặc phiên bắt đầu ở thư mục khác), gọi `hub` với `mode: "changes"`, `project`, `repo` đang làm và `head` (commit đang làm).

## Trước khi sửa một file

- Codex không báo cho hub khi bạn đọc file, nên không có gợi ý tự động theo file khi đọc. Trước khi sửa một file quan trọng, gọi `hub` với `mode: "find"` và `q` là đường dẫn tương đối của file trong repo để xem ghi chú và quyết định cũ về file đó.
- Sửa file bằng `apply_patch`. Sửa bằng lệnh shell (`sed -i`, `>`, `tee`...) không vào nhật ký sửa file của phiên, nên ghi chú cuối phiên sẽ thiếu file đó.

## Ghi chú làm việc

- Khi hook dừng lượt yêu cầu, viết ghi chú vào đúng file mà yêu cầu nêu. File được nộp ở lần dừng lượt kế tiếp rồi tự xoá; không cần gọi tool.
- Muốn nộp ngay (ví dụ trước khi kết thúc phiên dài), gọi `hub_note` với `agent: "codex"`.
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

- Quyết định, quy ước hay nghiệp vụ cần giữ quá phạm vi một phiên: gọi `hub_submit` để ghi thành mục tri thức, với `agent: "codex"`.
