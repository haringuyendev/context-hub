# Review: hub-fewer-turns

Range: 616d277..2faf3f6 · Reviewer: Claude Opus 5.5 (subagent, whole branch) · Date: 2026-11-21
Kiểm: tsc sạch; reviewer chạy 124 test liên quan pass; controller chạy toàn bộ khi load ~17: 1475 pass, 1 fail (thời gian, sending the session log).

## Findings

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| F1 | Bugs | Important | src/queries/symbol-overview.ts:149; feature-overview.ts:94-96 | Callers/callees/tables bị cắt ở 10 mục trước khi phân trang, không có tổng, cờ cắt hay `more` → "X dùng ở đâu" trả 10/40 nơi gọi như thể đủ (vi phạm R2). | open |
| F2 | Compliance | Nit | plugin/skills/ask/SKILL.md:28 | Dòng cũ vẫn bảo viết script `hub_exec` cho "sửa X ảnh hưởng gì", mâu thuẫn quy tắc mới (dùng overview). | open |
| F3 | Bugs | Nit | src/queries/symbol-overview.ts:111-117 | `path:dòng` với path không có trong repo nào → tra symbol "path:18" → báo `symbol_not_found` thay vì không tìm thấy file. | open |
| F4 | Bugs | Nit | src/hub-tool.ts:149; feature-overview.ts:34 | Mode feature bỏ qua `repo` nhưng vẫn lặp lại trong `more.args`. | open |
| F5 | Compliance | Nit | progress.md (bảng R8) | Bảng ghi "8 câu" nhưng 7 dòng; token đọc lại chỉ có anh-huong; thiếu số lượt vài câu. | fixed (progress.md bảng đầy đủ) |

## Declined to judge
- Chi phí theo câu ở R8: spec để chỉ báo cáo.
- Tra luồng theo mã tính năng có tìm được luồng trên repo MedViet thật không: cần dữ liệu thật.

## Verdict
With fixes. Hai mode dựng đúng trên truy vấn sẵn có, trong giới hạn byte, test tốt; nhưng cắt im lặng ở 10 mục (F1) làm agent có thể báo danh sách nơi dùng thiếu như thể đủ.
