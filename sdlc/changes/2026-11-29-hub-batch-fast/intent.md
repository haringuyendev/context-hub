# Intent: hub_batch trả lỗi ngay và chạy song song lệnh độc lập
Author: Hai (owner). Status: accepted (Hai, 2026-11-29). Source: idea (so sánh với agy-fast `run_checks`, 2026-11-29; tech debt ghi trong ghi chú phiên).

## Problem
- Khi một lệnh trong `hub_batch` lỗi, agent chỉ thấy `exit_code` khác 0 và số byte, không thấy dòng lỗi nào, trừ khi đã đoán đúng từ khóa trong `queries`. Agent phải gọi thêm `hub_find_output` để xem lỗi, tốn thêm một lượt gọi: đúng thứ việc gom lệnh muốn tránh.
- Các lệnh luôn chạy lần lượt. Một nhóm lệnh độc lập (ví dụ `cargo test -p a`, `cargo clippy`, `bun test`) mất tổng thời gian của từng lệnh cộng lại, dù chạy cùng lúc được.
- agy-fast (`run_checks`) đã làm cả hai: lệnh lỗi được chia phần dung lượng trả lời để hiện đoạn lỗi (đầu + cuối), lệnh chạy được chỉ còn một dòng; chạy song song mặc định 4 lệnh (tối đa 8), có quỹ thời gian chung 150 s.

## Proposed outcome
- Lệnh lỗi hoặc quá giờ trong `hub_batch` tự kèm đoạn trích output (dòng lỗi, phần đầu, phần cuối) trong câu trả lời, không cần `queries` và không cần gọi thêm tool. Lệnh chạy được không tốn thêm chỗ.
- Agent chọn được chạy song song cho nhóm lệnh độc lập; tổng thời gian gần bằng lệnh lâu nhất thay vì tổng các lệnh.
- Những gì đang có vẫn giữ: output đầy đủ cất trong kho trên máy, `queries` vẫn dùng được, trần kích thước trả lời không đổi.

## Affected users and systems
- Agent (Claude Code, Codex, Antigravity) gọi `hub_batch` qua plugin; hook chặn lệnh build/test vốn chuyển agent sang tool của hộp.
- `hub/crates/plugin/src/tools/batch.rs`, mô tả và schema tool trong `hub/crates/plugin/src/local_tools.rs` (và fixture `tests/fixtures/local_tools.json`), test `hub/crates/plugin/tests/tool_batch.rs`; skill/rules markdown nhắc tới `hub_batch` nếu có.

## Current system
- `batch_tool` (`tools/batch.rs`): tối đa 20 lệnh, soát mọi lệnh bằng `check_shell` trước khi chạy (một lệnh bị từ chối thì không lệnh nào chạy), chạy **lần lượt** qua `script_run::run` trong cùng `cwd`, timeout riêng từng lệnh (mặc định 120 s, tối đa 600 s), không có quỹ thời gian chung. Mỗi dòng trả `label`, `exit_code`, `bytes`, `id`; không có đoạn trích. `fit` thu câu trả lời về trần (`REPLY_LIMIT`).
- `hub_exec` đã có `build_excerpt` (`sandbox_run.rs`: đoạn khớp ý định, phần đầu, dòng lỗi, phần cuối) cho output không vừa câu trả lời; `hub_batch` chưa dùng.
- stdout và stderr đã được gộp theo thứ tự (`run_process`), nên output cất đã có dòng lỗi.
- Test hiện có `commands_run_one_after_another_in_the_same_cwd` giữ hành vi chạy lần lượt (lệnh sau đọc file lệnh trước ghi).

## Constraints
- Giữ luật an toàn: soát `check_shell` cả nhóm trước khi chạy, `cwd` trong dự án, Claude Code vẫn hỏi xác nhận `hub_batch`.
- Giữ trần kích thước trả lời và cách `fit` không bao giờ báo lỗi sau khi lệnh đã chạy.
- Không ghi gì lên hub; output chỉ ở kho trên máy.
- Giả định: mặc định vẫn chạy lần lượt (giữ test và các lệnh phụ thuộc nhau); song song chỉ khi agent yêu cầu.
- Giả định: không thêm dependency mới.

## Open questions
- Có thêm quỹ thời gian chung cho cả lần gọi (lệnh chưa kịp chạy báo "chưa chạy") như agy-fast không? (Giả định: có, khi chạy song song.)
- Giới hạn số lệnh chạy cùng lúc: em giả định mặc định 4, tối đa 8 như agy-fast; spec chốt.
- Lệnh chạy được có nên còn một dòng output (ví dụ dòng cuối) như agy-fast, hay chỉ `exit_code` như hiện tại? (Giả định: giữ như hiện tại để tiết kiệm chỗ.)
