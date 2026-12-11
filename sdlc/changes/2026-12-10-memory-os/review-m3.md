# Review M3 Interfaces

Range `b5d805d..9ee0cec`. Reviewer độc lập GPT-6.2 Astra, 2026-12-11. Repo Memory OS chưa có rubric riêng, nên review theo Bugs, Security và Compliance.

| # | Pass | Mức | File | Vấn đề | Status |
| --- | --- | --- | --- | --- | --- |
| 1 | Bugs | Important | `crates/mos/src/install.rs` | Installer ghi đè mục MCP trùng tên do người dùng quản lý. | fixed 9ee0cec |
| 2 | Bugs | Important | `crates/mos/src/install.rs` | Installer có thể ghi lại bản cấu hình đã cũ sau khi chờ cấp principal. | fixed 9ee0cec |
| 3 | Bugs | Nit | `crates/mos/src/install.rs` | Một tiến trình Claude ghi ngay giữa lần đọc lại và lần thay tệp vẫn có thể gây xung đột. | fixed dcbd835 |

## Proof

| Yêu cầu | Kết quả |
| --- | --- |
| R20, J4 | Bộ test HTTP 13/13, gồm browse, summary, entity, traverse, context và ghi theo capability. |
| R21, R23, J7 | MCP HTTP và stdio kiểm hai token, đọc sau restart, đường đọc bị ẩn và thu hồi grant. |
| S4, S5, S12 | Fixture hook kiểm đọc sau revoke, escape thẻ trích dẫn, server tắt và server treo. |
| R27 | SessionStart p95 33,6 ms, UserPromptSubmit p95 40,4 ms. Mỗi sự kiện đo 30 lần với bản release và server loopback có dữ liệu. |
| Build, test, lint | WSL `kiri`: release build exit 0, 114 test pass và Clippy exit 0 với `-D warnings`. |

## Declined to judge

- J1–J3 với hai phiên Claude Code thật cần đăng nhập. Kiểm thử tự động dùng giao thức MCP và payload hook với profile tạm.
- Chạy native Windows nằm ngoài phạm vi kiểm chứng của đợt này.

## Verdict

Hai phát hiện Important đã được xác nhận lại sau khi sửa. Code đã qua kiểm tra tự động. M3 chờ bước nghiệm thu Claude Code thật trong kế hoạch.
