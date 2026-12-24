# Review: Thư mục dữ liệu ở cấp người dùng
Range: 9231bad..f6067e9. Reviewer: Claude Opus (subagent độc lập). Ngày: 2026-12-24. Pass và mức độ theo REVIEW.md.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Security | Important | hub/crates/plugin/src/session_log.rs:452, :681 | Ghi danh một thư mục thì lệnh, kết luận và file sửa đã ghi lúc chưa ghi danh bị gửi lên hub. Trái R7 và docs/usage.vi.md:85. Reviewer đã tái hiện. | fixed 3c9f17c |
| 2 | Bugs | Important | hub/crates/plugin/src/events/tool.rs:133, events/stop.rs:415, journal.rs:233 | Nhật ký mở cục bộ thiếu mốc git, nên file người dùng sửa sẵn bị tính là việc của phiên và ghi lên hub. Reviewer đã tái hiện. | fixed 3c9f17c |
| 3 | Bugs | Important | hub/crates/core/src/config.rs:142, hub/crates/store/src/backup.rs:181 | README đặt `CTXHUB_DATA=~/.ctxhub`; `projects/` nằm cùng chỗ nên `admin restore` từ chối vì thư mục không trống. Reviewer đã tái hiện. | fixed 3c9f17c |
| 4 | Compliance | Important | hub/.cargo/config.toml:3, CONTRIBUTING.md:27, .github/workflows/ci.yml:60 | `cargo test --manifest-path hub/Cargo.toml` chạy từ gốc repo không đọc cấu hình này, nên test ghi vào `~/.ctxhub` thật. Reviewer đã tái hiện. | fixed 3c9f17c |
| 5 | Bugs | Nit | hub/crates/core/src/config.rs:213 | `.ctxhub` là symlink thì bị bỏ qua không báo. | needs decision |
| 6 | Compliance | Nit | .env.example:5 | Còn ghi mặc định cũ, thiếu `CTXHUB_HOME`. | needs decision |
| 7 | Compliance | Nit | hub/crates/plugin/src/events/record.rs:3 | Chú thích "Silent in an unenrolled folder" không còn đúng. | needs decision |
| 8 | Compliance | Nit | hub/crates/index/tests/common/mod.rs:124 | Chú thích nêu đường dẫn mặc định cũ. | needs decision |

## Declined to judge
- Dời thư mục, bản cũ gửi lại ghi chú, `hub_note` không đánh dấu nhật ký, chưa dọn `projects/`: đã nêu trong spec, không tệ hơn mô tả.
- `e2e-note.json` dùng đường dẫn cũ: đã ghi ở progress.md.
- Xóa tay `projects/<hash>` khi còn `.ctxhub` cũ thì hàng đợi cũ được chép lại: gần với điểm đã chấp nhận.
- Hai test `ctxhub-server` đỏ: ngoài phạm vi, reviewer không chạy.
- Bộ test đầy đủ và độ trễ: reviewer không chạy vì máy dùng chung.

## Verdict
Ready to merge: No. Phần đường dẫn và chép dữ liệu tốt, nhưng bước chuyển từ chưa ghi danh sang ghi danh làm lộ dữ liệu cục bộ; lỗi restore và lỗi test ghi vào thư mục thật cũng phải sửa trước.

Sau khi sửa (3c9f17c): cả 4 Important đã sửa. Lỗi 1–3 có test đỏ trước rồi xanh; lỗi 4 kiểm bằng lệnh của CI với `HOME` giả. Bốn Nit để Hai quyết. Chưa có lượt review thứ hai cho phần sửa.
