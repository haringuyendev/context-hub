# Review M2 Retrieval

Phạm vi `ed1d15b..b5d805d` của repo Memory OS. Reviewer độc lập GPT-6.2 Astra, ngày 2026-12-11. Dùng rubric Bugs, Security và Compliance.

| # | Pass | Mức | File | Vấn đề | Status |
| --- | --- | --- | --- | --- | --- |
| 1 | Compliance | Important | `crates/store/src/disclosure.rs` | Context theo truy vấn ưu tiên loại memory sau khi search đã cắt 100 mục, nên có thể bỏ sót decision. | fixed b5d805d |
| 2 | Bugs | Important | `crates/store/src/writer.rs` | Hàng đợi dung lượng 0 có thể từ chối job đầu tiên nếu writer chưa vào trạng thái chờ nhận. | fixed b5d805d |

Review lại xác nhận context áp thứ tự theo loại trước giới hạn 100 và giữ thứ tự điểm trong mỗi loại. Test regression đặt decision ngoài top 100 của search. Lỗi hàng đợi lộ qua test HTTP 503 hiện có. Writer tính số job đang chạy hoặc đang chờ và giữ một chỗ cho job chạy, kể cả khi dung lượng chờ bằng 0.

## Declined to judge

- Độ trễ với 100.000 memory thuộc kiểm tra tải ở M4.
- REST mới, MCP và nghiệm thu Claude Code thuộc M3.

## Verdict

Các phát hiện trong phạm vi M2 đã được xử lý và kiểm bằng test. Số liệu retrieval đến từ bộ 50 câu hỏi mẫu.
