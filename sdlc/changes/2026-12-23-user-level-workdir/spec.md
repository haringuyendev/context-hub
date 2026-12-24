# Spec: Thư mục dữ liệu ở cấp người dùng
Status: Hai duyệt 2026-12-24. Các yêu cầu do Claude viết từ bốn quyết định của Hai ở intent.md. Không có plan.md. Risk: medium.

## Requirements
- R1. Workdir của một gốc: `CTXHUB_WORKDIR` nếu đặt, không thì `<home>/projects/<hash>`. `<home>` là `CTXHUB_HOME`, mặc định `~/.ctxhub`. `<hash>` là 16 ký tự hex đầu của SHA-256 đường dẫn thật. Mỗi worktree có thư mục riêng.
- R2. Indexer, hook và bridge dùng chung một hàm `workdir_of` trong `ctxhub-core`.
- R3. Gốc của một thư mục là thư mục gần nhất có `.git`, hoặc có `repo.json` ở workdir mới, hoặc `.ctxhub/repo.json` cũ.
- R4. Lần đầu dùng một gốc chưa có thư mục mới mà có `<gốc>/.ctxhub`: chép dữ liệu qua thư mục tạm rồi đổi tên. Không sửa, không xóa bản cũ. Chép lỗi thì dùng tiếp bản cũ. Không chép `cache/` (tự dựng lại ở lần index sau), file khóa, symlink và file lạ.
- R5. `~/.ctxhub` không bao giờ bị coi là dữ liệu cũ của thư mục `~`.
- R6. Phiên ở thư mục hub không biết có nhật ký cục bộ: prompt, lệnh, file sửa, kết luận. `hub_resume` đọc được.
- R7. Dữ liệu của thư mục chưa ghi danh không vào hàng đợi, không gửi lên hub, không gây yêu cầu ghi chú khi dừng lượt. `CTXHUB_SESSION_LOG=0` tắt hẳn; `CTXHUB_WORKDIR` cũng tắt, vì lúc đó mọi gốc dùng chung một thư mục.
- R8. `~/.ctxhub/projects` có quyền 0700, vì có thể chứa prompt của mọi thư mục.
- R9. Yêu cầu viết ghi chú nêu cách thay thế (`hub_note`) khi agent không ghi được file ngoài workspace.
- R10. Hook vẫn giữ p95 dưới 300 ms (`latency.rs`).

## Flagged concerns
- Đổi chỗ thư mục thì nhật ký cũ không đi theo, vì khóa là đường dẫn. Thư mục còn `.ctxhub` cũ thì được chép lại.
- Bản binary cũ chạy sau khi đã chép vẫn đọc và gửi hàng đợi cũ. Bản ghi phiên được hub lọc trùng; ghi chú trong `outbox/` có thể gửi hai lần.
- File ghi chú nằm ngoài repo nên agent có thể phải xin quyền ghi. Ghi chú gửi bằng `hub_note` không đánh dấu nhật ký, nên hook có thể hỏi lại sau 30 phút và vẫn tạo ghi chú tự động cuối phiên.
- `projects/` chưa có cơ chế dọn thư mục cũ.

## Design
- `ctxhub-core::config`: `state_home`, `project_dir_of`, `workdir_of` (kèm chép dữ liệu cũ), `make_workdir` (0700), `repo_cache_of`.
- `ctxhub-plugin::local`: thư mục hub không biết có `project.json` làm dấu. Nhật ký được mở trước khi hỏi hub, để hub treo không làm mất nhật ký. Khi có `repo.json` thì thư mục không còn là cục bộ.
- `RepoContext::is_local` chặn hàng đợi bản ghi và ghi chú.

- Thêm sau review: `journal::settle_local` là bước duy nhất chuyển nhật ký từ cục bộ sang repo đã ghi danh. Bản ghi và file sửa trước đó ở lại máy, mốc git chụp tại lúc chuyển. Hệ quả: khi hub chưa kịp trả lời ở lần đầu dùng một repo đã ghi danh, phần ghi trong lúc chờ cũng chỉ ở trên máy.

## Business rules
- Dữ liệu của thư mục chưa ghi danh không rời máy.
- Bản cũ trong repo chỉ được đọc, không sửa, không xóa.

## User journeys
- Mở phiên ở thư mục bất kỳ, làm việc, rồi gọi `hub_resume` để đọc lại.
- Nâng cấp ctxhub, mở phiên ở repo cũ: nhật ký và hàng đợi cũ vẫn còn.

## Scenarios
- Thư mục thường, git chưa ghi danh, hub treo, repo con, hai thư mục lồng nhau: `crates/plugin/tests/local.rs`.
- Chép dữ liệu cũ, nhiều luồng cùng chép, chép lỗi, thư mục `~`: `crates/core/tests/workdir.rs`.

## Policies applied
- AGENTS.md: không sửa test để che lỗi. Hai cho phép đổi đường dẫn và thiết lập test.

## Assumptions
- Mọi bản cài ctxhub trên máy được nâng cấp cùng lúc.

## Answers to open questions
- Bốn quyết định của Hai ghi ở intent.md.

## Out of scope
- Dọn thư mục cũ trong `projects/`; đánh dấu nhật ký khi gửi bằng `hub_note`; sửa hai test `ctxhub-server` đỏ sẵn.
