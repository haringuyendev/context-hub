---
name: note
description: Viết ghi chú làm việc cho phiên sau (đang làm dở, đã xong, quyết định, đã thử rồi bỏ, chỗ cần biết, bước tiếp theo). Dùng khi hook dừng lượt yêu cầu viết ghi chú, hoặc khi người dùng nói "ghi chú lại", "lưu lại việc đang làm".
---

# Ghi chú làm việc

Ghi chú giúp phiên sau (của bạn hoặc người khác) làm tiếp mà không phải đoán. Danh sách file đã sửa do hook tự ghi, bạn chỉ viết phần lời.

## Cách viết

1. Tạo file ở đường dẫn ghi trong khối Context Hub đầu phiên (dòng "ghi chú làm việc của phiên này"), hoặc trong yêu cầu của hook dừng lượt nếu có. Không có đường dẫn nào trong hai nơi đó nghĩa là hub chưa biết repo này, không có gì để ghi. Viết theo mẫu `templates/work-note.md` của plugin: giữ nguyên đủ 6 tiêu đề `## ...`, mục nào không có gì thì để trống.
2. Tổng cộng tối đa 2.000 ký tự cho cả 6 mục. Viết ngắn, đúng việc.
3. Không trích nguyên văn hội thoại với người dùng.
4. Không chép token, mật khẩu, chuỗi kết nối, nội dung `.env` hay chứng chỉ, và không đưa dữ liệu bệnh nhân vào.
5. Không cần gọi tool nào để nộp: file được nộp ở lần dừng lượt kế tiếp rồi tự xoá.
6. Phiên chạm nhiều repo thì viết một file ghi chú cho mỗi repo, theo đường dẫn nêu trong khối trạng thái của repo đó hoặc trong yêu cầu của hook dừng lượt (mỗi repo một dòng). Mỗi file chỉ ghi việc của repo đó; không ghi việc của repo A vào file của repo B.
7. Quyết định hoặc quy ước dùng lâu dài (còn đúng sau khi việc này xong) thì ghi thêm thành mục tri thức bằng skill `remember` (`hub_submit`, `kind: "knowledge"`); ghi chú làm việc chỉ giữ việc của phiên này.
