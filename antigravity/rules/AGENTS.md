<!-- ctxhub: cài bởi antigravity/install.ts -->
# Context Hub

Repo đã ghi danh vào Context Hub có bộ nhớ dùng chung với Claude Code và Codex: trạng thái repo, ghi chú làm việc của các phiên trước, tri thức dự án. Tool của hub gọi qua `call_mcp_tool` với `ServerName` là server của hub (tên có dạng `ctxhub_context-hub`) và `ToolName` là `hub` (đọc), `hub_note`, `hub_submit`, `hub_submit_document` (ghi).

- Hook đầu phiên đưa khối "Context Hub" vào hội thoại mới. Không thấy khối đó (hội thoại tiếp tục, hub chưa chạy lúc đầu phiên) thì gọi `hub` với `mode: "changes"`, project và repo đang làm.
- Antigravity không báo hub khi bạn đọc file, nên không có gợi ý theo file. TRƯỚC KHI SỬA một file, gọi `hub` với `mode: "find"` và `q` là đường dẫn tương đối trong repo để xem ghi chú và quyết định cũ về file đó.
- Sửa file bằng `edit_file` hoặc `write_file`. Sửa bằng lệnh shell không vào nhật ký sửa file; ghi chú cuối phiên chỉ thấy file đó qua git (repo git).
- TRƯỚC KHI KẾT THÚC lượt làm việc có sửa file, viết ghi chú làm việc cho phiên sau: khi hook dừng lượt yêu cầu thì viết vào đúng file mà yêu cầu nêu (nộp ở lần dừng kế tiếp); không có yêu cầu đó thì gọi `hub_note` với `agent` là `"antigravity"`. Đủ 6 mục: Đang làm dở, Đã xong, Quyết định và lý do, Đã thử rồi bỏ, Chỗ cần biết, Bước tiếp theo; tổng tối đa 2.000 ký tự.
- Không chép token, mật khẩu, chuỗi kết nối, nội dung `.env`, dữ liệu bệnh nhân hay nguyên văn hội thoại vào ghi chú.
- Quyết định hoặc quy ước dùng lâu dài: ghi bằng `hub_submit` với `kind: "knowledge"` và `agent: "antigravity"`. Chi tiết trong skill `ctxhub`.
