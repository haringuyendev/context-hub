---
stage: review
next: Review thay đổi hướng dẫn MCP trên 100x/graph-explorer
---

## Design

Dùng hướng dẫn chung của server để chọn giữa các tool sẵn có. Truy vấn xếp hạng và thời gian tìm nội dung tiếp tục theo change `2026-11-29-hub-find-ranking`.

## Log

### 2026-12-04 — Hai + Codex

Đo qua MCP trên snapshot `ca79512` của hub đang chạy, mỗi mode gọi tuần tự ba lần cho từng tên `sandbox_mode`, `normalize_graphify_json`, `tokenize_fast_query`. Mode symbol trả thẳng định nghĩa 9/9, trung vị 274 ms. Với mode find, mục đầu là luồng 9/9 và trung vị 303 ms. Độ trễ đo từ phía client trên mẫu nhỏ.

Hướng dẫn chung dài 1.248 byte, 11 dòng. Đã kiểm tra khởi tạo bằng HTTP và qua cầu nối stdio với một hub tạm. Release build, Clippy, 1.720 test Cargo và 124 test Bun đều qua. Cargo bỏ qua 6 test theo cấu hình sẵn có.

### 2026-12-04 — Gộp vào 100x/graph-explorer

Cherry-pick `b1b9324` thành `6d894cc`. Câu giải thích tính năng sẵn có trên nhánh đích làm hướng dẫn tăng lên 1.300 byte. Rút gọn phần chọn mode và mở nguồn còn 1.270 byte, giữ 11 dòng. Khởi tạo MCP qua HTTP và stdio, truy đường đồ thị, build release và Clippy đều qua trên nhánh đích.
