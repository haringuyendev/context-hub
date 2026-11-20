---
name: stats
description: Thống kê hub đã tiết kiệm được bao nhiêu ngữ cảnh. Dùng khi người dùng hỏi "hub tiết kiệm được bao nhiêu", "thống kê hub", "hub đã chặn bao nhiêu output", "hub dùng nhiều không".
---

# Thống kê hub

Gọi tool `hub_stats` (không cần tham số) và tóm tắt kết quả bằng tiếng Việt: theo từng tool, số lần gọi, dung lượng gốc so với dung lượng thực sự trả về ngữ cảnh (phiên này và 7 ngày), cùng dung lượng kho output cục bộ.

- Chỉ dùng số trong kết quả tool; không làm tròn thành con số khác và không ước tính thêm.
- Kết quả không có dòng sử dụng: nói "chưa có số liệu", không đoán.
- Số liệu là của máy này và chỉ là kích thước, không chứa nội dung output; hub chưa có thống kê theo người dùng trên server.
