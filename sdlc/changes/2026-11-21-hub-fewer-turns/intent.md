# Intent: Agent gom bước tra cứu vào một script để bớt lượt

Author: Hai (chủ repo). Status: accepted (Hai, 2026-11-21). Source: idea.

## Problem
- Lời anh Hai (2026-11-21): "Về bản chất agents tốn token là do nó đang phải g[ọi nhiều bước]…" và "Mở change mới làm luôn nhé em" — sau khi thấy agent tốn token chủ yếu vì đi nhiều lượt.
- Đo 2026-11-21 (`~/.ctxhub/bench/2026-11-21-tools2`, cấu hình chỉ hub, trung vị 5 lượt): chi phí tăng gần tỉ lệ với số lượt; mỗi lượt đọc lại 13–21k token ngữ cảnh, phần agent viết ra chỉ 1–2%.
  - lock-dev 2 lượt $0,03; lich-su 8 lượt $0,20; api 10 lượt $0,27; dang-do 10 lượt $0,29; anh-huong 25 lượt $0,77 (390k token đọc lại).
- Bản 0.4.1 đã cho script trong `hub_exec` gọi `hub.find/symbol/impact/search/read/fetch/save/load/list`, nhưng agent gần như không dùng: `hub_exec` chỉ 1 lần trên 40 lượt; agent tốn khoảng 33 lần `ToolSearch` để nạp tool.

## Proposed outcome
- Với câu cần từ 2 bước tra cứu trở lên, agent nghĩ ngắn các bước rồi gom vào một script dùng `hub.*`, theo đợt (thường 2–4 lượt), chỉ in phần cần trả lời, lưu kết quả trung gian bằng `hub.save` để dùng lại.
- Câu đơn giản (một lần gọi `hub`) vẫn gọi thẳng.
- Thành công khi (giả định): đo lại bộ 8 câu, câu `anh-huong` giảm rõ số lượt và token đọc lại so với 25 lượt / 390k; tổng không tốn hơn lần đo 2026-11-21-tools2 cùng model; câu trả lời có điểm không thấp hơn.

## Affected users and systems
- Dev dùng Claude Code có plugin hub (anh Hai trước).
- `src/mcp.ts` (instructions theo vai), skill `plugin/skills/ask`, hook của plugin, tool `hub_exec`/`hub`, bộ đo `bench/`.

## Current system
- Plugin 0.4.1: `hub_exec` chạy script shell/JS/TS, JS/TS có sẵn `hub.*` (đọc + `save/load/list`), không cho phép sẵn nên Claude Code hỏi mỗi lần (anh Hai chốt 2026-11-20).
- Tool `hub` (server) mode find/symbol/impact/changes/recall/get; các tool MCP của plugin là tool hoãn, agent phải `ToolSearch` trước khi gọi (docs/hook-contract.md hàng 8).
- Skill `ask` đã có mục "Output lớn và phiên dài" nhắc `hub_exec`/`hub.*` nhưng chưa có quy tắc gom bước hay ví dụ.
- Bộ đo xen kẽ + làm nóng (Task 10 change trước); báo cáo có số lượt, token, chi phí.

## Constraints
- Claude Code trước (giả định, như các change trước).
- Không cho phép sẵn tool chạy mã tùy ý.
- Không chép mã context-mode; hook p95 dưới 300 ms, lỗi thì cho qua; dữ liệu thật không vào repo.

## Decisions (anh Hai, 2026-11-21)
- Giữ việc hỏi quyền cho `hub_exec` như `ctx_execute` của context-mode (context-mode cũng không cho phép sẵn; anh Hai thường chạy bypass nên không bị hỏi; trong bộ đo cả hai đều được cho phép). Không thêm loại script "an toàn để cho phép sẵn". Change tập trung vào hướng dẫn, ví dụ mẫu và lời nhắc.

## Open questions
- "Lệnh gộp sẵn" cho câu hay gặp (vd. tính năng → endpoint + hàm gọi + bảng; sửa X ảnh hưởng gì): thêm mode mới cho tool `hub` hay để script mẫu trong skill?
- Hook nhắc khi gọi `hub` lần 2 liên tiếp: có muốn không, hay chỉ dựa vào hướng dẫn?
