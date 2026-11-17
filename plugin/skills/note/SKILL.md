---
name: note
description: Viết ghi chú làm việc cho phiên sau (đang làm dở, đã xong, quyết định, đã thử rồi bỏ, chỗ cần biết, bước tiếp theo). Dùng khi hook dừng lượt yêu cầu viết ghi chú, hoặc khi người dùng nói "ghi chú lại", "lưu lại việc đang làm".
---

# Ghi chú làm việc

Ghi chú giúp phiên sau (của bạn hoặc người khác) làm tiếp mà không phải đoán. Danh sách file đã sửa do hook tự ghi, bạn chỉ viết phần lời.

## Cách viết

1. Tạo file `<workdir>/notes/<session_id>.md` (đường dẫn chính xác nằm trong yêu cầu của hook) theo mẫu `templates/work-note.md` của plugin: giữ nguyên đủ 6 tiêu đề `## ...`, mục nào không có gì thì để trống.
2. Tổng cộng tối đa 2.000 ký tự cho cả 6 mục. Viết ngắn, đúng việc.
3. Không trích nguyên văn hội thoại với người dùng.
4. Không chép token, mật khẩu, chuỗi kết nối, nội dung `.env` hay chứng chỉ, và không đưa dữ liệu bệnh nhân vào.
5. Không cần gọi tool nào để nộp: file được nộp ở lần dừng lượt kế tiếp rồi tự xoá.
