# Duyệt đồ thị local

## Behavior

Cả bốn lệnh đọc index mặc định trong workdir hoặc file gzip do người dùng chỉ định. HTML tự chứa metadata snapshot và discovery graph. Kết quả tra cứu ưu tiên ID chính xác rồi tên duy nhất. Khi trùng tên, CLI liệt kê ID kèm nguồn. Đường đi mặc định có hướng và có thể duyệt ngược bằng cờ `--undirected`. Báo cáo hiện repo, nhánh, commit, cụm lớn, nút kết nối nhiều và cạnh liên cụm.

## Boundaries

Lệnh mới chạy local. Bản đồ hiển thị một vùng có kích thước giới hạn, toàn bộ symbol có thể tìm bằng thanh bên. Xuất HTML dùng file tạm cùng thư mục và từ chối ghi đè. Tên và vị trí từ index được hiện dưới dạng văn bản.
