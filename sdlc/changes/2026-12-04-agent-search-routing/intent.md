# Agent chọn đúng công cụ tra cứu

## Goal

Giảm việc agent dùng tìm kiếm diện rộng cho một tên code đã biết. Hướng dẫn MCP đưa agent tới lookup đúng loại ngay lượt đầu.

## Acceptance

- Tên hàm hoặc lớp chính xác dùng `hub symbol`, đường dẫn dùng `hub find`, khái niệm dùng `fast_search`.
- Hướng dẫn nằm trong phản hồi khởi tạo MCP và giữ giới hạn 1.280 byte hiện có.
