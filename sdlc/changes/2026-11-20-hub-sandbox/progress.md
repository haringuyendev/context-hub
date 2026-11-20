---
change: 2026-11-20-hub-sandbox
title: Hộp cách ly output trong Context Hub (thay context-mode)
owner: Hai
stage: review
next: Hai xem kết quả đo Task 10 → ai-native-sdlc:finish (merge, cài 0.3.0)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-20 }
  spec: { by: Hai, at: 2026-11-20 }
  plan: { by: Hai, at: 2026-11-20 }
---

## Log

### 2026-11-20 — Hai + Claude
Viết intent: hộp cách ly output trong Context Hub thay context-mode, chỉ cho Claude Code, hook chặn như context-mode, output gốc ở máy dev, server chỉ nhận số đo và kết luận ngắn. Hai duyệt. Còn mở cho spec: chặn những lệnh nào / theo ngưỡng; công tắc tắt chặn.

### 2026-11-20 — Hai + Claude (spec)
Viết spec.md (R1–R14): hai lớp chặn cho Claude Code, hub_run/hub_find_output trong cầu nối MCP, kho ở máy dev, ba công tắc. Builder check 10 câu: 8 tự trả lời (đánh dấu quyết định của Claude), 2 hỏi Hai: cho phép sẵn hub_run; không chặn Read file mã nguồn. Hai duyệt.

### 2026-11-20 — Hai + Claude (plan)
Viết plan.md 10 task (Task 1 thử hook, Task 10 đo thật cần Hai). Hai duyệt plan, cách làm subagent-driven (implementer Sonnet, Claude điều phối).
- 2026-11-20: worktree .claude/worktrees/hub-sandbox, nhánh change/hub-sandbox từ 3e6022d. Baseline: tsc sạch, 1161 pass / 2 fail: (1) package.json còn 0.1.0 trong khi plugin 0.2.0 (lỗi của lần phát hành 0.2.0) → sửa 272952e; (2) plugin-latency parent folder chập chờn khi máy tải, chạy riêng 3/3 pass.

### 2026-11-20 — Hai + Claude (build)
- Task 1 xong (fffe50c): deny tới model; updatedMCPToolOutput chỉ cho MCP, Bash không; Read offset/limit đủ để Edit. Ruling: Task 8 chỉ thay output MCP bên thứ ba.
- Sửa package.json 0.2.0 (272952e).
- Task 2 code xong (09f8d63, 8 test, suite 1171 pass/0 fail), chưa review. Dừng vì hết hạn mức sử dụng.

### 2026-11-20 — Hai + Claude (build, tiếp)
- Task 2 review sạch, complete (09f8d63).
- Task 3 code 33e92cf; review cần sửa 3 Important (cắt dòng dài bậc hai, find nuốt lỗi DB, nhãn chưa che secret) — chờ Task 4 xong mới sửa.
- Task 4 implementer đang chạy. Rủi ro: test plugin-latency chập chờn khi chạy cả suite.

### 2026-11-20 — Hai + Claude (build, tiếp 2)
- Task 4 code 7ebd1aa (runInSandbox; suite 1191 pass/0 fail), đang review.
- Task 3 vòng sửa 1 đang chạy (3 Important).
- Rủi ro: excerpt trả agent lấy từ output gốc chưa che (chỉ bản trong kho được che) — chờ review quyết.

### 2026-11-20 — Hai + Claude (build, tiếp 3)
- Task 3 complete sau vòng sửa 1 (08f8aab: cắt dòng tuyến tính, find chỉ nuốt lỗi cú pháp FTS, nhãn được che).
- Task 4 vòng sửa 1 đang chạy: test intent, nhánh kho null, nhánh không khớp, tiến trình nền báo nhầm 124, trần 50 MB, find không bọc, nhãn cắt trước khi che.

### 2026-11-20 — Hai + Claude (build, tiếp 4)
- Task 4 complete sau vòng sửa 1 (d3e1bde). Task 1–4 xong, đã tick plan.
- Task 5 (route /api/usage) đang chạy. Minor hoãn: tiến trình nền mồ côi sau khi lệnh xong; lệnh vượt trần báo 137.

### 2026-11-20 — Hai + Claude (build, chờ)
- Task 5 code xong, implementer đang chạy toàn bộ test; chưa review. Không có commit mới của controller.
- 2026-11-20: Task 5 suite đầy đủ có 2 fail, implementer đang chạy lại để xác định (có thể do tải máy). Chưa review.

### 2026-11-20 — Hai + Claude (build, tiếp 5)
- Task 5 complete (ef7a5f1, /api/usage). Task 6 complete (7a49617, hub_run + hub_find_output trong cầu nối; suite 1213 pass/0 fail). Ruling: giữ hai test cầu nối cũ đã sửa (14→16 tool; hub tắt vẫn trả tools/list) vì spec đổi hành vi — Hai xem ở finish.
- Task 7 (quy tắc chặn trước) đang chạy.

### 2026-11-20 — Hai + Claude (build, tiếp 6)
- Task 7 code 8fd50e1 (suite 1220/0); review cần sửa: lời gọi thay chỉ giữ đoạn khớp (cd x && build chạy sai thư mục) + chặn nhầm --version/--help. Chờ Task 8 xong mới sửa.
- Task 8 (nối hook) đang chạy suite.
- 2026-11-20: Task 8 suite đầy đủ có 3 fail, implementer đang chạy lại để xác định. Chưa commit/review Task 8.
- 2026-11-20: vẫn chờ Task 8 chạy lại suite; không có thay đổi mới.

### 2026-11-20 — Hai + Claude (build, tiếp 7)
- Task 7 complete (b66ae38: lời gọi thay giữ cả lệnh; --version/--help không chặn). Task 8 complete (fb4a6f3; controller chạy suite 1239 pass/0 fail, tsc sạch). Ruling: ghi hub_run vào sổ phiên ở adapters.ts thay record.ts.
- Task 9 code eaabfe6 (allowRunTool, bench, AGENTS.md, 0.3.0); review cần sửa: permissions sai kiểu bị ghi đè. Vòng sửa 1 đang chạy.

### 2026-11-20 — Hai + Claude (review)
- Task 9 complete (c2f0069). Suite trước review: 1247 pass/1 fail (latency khi tải 19), chạy riêng pass.
- Review toàn nhánh (Opus): With fixes — F1 hub_run chạy sai cwd, F2 hub_run cho phép sẵn bỏ qua luật quyền Bash (cần Hai quyết), F3 spec R3 cần sửa theo phạm vi MCP; 5 Nit.
- 2026-11-20: Hai chọn F2 "Cầu nối tự kiểm luật Bash"; spec R3 + quyền hub_run đã sửa (d1c4ded). Một implementer đang sửa F1, F2, F4, F5, F8 + bọc JSON.parse; F6, F7 won't fix. Sau đó re-review → Task 10 (cần Hai).
- 2026-11-20: vòng sửa sau review (fc00bdc): F1, F4, F5 fixed, suite 1265/0. Re-review (Opus): F2 vẫn lách được (env prefix, wrapper, &, cwd do agent chọn). Cần Hai quyết hướng F2.
- 2026-11-20: Hai chọn "Chỉ chạy loại lệnh hook chuyển" cho F2 (spec 393348a). Implementer đang làm; rủi ro: chặn quá chặt làm agent phải chạy Bash nhiều hơn.
- 2026-11-20: dc7ffa6 (hub_run chỉ chạy loại lệnh hook chuyển, suite 1272/0); re-review còn hở (đoạn không hợp lệ phía sau, lệnh viết trong nháy, ghi file, path ngoài dự án) → vòng danh sách trắng chặt đang chạy. Rủi ro chấp nhận cần Hai xem: npm run/bun --preload chạy code trong dự án.
- 2026-11-20: F2 đóng: dc7ffa6, 8abe0ee (danh sách trắng), fb8e17c (bỏ cho phép sẵn hub_run, Hai chốt sau khi so với context-mode). Suite 1274 pass/0 fail, tsc sạch. Còn Task 10.

### 2026-11-21 — Hai + Claude (Task 10: đo thật)
Bộ đo `~/.ctxhub/bench/2026-11-21-sandbox` (plugin nhánh fb8e17c qua --plugin-dir, Claude, 3 lượt/ô, cwd ~/MedViet). Trung vị chi phí:

| câu | chỉ hub (mới) | hub + context-mode |
|---|---|---|
| api | $0,18 (0,12–0,19) | $0,12 (0,09–0,13) |
| anh-huong | $0,34 (0,32–0,36) | $0,28 (0,25–0,35) |
| dang-do | $0,11 (0,09–0,19) | $0,12 (0,12–0,13) |
| lich-su | $0,14 (0,05–0,23) | $0,14 (0,14–0,15) |
| ngoai-le | $0,01 | $0,01 |
| **tổng 5 câu** | **$0,78** | **$0,67** |
| file-lon (mới) | $0,05, điểm 1 | $0,04, điểm 1 |

- R14 (chỉ hub ≤ $0,85): đạt ($0,78). Nhưng cùng ngày, hub + context-mode rẻ hơn ($0,67); chênh lệch nằm ở api và anh-huong, trong khoảng dao động của 3 lượt.
- Câu file-lon không kích hoạt lớp chặn: agent tự viết script nhỏ (python3) in đúng hai con số, output nhỏ, không có lệnh bị chặn, không gọi hub_run. Vậy lần đo này chưa đo được tiết kiệm của hộp cách ly; nó chỉ cho thấy hộp cách ly không làm tốn hơn mốc.
- Không chạy `init` trên máy thật (sẽ khởi tạo lại hub); hub_find_output đã có sẵn trong settings. Plugin 0.3.0 chưa cài vào Claude Code: sẽ cài khi merge/phát hành.
