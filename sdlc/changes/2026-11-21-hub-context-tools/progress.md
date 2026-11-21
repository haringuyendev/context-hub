---
change: 2026-11-21-hub-context-tools
title: Viết lại bộ tool, hook, skill kiểu context-mode trong Context Hub
owner: Hai
stage: build
next: Hai chọn ở menu finish (merge local / PR / giữ nhánh)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-21 }
  spec: { by: Hai, at: 2026-11-21 }
  plan: { by: Hai, at: 2026-11-21 }
---

## Log

### 2026-11-21 — Hai + Claude
Viết intent: viết lại tool/hook/skill kiểu context-mode trong hub (trừ ctx_upgrade; gộp ctx_search vào hub_find_output; tool chạy script thay hub_run; thêm tra từng dòng kiểu ctx_resume; file/URL vào kho output cục bộ; dùng index code để tìm kiếm khôn hơn). Hai duyệt. Còn mở cho spec: một tool tìm gộp hay hai tool + xếp hạng.

### 2026-11-21 — Hai + Claude (spec)
Viết spec.md R1–R16: hub_exec thay hub_run, hub_batch, hub_index + hub_fetch (tách, fetch_allow), hub_find_output gộp kho + index code, hub_resume, hub_stats, hub_doctor, hub_purge, skill doctor/stats, bộ đo xen kẽ + làm nóng. Builder check 10 câu: 7 Claude tự quyết, 3 hỏi Hai. Hai duyệt.

### 2026-11-21 — Hai + Claude (plan)
Viết plan.md 11 task (Task 11 đo thật cần Hai). Hai duyệt, subagent-driven (implementer Sonnet).
- 2026-11-21: worktree .claude/worktrees/hub-context-tools, nhánh change/hub-context-tools; baseline 1274 pass/0 fail.

### 2026-11-21 — Hai + Claude (build)
- Task 1 complete (cc1dae2: kho v2 — kind, usage_local, current_session, purge, stats; review sạch).
- Task 2 (chạy script) đang chạy. Rủi ro: chưa có.
- 2026-11-21: Task 2 complete (9e3f18b: runScript shell/js/ts, buildExcerpt; review sạch). Task 3 đang chạy suite.
- 2026-11-21: Task 3 code 3606002 (hub_exec thay hub_run, suite 1296/0); review cần sửa: AGENTS.md mô tả sai an toàn của hub_exec + 3 sửa nhỏ. Task 4 đang chạy.
- 2026-11-21: Task 3 complete sau vòng sửa 1 (127ecf6: AGENTS.md đúng mức an toàn hub_exec). Task 4 code 299f049, review cần sửa test lỏng + không fail sau khi lệnh đã chạy; đang sửa.
- 2026-11-21: Task 4 vòng sửa 1 (214ff93): code đúng, test CJK chưa ép rút nhãn → vòng 2 chỉ sửa test. Task 5 đang chạy.
- 2026-11-21: Task 4 complete sau vòng 2 (150a5e6). Task 5 complete (1524bd9: hub_index, hub_fetch; review thử nhiều cách lách SSRF/đường dẫn, đều bị chặn). Rủi ro còn lại đã ghi: DNS rebinding.
- 2026-11-21: Task 6 code 246ae50 (tìm gộp), review cần sửa: mất ứng viên/thông tin hàm khi trả lời lớn. Task 7 code 87eb0ea (hub_resume), review cần sửa: mọi hub_exec chung một khóa lỗi. Đang sửa lần lượt.
- 2026-11-21: Task 6 complete sau vòng sửa 1 (1f1646c). Task 7 đang sửa.
- 2026-11-21: Task 7 complete sau vòng sửa 1 (8bd8710: dấu vân tay script, lật trang không lặp). Task 8 (stats/doctor/purge) chờ suite.
- 2026-11-21: Task 8 complete (37290c8: hub_stats, hub_doctor, hub_purge; review sạch, 2 sửa nhỏ chuyển sang Task 9). Task 9 đang chạy.
- 2026-11-21: Task 9 chờ suite; chưa commit/review.
- 2026-11-21: Task 9 complete (3f7c256: skill doctor/stats, init cho phép sẵn 5 tool, fetch_allow giữ + chuẩn hóa, 0.4.0; suite 1400/0).
- 2026-11-21: Task 10 complete sau vòng sửa 1 (05bec18: bộ đo xen kẽ, làm nóng, 3 câu output lớn trên fixture). Controller: tsc sạch, suite 1405/0 tại 4d77d16. Bắt đầu review toàn nhánh.

### 2026-11-21 — Hai + Claude (review)
- Review toàn nhánh (Opus): With fixes — F1 hub_find_output cắt mất chỗ khớp, F2 nhãn hub_exec = cả script làm tràn trả lời, F3 purge theo phiên không dùng được; F4, F5 sửa bằng làm rõ spec.
- 2026-11-21: một implementer đang sửa F1–F3 (+ server nhận hub_run thêm một bản); chờ suite.
- 2026-11-21: vòng sửa sau review (69f13fb): F1 cắt cửa sổ quanh chỗ khớp, F2 nhãn hub_exec ngắn, F3 purge session "current"; re-review sạch. Controller: tsc sạch, 1411 pass/0 fail. Còn 1 điểm nhỏ về che secret ở nhãn (đưa Hai quyết).
- 2026-11-21: sửa che-rồi-cắt nhãn (9383f1b) theo anh Hai, re-review sạch, 1413 pass/0 fail. Task 11 đo thật đang chạy (8 câu × 2 cấu hình × 5 lượt + làm nóng) ở ~/.ctxhub/bench/2026-11-21-tools.

### 2026-11-21 — Hai + Claude (Task 11: đo thật)
Bộ đo `~/.ctxhub/bench/2026-11-21-tools` (plugin nhánh 9383f1b qua --plugin-dir, Claude, cwd ~/MedViet, 5 lượt/ô + 1 làm nóng, xen kẽ hub/real). Trung vị chi phí:

| câu | chỉ hub (0.4.0) | hub + context-mode |
|---|---|---|
| api | $0,12 | $0,12 |
| anh-huong | $0,34 (0,19–0,49) | $0,34 (0,17–0,37) |
| dang-do | $0,10 | $0,09 |
| lich-su | $0,15 | $0,12 |
| ngoai-le | $0,01 | $0,01 |
| lock-dev (output lớn) | $0,06, điểm 1 | $0,07, điểm 1 |
| log-exception (output lớn) | $0,05, điểm 1 | $0,05, điểm 1 |
| git-hot-file (output lớn) | $0,07, điểm 0,5 | $0,05, điểm 0,5 |
| **tổng 8 câu** | **$0,85 (0,74–1,28)** | **$0,80 (0,69–0,86)** |

- Hai cấu hình gần như ngang nhau; chênh $0,05 nằm trong khoảng dao động (hub có một lượt anh-huong $0,49 kéo max lên).
- Ở 3 câu output lớn, agent ở cả hai cấu hình đều tự dùng Bash/Grep với lệnh in ít (đếm, grep -c, đọc có giới hạn): 47/43 Bash, 20/17 Grep, 4 Read; không có lệnh nào bị hộp cách ly chặn và không gọi hub_exec; context-mode cũng không gọi ctx_*. Vậy lần đo này vẫn chưa kích hoạt được phần giữ output của cả hub lẫn context-mode; chi phí do số lượt tra cứu quyết định.
- git-hot-file điểm 0,5 ở cả hai: bench-guard chặn `git rev-list` (không thuộc danh sách lệnh git chỉ đọc của bộ đo).
- Kết luận cho R16 (chỉ báo cáo): chỉ hub ≈ hub + context-mode. Chỗ tiết kiệm tiếp theo nằm ở câu tra cứu nhiều bước (anh-huong) — đúng hướng "script gọi hub.* trong một bước" anh Hai đề xuất cho change sau.

### 2026-11-21 — Hai + Claude (bổ sung phạm vi)
- Anh Hai: "Làm luôn phần hub có luôn chỗ cho agents viết scripts luôn trong đợt này!". Spec R17–R19 + plan Task 12–14 (b42569f). Hai duyệt; hàm hub.* chỉ đọc + save/load (không ghi lên hub). Stage quay lại build.
- 2026-11-21: Task 11 đo xong (6be928f). Task 12 (đối tượng hub trong script) đang chạy suite; chưa commit/review.
- 2026-11-21: Task 12 complete (9fdd6ac: hub.find/symbol/impact/search/read/fetch trong script; review sạch). Rủi ro: p95 hook gần 300 ms khi máy tải.
- 2026-11-21: Task 13 đang chạy suite, chưa commit.
- 2026-11-21: Task 13 code fa4c6a8 (hub.save/load/list), review cần sửa: che secret làm mất cả giá trị đã lưu; đang sửa. Task 14 bước 1–3 (773dc62: skill ask + tài liệu) review sạch, còn 3 chỉnh nhỏ trước khi đo.
- 2026-11-21: Task 13 vòng sửa 1 (df81340: che giữ cấu trúc JSON, sửa lọt "password" dạng JSON, +N khác) đang re-review; Task 14 chỉnh nhỏ skill đang làm.
- 2026-11-21: Task 12–14 xong (9fdd6ac, fa4c6a8+df81340, 773dc62+1849318). Controller: tsc sạch, 1436 pass/0 fail. Bắt đầu review phần bổ sung.
- 2026-11-21: review phần bổ sung (Opus): A1 lọt secret khi hub.save chuỗi có dấu nháy, A2 ví dụ skill sai dạng trả lời, A3 kết quả có tên không hết hạn. Sửa ở 671197f (suite 1441 pass, 2 fail thời gian, chạy riêng pass); đang re-review.
- 2026-11-21: re-review 671197f: A1–A4 đóng; lỗi mới (do đề xuất dọn kho khi mở): hook dọn kho lớn quá 5 s → vòng lặp bị giết. Vòng sửa 2 đang chạy (chỉ cầu nối dọn, dọn từng đợt, Date/URL, che sâu theo khóa cha). Rủi ro: hook chậm nếu chưa sửa.
- 2026-11-21: vòng sửa 2 (b764f4b: chỉ cầu nối dọn kho, dọn từng đợt 20, Date/URL, che theo khóa cha), suite 1448/0; đang re-review kèm đo kho lớn.
- 2026-11-21: re-review vòng 2 sạch (đo kho lớn: hook 16 ms, cầu nối dọn theo đợt, giữ tiến độ khi bị giết). Phần bổ sung R17–R19 xong; còn đo lại (Task 14 bước 4).
- 2026-11-21: phiên Claude Code mở lại (context-mode tắt trong settings, Code Mode bật). Nhánh ở a74875b, Task 1–14 xong trừ đo lại (Task 14 bước 4); chờ Hai chọn đo lại trước hay merge + cài 0.4.0 trước.
- 2026-11-21 (đính chính): hai lần đo ngày 2026-11-21 (`~/.ctxhub/bench/2026-11-21-sandbox` và `2026-11-21-tools`) chạy thiếu `--extra-plugins`, nên cấu hình "real" thực ra chỉ có hub, không có context-mode (raw không có lần nào nhắc context-mode; lần đo 2026-11-20 có). Các bảng so "hub + context-mode" ngày 2026-11-21 vì vậy là so hub với hub, không dùng để kết luận. Đo lại với `--extra-plugins ~/.claude/plugins/cache/context-mode/context-mode/2.2.0`.
- 2026-11-21: đo lại Task 14 bước 4 đang chạy ở ~/.ctxhub/bench/2026-11-21-tools2 (--extra-plugins context-mode 2.2.0). Rủi ro: tốn ~$15–20.
- 2026-11-21: đo lại 5/82 lượt; real đã nạp context-mode (kiểm raw), hub gọi hub_exec ở anh-huong (6 lần lượt 1). Chờ đo xong.

### 2026-11-21 — Hai + Claude (Task 14 bước 4: đo lại đúng)
`~/.ctxhub/bench/2026-11-21-tools2` (plugin nhánh 6927f71 qua --plugin-dir; real = hub + context-mode 2.2.0 qua --extra-plugins, đã kiểm raw có context-mode; 5 lượt/ô + 1 làm nóng, xen kẽ). Model của `claude -p` lần này là claude-fable-5-2 (mặc định đã đổi), nên số tiền không so được với các ngày trước; trong lần đo này hai cấu hình cùng model.

| câu | chỉ hub (0.4.0) | hub + context-mode |
|---|---|---|
| api | $0,27 | $0,29 |
| anh-huong | $0,77 (0,73–0,89) | $0,80 (0,71–1,25) |
| dang-do | $0,29 | $0,37 |
| lich-su | $0,20 | $0,35 |
| ngoai-le | $0,01 | $0,01 |
| lock-dev | $0,03, điểm 1 | $0,03, điểm 1 |
| log-exception | $0,02, điểm 1 | $0,02, điểm 1 |
| git-hot-file | $0,15, điểm 1 (0,5–1) | $0,10, điểm 0,5 |
| **tổng 8 câu** | **$1,86 (1,76–2,50)** | **$1,95 (1,79–2,97)** |

- Chỉ hub rẻ hơn hub + context-mode khoảng 5% theo trung vị, khoảng dao động trùng nhau; R16 (chỉ hub không tốn hơn): đạt, báo cáo.
- Agent gần như không dùng script: `hub_exec` được gọi 1 lần trên 40 lượt của cấu hình hub; context-mode `ctx_execute` 25 lần trên 40 lượt. Câu output lớn được giải bằng lệnh in ít ở cả hai bên (2 lượt). Lợi ích của `hub.*` trong script chưa được agent khai thác — cần gợi ý mạnh hơn (instructions/skill) ở change sau.
- 2026-11-21: suite trước finish: tsc sạch, 1446 pass / 2 fail (thời gian, load ~13; chạy riêng cả hai pass). Đã đưa menu finish cho Hai, chờ chọn.
- 2026-11-21: vẫn chờ Hai chọn ở menu finish; không có thay đổi code.
