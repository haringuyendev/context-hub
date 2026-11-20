# Intent: Viết lại bộ tool, hook, skill kiểu context-mode trong Context Hub

Author: Hai (chủ repo). Status: accepted (Hai, 2026-11-21). Source: idea.

## Problem
- Lời anh Hai (2026-11-21): "Hiện tại triết lý của context_hub đã giống giống kiểu context-mode rồi, chỉ là bên context_hub đã có thêm phần index code nữa đúng k nè? Nhưng anh vẫn muốn viết lại các tools, hooks, skill của context-mode theo context_hub".
- Sau change 2026-11-20-hub-sandbox (v0.3.0), hub mới thay được phần chặn output lớn (`hub_run` chỉ chạy lệnh trong danh sách trắng, `hub_find_output`). Agent vẫn chưa làm được những việc context-mode làm được: chạy một đoạn script tự lọc dữ liệu rồi chỉ in kết quả, gộp nhiều lệnh và truy vấn vào một lần gọi, đưa file/trang web vào kho để tìm, xem thống kê tiết kiệm, kiểm tra cài đặt, xóa dữ liệu kho.
- Đo 2026-11-21 (`~/.ctxhub/bench/2026-11-21-sandbox`): câu "đếm trong file lớn" agent phải tự viết script bằng Bash vì hub không có tool chạy script; hộp cách ly không được dùng lần nào. Chênh $0,78 (chỉ hub) với $0,67 (hub + context-mode) do bộ nhớ đệm prompt theo thứ tự chạy, không do sản phẩm.

## Proposed outcome
- Context Hub có bộ tool, hook và skill làm được những việc của context-mode (trừ `ctx_upgrade`), viết theo cách của hub (tiếng Việt, dẫn nguồn, gắn với repo/phiên của hub), để anh Hai tắt hẳn context-mode mà không mất khả năng nào đang dùng.
- Thành công khi: (giả định) bộ đo `bench/` đã sửa (xen kẽ thứ tự, làm nóng bộ đệm, có câu bắt buộc output lớn) cho thấy cấu hình chỉ hub không tốn hơn hub + context-mode, và mỗi tool của context-mode có tool/hook/skill tương ứng trong hub hoặc được ghi rõ vì sao không làm.

## Affected users and systems
- Dev dùng Claude Code có plugin hub (anh Hai trước).
- Plugin `plugin/` (cầu nối MCP, hook, skill), có thể cả server nếu thống kê đi qua bảng `usage`.
- Bộ đo `bench/`.

## Current system
- context-mode 2.2.0 đang cài, có 9 tool: `ctx_execute` (chạy code/lệnh, trả cái nó in), `ctx_batch` (nhiều lệnh + tìm trong một lần), `ctx_index` (đưa file/text/URL vào kho), `ctx_search`, `ctx_resume` (khối trạng thái ≤ 2 KB sau nén), `ctx_stats`, `ctx_doctor`, `ctx_upgrade`, `ctx_purge`; 3 skill: ctx-doctor, ctx-stats, ctx-upgrade; hook SessionStart, UserPromptSubmit, PreToolUse, PostToolUse. Giấy phép Elastic License 2.0.
- Hub v0.3.0 đã có: `hub_run` (danh sách trắng, không cho phép sẵn, Claude Code hỏi quyền), `hub_find_output` (tìm kho output cục bộ SQLite FTS5 ở `<CTXHUB_CONFIG_DIR>/sandbox/`), hook PreToolUse chặn và chuyển lệnh, PostToolUse thay output MCP bên thứ ba > 4 KB; sổ phiên và gói chuyển giao `<hub-data>` khi mở phiên/sau nén; bảng `usage` trên server (`POST /api/usage`, chỉ kích thước); skill ask, index, note, remember; index code (đồ thị lời gọi, endpoint, tính năng, ảnh hưởng).
- Claude Code chỉ cho hook thay output tool MCP, không thay output Bash (docs/hook-contract.md hàng 11).

## Constraints
- Viết lại từ hành vi đã quan sát, không chép mã context-mode (Elastic License 2.0); repo hướng tới mã nguồn mở.
- Làm cho Claude Code trước (giả định, như change trước).
- Tool chạy code/lệnh tùy ý không được cho phép sẵn; Claude Code hỏi quyền như `ctx_execute` (anh Hai chốt 2026-11-20).
- Output thô ở máy dev, không lên server; mọi thứ vào kho qua bộ che secret; hook p95 dưới 300 ms; log chỉ ghi kích thước.
- Không dùng python/timeout/curl/wget trong mã và test.

## Decisions (anh Hai, 2026-11-21)
- Bỏ `ctx_upgrade` (hub đã cài qua marketplace); gộp `ctx_search` vào `hub_find_output`.
- Tool chạy script mới **thay** `hub_run` (không đứng cạnh).
- Làm thêm kiểu tra lại từng dòng như `ctx_resume` (ngoài gói chuyển giao hiện có).
- File/URL đưa vào kho (`ctx_index`) dùng chung kho output cục bộ.
- Lời anh Hai: "nếu mình có index tools rồi thì mình có thể tối ưu hoá search được k nhỉ?" → tìm kiếm của hub dùng cả index code (tên file, symbol, tính năng) để tìm đúng hơn và ít lượt hơn so với chỉ tìm toàn văn như context-mode.

## Open questions
- Tìm kiếm gộp: một tool trả cả kết quả từ kho output lẫn index code, hay giữ hai tool và chỉ dùng index code để xếp hạng kết quả kho? (để spec chốt)
