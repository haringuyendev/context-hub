# Review: hub-context-tools

Range: 6cb0899..1969c21 · Reviewer: Claude Opus 5.5 (subagent, whole branch) · Date: 2026-11-21
Kiểm: tsc sạch; bun test 1405 pass / 5 skip / 0 fail (4d77d16); bench 67 pass (05bec18); reviewer chạy lại 143 test liên quan tại HEAD.

## Findings

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| F1 | Bugs | Important | plugin/core/tools/find.ts:106-111; output-store.ts:186 | Hit quá ngân sách bị cắt từ đầu chuỗi, mất đúng từ cần tìm (needle ở ký tự ~2.946 của đoạn 3,5 KB không có trong kết quả, không có `next`). Sửa: cắt cửa sổ quanh chỗ khớp. | fixed 69f13fb |
| F2 | Bugs | Important | plugin/core/tools/exec.ts:75; find.ts:99-115 | `hub_exec` lưu cả script làm nhãn; nhãn lặp trong mọi hit và không bị cắt → script 5.000 ký tự làm mọi `hub_find_output` khớp output đó lỗi "vượt giới hạn" suốt 7 ngày. Sửa: nhãn ngắn + cắt nhãn trong `page()`. | fixed 69f13fb |
| F3 | Compliance | Important | plugin/core/local-tools.ts:188; tools/ops.ts:115-129 | `hub_purge` theo `session` không dùng được: id phiên của cầu nối không hiện ở đâu. Sửa: nhận `session: "current"` và hiện id phiên trong `hub_stats`. | fixed 69f13fb |
| F4 | Compliance | Nit | tools/ops.ts:44 | `hub_stats` luôn ghi "server: không có" (hub không có chế độ đọc usage theo người dùng) — R8 chỉ đạt một phần, cần ghi vào spec. | fixed (spec R8 làm rõ) |
| F5 | Compliance | Nit | local-tools.ts:71-84 | R12 đọc được là cả 5 tool cho phép sẵn mang `readOnlyHint`; code (theo plan) không gắn cho `hub_index` vì nó ghi kho. Cần ghi rõ trong spec. | fixed (spec R12 làm rõ) |

Khuyến nghị (không thành dòng): server `USAGE_TOOLS` nhận thêm `hub_run` một bản nữa cho plugin 0.3.0 còn báo về hub dùng chung; hook WebFetch hiện gợi ý `hub_exec` + fetch thô (bỏ qua chặn SSRF) — đổi sang `hub_fetch` cần sửa spec; thêm test cho F1 (khớp sau 2,4 KB) và F2 (script > 3 KB).

## Sau vòng sửa (re-review Opus, 69f13fb)
- (a) đã sửa 9383f1b theo quyết định anh Hai (che rồi mới cắt nhãn 150 ký tự; bỏ `\r`). Còn lại (Minor):  nhãn `hub_exec` cắt dòng đầu ở 120 ký tự **trước** khi che secret → mảnh token Bearer < 20 ký tự có thể lưu nguyên (R13); (b) cắt cửa sổ/nhãn theo UTF-16 có thể tách emoji; nhãn > 150 ký tự trùng phần đầu thay nhau khi index/fetch lại; `hub_purge` theo nhãn chưa chuẩn hóa nhãn như lúc cất. Ngoài phạm vi: bộ che bỏ sót `X=secret` không ở đầu dòng và URL `postgres://user:pass@` (có từ trước).

## Declined to judge
- Tiến trình nền (`cmd &`) chạy tiếp sau khi script kết thúc bình thường: spec chỉ yêu cầu giết khi hết giờ, giống `hub_run` cũ.
- Một `TextDecoder` dùng chung stdout/stderr có thể làm vỡ ký tự nhiều byte bị tách: có từ trước change.
- R15 (không chép mã context-mode): không có mã nguồn context-mode để so.

## Verdict
With fixes. Thiết kế đúng plan, các đường nhạy cảm (SSRF, đường dẫn/secret, sổ phiên không lưu code) vững; nhưng F1, F2 làm hỏng chính `hub_find_output` — tính năng change này hướng tới — và ảnh hưởng trực tiếp tới đo Task 11; F3 là sửa nhỏ.

## Review phần bổ sung (Task 12–14), Range 6be928f..668fe89 · Claude Opus 5.5 · 2026-11-21

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| A1 | Security | Important | plugin/core/output-store.ts:138-150 | `hub.save` che trên chuỗi JSON đã escape: `API_KEY="…"`, `password="…"` trong chuỗi bị lưu nguyên (R13/R18). Sửa: che từng giá trị lá đã giải mã, kèm ngữ cảnh khóa. | open |
| A2 | Bugs | Important | plugin/skills/ask/SKILL.md:36 | Ví dụ kiểm rỗng sai với dạng trả lời impact/symbol thật (không có `items`) → không bao giờ lưu kết quả thật và báo "hub chưa có thông tin này". | open |
| A3 | Bugs | Important | plugin/core/output-store.ts:122,157-165,277-288 | Kết quả có tên không hết hạn (cleanup chỉ chạy khi kho > 500 MB) và `hub_purge all` không xóa chúng (R18). | open |
| A4 | Compliance | Nit | AGENTS.md; docs/local-run.md | Ghi "1 MB mỗi dự án" trong khi code giới hạn 1 MB mỗi giá trị. | open |

Verdict: With fixes — SDK vững (token, lỗi, chặn fetch/đường dẫn dùng chung); ba lỗi nhỏ, khoanh vùng.
