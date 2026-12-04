# Review: Duyệt đồ thị code offline

## Findings

### Bugs

- Khi Graphify lưu `source` và `target` theo thứ tự của đồ thị vô hướng, chiều thật vẫn có trong cặp `_src` và `_tgt`. Bộ nhập nay ưu tiên cặp đầy đủ này. Test CLI tái hiện đường gọi bị mất trước bản sửa.
- Các lần kiểm tra trình duyệt đầu phát hiện lỗi trùng tên biến toàn cục và danh sách hẹp bị tràn. Script nay chạy trong module riêng, canvas dùng đúng mật độ điểm ảnh và danh sách đổi kích thước trang trên điện thoại.

### Security

- Export mã hóa dấu `<` trong JSON nhúng, dựng nhãn bằng text node và chạy offline. Test kiểm tra dữ liệu giống thẻ script vẫn ở trong vùng JSON.
- Xuất qua file tạm rồi lưu với tùy chọn từ chối ghi đè, gồm cả trường hợp đường dẫn đầu ra trùng file index.

### Compliance

- CLI đọc lại discovery graph từ snapshot sẵn có và chạy cùng bản đồ, path, explain, report. Tài liệu tiếng Việt và tiếng Anh có ví dụ dùng.
- Reviewer độc lập kiểm BFS, import và luồng điều hướng bằng bàn phím trên màn hình 360 × 640. Gợi ý nhỏ là giới thiệu cách dùng ID hiển thị với lệnh `path` ngay trong HTML. README hiện có ví dụ cú pháp.

### Review lần 2 (2026-12-04, Hai + Claude)

- `export` không chạy lại được vào cùng file sau khi index lại. Thêm `--force`; `--force` vẫn từ chối khi đầu ra là chính file index.
- `report` thoát mọi dấu câu bằng `\`, đọc trên terminal thành `context\-hub`. Nay tên, ID và đường dẫn nằm trong code span, có xử lý tên chứa dấu backtick.
- Mục cạnh liên cụm chỉ lấy 20 cạnh đầu theo thứ tự lưu. Nay gộp theo cặp cụm có hướng và xếp theo số cạnh.
- Hai quyết gộp `agent-search-routing` vào nhánh này, mở một PR chung.

## Declined to judge
- Hiệu năng bản đồ HTML trên repo rất lớn (hàng trăm nghìn nút): chưa đo.

## Verdict
Ready to merge: Yes, sau khi bộ kiểm tra đầy đủ của review lần 2 qua.
