---
change: 2026-11-18-hub-hop-nhat
title: Context Hub hợp nhất (trí nhớ, tiết kiệm token, index code trong một công cụ)
owner: Hai
stage: intent
next: Hai đọc và duyệt intent.md → ai-native-sdlc:spec (bắt đầu bằng nghiên cứu context-mode, deja, gitnexus)
blocked_by: Hai (duyệt intent)
test_lock: false
approvals:
links: {}
---
## Log

### 2026-11-18 — Hai + Claude
- Hai nêu ý: gộp khả năng của context-mode và deja (và tham khảo cách index code của gitnexus) vào Context Hub, không chép mã mà đọc repo gốc, hiểu nghiệp vụ rồi làm bản tối ưu hơn; mang một công cụ sang máy khác là đủ.
- Phỏng vấn 6 câu, ghi `intent.md` (Status: draft) bằng lời của Hai; phần Claude suy ra được đánh dấu là giả định. Số liệu lấy từ benchmark ngày 17–18/11 (kết quả thô ở `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/`, git-ignored).
- Chưa có commit mã. Intent chưa được duyệt.
- Còn dở: Hai duyệt intent; 9 câu hỏi mở trong intent.
- Rủi ro: phạm vi rất lớn (ba mảng mới: diễn biến phiên, giảm token đầu ra tool, index code tổng quát); change `2026-11-16-agent-memory-hub` còn mở trên cùng nhánh.
