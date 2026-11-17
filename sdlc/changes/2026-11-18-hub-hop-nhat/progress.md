---
change: 2026-11-18-hub-hop-nhat
title: Context Hub hợp nhất (trí nhớ, tiết kiệm token, index code trong một công cụ)
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md (đang nghiên cứu context-mode, deja-vu, GitNexus trước khi viết)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-18 }
links: {}
---
## Log

### 2026-11-18 — Hai + Claude
- Hai nêu ý: gộp khả năng của context-mode và deja (và tham khảo cách index code của gitnexus) vào Context Hub, không chép mã mà đọc repo gốc, hiểu nghiệp vụ rồi làm bản tối ưu hơn; mang một công cụ sang máy khác là đủ.
- Phỏng vấn 6 câu, ghi `intent.md` (Status: draft) bằng lời của Hai; phần Claude suy ra được đánh dấu là giả định. Số liệu lấy từ benchmark ngày 17–18/11 (kết quả thô ở `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/`, git-ignored).
- Chưa có commit mã. Intent chưa được duyệt.
- Còn dở: Hai duyệt intent; 9 câu hỏi mở trong intent.
- Rủi ro: phạm vi rất lớn (ba mảng mới: diễn biến phiên, giảm token đầu ra tool, index code tổng quát); change `2026-11-16-agent-memory-hub` còn mở trên cùng nhánh.

### 2026-11-18 — Hai + Claude (intent được duyệt)
- Hai nhắn "Duyệt intent em nhé!". Trước đó Hai bổ sung: nghiên cứu bản deja đang cài (vshulcz/deja-vu, MIT); gitnexus đang dùng cho cá nhân; Context Hub hướng tới mã nguồn mở và có giấy phép riêng. Đã ghi vào intent.md.
- Ba giả định của Claude trong intent (đo bằng bộ câu hỏi benchmark; gitnexus cũng không cần cài nữa; mỗi mục mang nguồn) chưa được Hai trả lời riêng từng điều; vẫn ghi là giả định và mang sang spec.
- Bước tiếp: nghiên cứu ba công cụ (đọc để hiểu, không chép mã), rồi viết spec.
- Còn dở: spec; các câu hỏi mở trong intent.
- Rủi ro: phạm vi lớn, cần chia nhiều change; change 2026-11-16-agent-memory-hub còn mở trên cùng nhánh.

### 2026-11-18 — Hai + Claude (nghiên cứu ba công cụ, đang chạy)
- Đã tải bản sao nông của ba repo công khai vào thư mục tạm của phiên (ngoài repo, không vào git): `vshulcz/deja-vu` @ 621cef8 (MIT), `abhigyanpatwari/GitNexus` @ 85e7d84 (PolyForm Noncommercial), `mksglu/context-mode` @ 99c5f38 (Elastic-2.0); cả ba commit ngày 2026-11-17.
- Đã giao ba subagent đọc song song, mỗi repo một agent: chỉ đọc mã và tài liệu, không chạy gì từ repo, không chép mã vào báo cáo, không đọc thư mục cấu hình của Hai, không gửi gì ra ngoài. Báo cáo sẽ nằm ở `.ai-sdlc/sdd/2026-11-18-hub-hop-nhat/research/{deja-vu,context-mode,gitnexus}.md` (git-ignored). Chưa có kết quả.
- Không có commit mã.
- Còn dở: đọc ba báo cáo → đề xuất cách chia change và thứ tự → viết spec.
- Rủi ro: báo cáo của subagent là bản tóm tắt, cần đối chiếu lại với mã ở những điểm định dựa vào khi thiết kế.
