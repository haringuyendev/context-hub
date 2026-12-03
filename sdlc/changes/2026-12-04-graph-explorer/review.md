# Review

## Bugs

- Khi Graphify lưu `source` và `target` theo thứ tự của đồ thị vô hướng, chiều thật vẫn có trong cặp `_src` và `_tgt`. Bộ nhập nay ưu tiên cặp đầy đủ này. Test CLI tái hiện đường gọi bị mất trước bản sửa.
- Các lần kiểm tra trình duyệt đầu phát hiện lỗi trùng tên biến toàn cục và danh sách hẹp bị tràn. Script nay chạy trong module riêng, canvas dùng đúng mật độ điểm ảnh và danh sách đổi kích thước trang trên điện thoại.

## Security

- Export mã hóa dấu `<` trong JSON nhúng, dựng nhãn bằng text node và chạy offline. Test kiểm tra dữ liệu giống thẻ script vẫn ở trong vùng JSON.
- Xuất qua file tạm rồi lưu với tùy chọn từ chối ghi đè, gồm cả trường hợp đường dẫn đầu ra trùng file index.

## Compliance

- CLI đọc lại discovery graph từ snapshot sẵn có và chạy cùng bản đồ, path, explain, report. Tài liệu tiếng Việt và tiếng Anh có ví dụ dùng.
- Reviewer độc lập kiểm BFS, import và luồng điều hướng bằng bàn phím trên màn hình 360 × 640. Gợi ý nhỏ là giới thiệu cách dùng ID hiển thị với lệnh `path` ngay trong HTML. README hiện có ví dụ cú pháp.
