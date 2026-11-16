# Intent: Agent tự nhớ repo qua context hub
Author: Hai (owner). Status: accepted (Hai, 2026-11-16). Source: idea.

## Problem
Anh Hai làm dự án MedViet và đụng rất nhiều repo. Hôm trước làm repo này, vài tuần sau quay lại thì agent "không có trí nhớ về repo đó mặc dù đã làm trước đó": nó không biết trước đây đã làm gì, không biết tìm lại từ đâu, nên phải quét lại repo, source code và tài liệu. Việc này mất thời gian và tốn token. (Chưa có số đo thời gian hay token.)

Bản hub hiện có (change `2026-10-27-shared-context-hub`) chưa giải quyết được việc này: code chỉ được nạp khi commit, ghi chú cuối phiên chỉ sinh ra khi phiên có commit và viết cho BA, và agent phải được bảo mới đi hỏi hub.

## Proposed outcome
Khi anh Hai quay lại một repo MedViet sau vài tuần và mở phiên mới:
1. Agent tự biết trạng thái hiện tại của repo mà không cần anh nhắc.
2. Khi anh pull code mới về, code đó tự được nạp vào hub.
3. Khi anh hỏi một vấn đề, agent tự rà soát trong hub rồi trả lời, không quét lại repo từ đầu.
4. Sang máy mới, anh chỉ cần file backup của hub và cài plugin/skill là agent nhớ lại được như ở máy cũ.
5. Tốn ít token hơn so với việc để agent quét lại repo.

## Affected users and systems
- Anh Hai: hiện là người dùng duy nhất.
- Agent: Claude chạy trước. (Giả định của agent: là Claude Code trên máy anh Hai; Claude Desktop và agent khác như Codex để sau.)
- Các repo của dự án MedViet trên máy anh Hai.
- Repo `context_hub`: server, engine index, plugin trên nhánh `change/shared-context-hub`.

## Constraints
- Bản đầu hub chạy trên máy anh Hai; lên VPS là việc sau.
- Sao lưu được và mang sang máy khác được bằng một bản backup của db.
- Giữ nguyên quy định về dữ liệu nhạy cảm của bản trước: che dòng chứa mật khẩu, khoá API, chuỗi kết nối; không nhận nội dung từ `.env`, chứng chỉ, dữ liệu mẫu bệnh nhân.
- Một hub dùng chung cho mọi agent: thiết kế không được khoá vào riêng Claude, dù bản đầu chỉ hỗ trợ Claude.
- Giữ SQLite, không đổi sang Postgres hay vector DB, không viết lại bằng Rust ở change này. (Anh Hai đồng ý trong buổi trao đổi 2026-11-16 sau khi xem số đo index his-server: 937 file trong khoảng 4,1 đến 4,6 giây.)

## Open questions
- Change này xây trên nhánh `change/shared-context-hub` đang ở stage review, chưa tích hợp. Tích hợp nhánh đó trước, hay làm tiếp trên nó?
- "Trạng thái hiện tại" của repo gồm những gì: việc đang làm dở, quyết định và lý do, hướng đã thử rồi bỏ, file đã đụng? Phiên không có commit có được ghi lại không?
- Bản trước quy định server không lưu source code nguyên bản (R5) và hub không tự đi lấy dữ liệu (R4). Khi hub nằm trên máy anh Hai, hai quy định này còn giữ không?
- Ghi chú cũ có thể sai so với code hiện tại. Agent kiểm tra thế nào trước khi tin?
- Đo "đỡ tốn token" bằng cách nào để biết đã đạt?
- Context tự đưa vào đầu phiên chiếm tối đa bao nhiêu?
- Agent khác ngoài Claude sẽ được thêm theo thứ tự nào?
