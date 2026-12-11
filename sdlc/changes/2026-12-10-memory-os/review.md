# Review M1 Core

Phạm vi `b1f5734..3247152`. Reviewer độc lập GPT-6.2 Astra, ngày 2026-12-11. Dùng rubric mặc định gồm Bugs, Security và Compliance vì repo `memory-os` chưa có `REVIEW.md`.

Quyền tra cứu theo namespace, cập nhật revision và migration đều có test riêng. Bộ nghiệm thu chạy binary thật qua restart và kiểm tra dữ liệu SQLite sau khi server dừng.

| # | Pass | Mức | File | Vấn đề | Status |
| --- | --- | --- | --- | --- | --- |
| 1 | Security | Important | `crates/store/src/write.rs` | Replay cần xét quyền hiện tại trước khi trả phản hồi đã lưu. | fixed ed1d15b |
| 2 | Security | Important | `crates/store/src/write.rs` | Kết quả dedup phải kiểm quyền đọc trước khi trả nội dung của tác giả khác hoặc revision đã chỉnh sửa. | fixed ed1d15b |
| 3 | Bugs | Important | `crates/mos/src/admin.rs` | Init có thể commit DB trước khi ghi token, làm lần khởi tạo lại thiếu credential hợp lệ. | fixed ed1d15b |
| 4 | Bugs | Important | `crates/store/src/db.rs` | Hai mutex cho pool có thể làm thread chờ bỏ lỡ tín hiệu hoặc tiếp tục chờ sau lỗi mở connection. | fixed ed1d15b |

## Declined to judge

- M2–M4 thuộc các plan riêng.
- Quyền file POSIX và tín hiệu tiến trình được kiểm trong WSL. Native Windows chưa được kiểm.

## Verdict

Reviewer yêu cầu sửa trước khi chốt. Review lại xác nhận thứ tự ghi token, commit và publish, cùng cách giữ một mutex cho điều kiện chờ của pool. Kiểm tra lần cuối bổ sung quyền đọc với metadata đã qua chỉnh sửa và giữ audit cho lần replay bị từ chối. Suite xác minh code M1 tại `ed1d15b`.
