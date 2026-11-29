---
change: 2026-11-29-hub-batch-fast
title: hub_batch trả lỗi ngay và chạy song song lệnh độc lập
owner: Hai
stage: plan
next: ai-native-sdlc:plan → ## Plan trong progress.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-29 }
  spec: { by: Hai, at: 2026-11-29 }
links: {}
---
## Design
Cỡ: change nhỏ (bounded): thiết kế ở đây, kế hoạch ở `## Plan`. Chỉ đụng crate `ctxhub-plugin` (`tools/batch.rs`, `local_tools.rs`, fixture, test).

**Yêu cầu**
- **R1 Đoạn trích cho lệnh lỗi.** Dòng của lệnh có `exit_code` ≠ 0 (kể cả quá giờ, 124) có thêm trường `excerpt`: đoạn trích output của chính lệnh đó, dựng bằng `build_excerpt` của `sandbox_run.rs` (phần đầu, dòng lỗi, phần cuối; `intent` rỗng). Có mặt dù agent không gửi `queries`. Lệnh `exit_code` = 0 không có `excerpt` (giữ như hiện tại).
- **R2 Chia chỗ.** Câu trả lời vẫn ≤ `REPLY_LIMIT` (4.096 byte). Chỗ còn lại sau phần khung (mọi dòng `commands`) chia cho đoạn trích trước, phần dư cho kết quả `queries`. Giữa các lệnh lỗi: chia đều, lệnh có output ngắn hơn phần mình được chia thì nhường phần thừa cho lệnh khác (chia kiểu "rót nước" như agy-fast). Khi vẫn quá trần, `fit` cắt đoạn trích (dài nhất trước) trước khi cắt label/id; `exit_code` của mọi lệnh luôn còn. Không bao giờ báo lỗi sau khi lệnh đã chạy.
- **R3 Chạy song song khi được yêu cầu.** Tham số mới `parallel` (boolean, mặc định `false`) và `concurrency` (số lệnh chạy cùng lúc, mặc định 4, kẹp về 1..8, chỉ có tác dụng khi `parallel: true`). Mặc định giữ nguyên hành vi chạy lần lượt. Khi song song: mọi lệnh dùng chung `cwd`; thứ tự dòng trong `commands` của câu trả lời vẫn theo thứ tự agent gửi, không theo thứ tự xong.
- **R4 Quỹ thời gian chung khi song song.** Tham số `budget_ms` (mặc định 600.000, kẹp về 1..600.000), chỉ áp khi `parallel: true`. Mỗi lệnh chạy với timeout = min(`timeout_ms`, thời gian còn lại của quỹ). Lệnh chưa bắt đầu khi quỹ đã hết thì không chạy: dòng của nó có `exit_code: -1`, `bytes: 0`, `not_run: true`, không có `id`.
- **R5 Giữ an toàn và contract.** `check_shell` soát mọi lệnh trước khi chạy lệnh nào (như nay); `cwd` trong dự án; tối đa 20 lệnh, 5 `queries`. Trường hiện có (`label`, `exit_code`, `bytes`, `id`, `results`) giữ tên và kiểu; `excerpt`, `not_run` là trường thêm, chỉ có khi có giá trị. Output đầy đủ vẫn cất vào kho output (`OutputKind::Batch`), `hub_find_output` vẫn tra được; báo cáo usage giữ như nay.
- **R6 Mô tả tool.** Mô tả và schema `hub_batch` trong `local_tools.rs` (và `tests/fixtures/local_tools.json` nếu test so khớp) nói rõ: lệnh lỗi tự kèm đoạn trích; `parallel` chỉ cho lệnh độc lập (không đọc kết quả của nhau); `concurrency`, `budget_ms`.
- **R7 Test.** Test hiện có của `tool_batch.rs` giữ nguyên và xanh. Thêm test: lệnh lỗi không có `queries` vẫn thấy dòng lỗi trong `excerpt`; lệnh thành công không có `excerpt`; 20 lệnh lỗi output lớn vẫn ≤ 4.096 byte và đủ `exit_code`; 3 lệnh `sleep 1` song song xong dưới ~2 s và thứ tự dòng giữ nguyên; quỹ thời gian hết thì lệnh sau có `not_run`; lệnh bị `check_shell` từ chối vẫn chặn cả nhóm ở chế độ song song.

**Thiết kế (hướng; chi tiết để builder chọn)**
- Chạy song song bằng `std::thread` (scope) với hàng đợi chia việc, giới hạn `concurrency` luồng; không thêm tokio hay dependency (crate plugin không tạo runtime nhiều luồng, AGENTS.md). `script_run::run` đã chạy mỗi lệnh trong process group riêng và tự giết khi quá giờ.
- Kho output (`Store`, giữ một `rusqlite::Connection`) chỉ ghi trên luồng chính sau khi lệnh xong; luồng phụ trả `ScriptResult` về.
- Đoạn trích dựng từ `ScriptResult.stdout` (stdout+stderr đã gộp theo thứ tự) trước khi cất; cắt theo byte UTF-8 an toàn (không để nửa ký tự).

**Quyết định của Claude (Hai kiểm khi duyệt)**
- Tên tham số `parallel`/`concurrency`/`budget_ms` và giá trị 4/8/600.000: lấy theo giả định intent; quỹ mặc định bằng timeout tối đa của một lệnh để không làm lệnh dài bị cắt bất ngờ (agy-fast dùng 150 s).
- Đoạn trích được ưu tiên chỗ hơn kết quả `queries` (lỗi là thứ agent cần nhất khi có lỗi).
- Lệnh chưa chạy dùng `exit_code: -1` + `not_run: true` thay vì đổi kiểu `exit_code` sang null, để không phá agent đọc số.
- Ở chế độ lần lượt không có quỹ chung (giữ hành vi hiện tại).

**Ngoài phạm vi**
- Lệnh thành công trả thêm một dòng output (agy-fast có); `hub_exec` đổi hành vi; gộp tìm kiếm (`batch_search` của agy-fast); đo hiệu quả trên transcript thật.

**Trả lời Open questions của intent**
- Quỹ thời gian chung: có, chỉ khi song song (R4).
- Số lệnh cùng lúc: mặc định 4, tối đa 8 (R3).
- Lệnh chạy được: chỉ `exit_code` như nay (R1).

## Log

### 2026-11-29 — Hai + Claude (intent accepted)
- Mở change sau khi so hub_batch với agy-fast run_checks: thiếu đoạn trích lỗi, chỉ chạy lần lượt.
- Hai duyệt intent kèm các giả định: mặc định vẫn chạy lần lượt, song song khi agent yêu cầu; quỹ thời gian chung khi song song; 4/8 lệnh cùng lúc (chốt ở spec); lệnh chạy được chỉ trả exit_code; không thêm dependency.

### 2026-11-29 — Hai + Claude (spec accepted)
- Design R1–R7 (đoạn trích lỗi, chia chỗ, parallel/concurrency, budget_ms, giữ contract, mô tả tool, test); builder check sạch. Hai duyệt kèm 4 quyết định của Claude (quỹ 600 s, đoạn trích ưu tiên hơn queries, not_run + exit_code -1, chạy lần lượt không có quỹ chung).
