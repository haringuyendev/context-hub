# Spec: Duyệt đồ thị code offline

## Requirements
- R1. Bốn lệnh `ctxhub index graph export|path|explain|report` đọc index mặc định trong workdir hoặc file gzip qua `--index`.
- R2. HTML tự chứa metadata snapshot và discovery graph; mở được offline.
- R3. Tra symbol ưu tiên ID chính xác rồi tên duy nhất; trùng tên thì liệt kê ID kèm nguồn.
- R4. `path` mặc định đi theo chiều cạnh; `--undirected` cho đi ngược.
- R5. `report` hiện repo, nhánh, commit, cụm lớn, nút kết nối nhiều và cạnh liên cụm (gộp theo cặp cụm, xếp theo số cạnh). Tên, ID và đường dẫn nằm trong code span.
- R6. Export từ chối ghi đè, trừ khi có `--force`; không bao giờ ghi đè file index.

## Design
Lệnh mới chạy local. Bản đồ hiển thị một vùng có kích thước giới hạn, toàn bộ symbol có thể tìm bằng thanh bên. Xuất HTML dùng file tạm cùng thư mục rồi persist (không ghi đè, hoặc ghi đè khi `--force`). Tên và vị trí từ index được hiện dưới dạng văn bản. Bộ nhập Graphify ưu tiên cặp `_src`/`_tgt` khi có đủ, vì Graphify vô hướng có thể đảo `source`/`target` khi lưu.

## Policies applied
AGENTS.md: không tích hợp hệ thống ngoài; `index` không phụ thuộc `store`.

## Flagged concerns
Không có.

## Answers to open questions
Không có câu hỏi mở.

## Out of scope
Sửa đổi đồ thị, đồng bộ lên server, đặt lại tên cụm.
