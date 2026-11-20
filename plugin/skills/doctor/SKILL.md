---
name: doctor
description: Kiểm tra cài đặt Context Hub trên máy (cấu hình, token, hub có chạy không, kho output, hook, quyền tool). Dùng khi người dùng hỏi "kiểm tra cài đặt hub", "hub có chạy không", "sao hub không hoạt động", "hub bị lỗi gì".
---

# Kiểm tra cài đặt hub

Gọi tool `hub_doctor` (không cần tham số). Kết quả là danh sách dòng bắt đầu bằng `ĐẠT`, `CHÚ Ý` hoặc `LỖI`.

- Báo cho người dùng từng dòng `LỖI`: nói rõ nghĩa là gì và đưa đúng lệnh sửa có trong dòng đó. Không tự đoán lệnh khác.
- Dòng `CHÚ Ý` chỉ là lưu ý (ví dụ plugin context-mode đang bật nên hộp cách ly tự tắt); nêu ngắn gọn.
- Không có dòng `LỖI`: nói cài đặt ổn, liệt kê ngắn các mục `ĐẠT`.
- Không tự chạy lệnh sửa khi chưa được người dùng đồng ý.
