# Review: hub_batch trả lỗi ngay và chạy song song lệnh độc lập
Range: 68b8c51..0a85652. Reviewer: claude-opus-5-5 (subagent, đọc nguội). Ngày: 2026-11-29. Pass và mức độ theo REVIEW.md.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | hub/crates/plugin/src/tools/batch.rs:359-370 | Khi nhiều lệnh lỗi, mỗi phần chỗ nhỏ nên `build_excerpt` chỉ kịp lấy phần đầu (dòng "Compiling…"); dòng lỗi ở cuối output (cargo, tsc, npm) bị bỏ. Reviewer tái hiện: 4 lệnh build lỗi, không excerpt nào có dòng lỗi. R1 không đạt đúng trường hợp nó nhắm tới. | fixed b298379 |
| 2 | Bugs | Important | hub/crates/plugin/src/tools/batch.rs:359-370 | Chia chỗ theo độ dài output thô + hệ số 3/4 cố định, không đo lại: ví dụ trả 3.184/4.096 byte, bỏ phí ~900 byte có thể chứa dòng lỗi. | fixed b298379 |
| 3 | Security | Important | hub/crates/plugin/src/tools/batch.rs:344,370 | `excerpt` dựng từ stdout thô, chưa che secret; trước đây mọi thứ `hub_batch` trả đều qua kho output (đã che). Lệnh lỗi in token sẽ đưa token vào ngữ cảnh model. | fixed b298379 |
| 4 | Compliance | Important | hub/crates/plugin/src/tools/batch.rs:303-306 | Lỗi của runner (spawn EAGAIN, ghi file script) ở một lệnh làm cả lần gọi trả `fail` sau khi mọi lệnh đã chạy, mất hết output: trái ràng buộc "không báo lỗi sau khi lệnh đã chạy"; dễ gặp hơn khi 8 lệnh spawn cùng lúc. (Reviewer xếp Nit; Claude xếp lại Important theo tác hại.) | fixed b298379 |
| 5 | Bugs | Nit | hub/crates/plugin/src/tools/batch.rs:303-347 | `run_all` giữ mọi `ScriptResult` (tối đa 50 MB mỗi lệnh) tới khi xong cả nhóm, kể cả chế độ lần lượt. | won't fix: minor, để Hai quyết (giữ output tới khi xong nhóm) |
| 6 | Compliance | Nit | hub/crates/plugin/src/tools/batch.rs:156-173 | `fit` cắt hết excerpt trước khi cắt hit của `queries` (theo plan), trái với R2 "đoạn trích ưu tiên hơn queries"; reviewer chưa tái hiện được tác hại. | won't fix: minor, chưa tái hiện được tác hại; để Hai quyết |
| 7 | Compliance | Nit | hub/crates/plugin/src/tools/batch.rs:1,154 | Doc module còn ghi "Runs shell commands in order"; doc `fit` chưa nói bước excerpt. | won't fix: minor (doc), để Hai quyết |

## Declined to judge
- Lệnh bị quỹ chung cắt cũng trả 124 như quá timeout riêng: spec không phân biệt.
- Lệnh song song cùng ghi một file trong `cwd`: ngoài phạm vi theo Risks, mô tả tool đã cảnh báo.
- Test thời gian (< 2000 ms, >= 1000 ms) trên máy CI bận: biên hợp lý, plan đã chấp nhận rủi ro.

## Verdict
Ready to merge: With fixes — runner song song và contract ổn, có test; nhưng đoạn trích chưa hiện dòng lỗi khi nhiều lệnh cùng lỗi và chưa che secret. Cả hai sửa gọn trong `batch.rs`.
