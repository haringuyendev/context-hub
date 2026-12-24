---
change: 2026-12-23-user-level-workdir
title: Thư mục dữ liệu ở cấp người dùng, dùng được từ mọi thư mục
owner: Hai
stage: review
risk: medium
next: Hai review và merge PR, quyết bốn Nit trong review.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-12-23 }
  spec: { by: Hai, at: 2026-12-24 }
links: { pr: "https://github.com/haringuyendev/context-hub/pull/6" }
---
## Plan
Viết lại sau khi làm; code đã có trước khi spec được duyệt.
- [x] Đường dẫn chung và chép dữ liệu cũ ở core
- [x] Index, hook, bridge dùng đường dẫn chung
- [x] Nhật ký cục bộ cho thư mục hub không biết
- [x] Test và tài liệu
- [x] Hai duyệt spec (2026-12-24)
- [ ] Review, PR

## Log

### 2026-12-23 — Hai + Claude
- Hai chốt phạm vi, cách xử lý dữ liệu cũ, nhánh gốc và phạm vi sửa test (xem intent.md). Nhánh `change/user-level-workdir`, tách từ `origin/master` 9231bad.
- Code xong, chưa commit. `workdir_of` (core) là nơi duy nhất tính đường dẫn; `crates/plugin/src/local.rs` giữ nhật ký của thư mục hub không biết.
- Kiểm tra: clippy và fmt sạch; test Rust xanh trừ hai test của `ctxhub-server` (`hub_tool`, `mcp_transport`) đỏ sẵn từ 68e77a1, khi instructions đổi sang tiếng Anh; `bun test` 124/124; `latency.rs` (release) p95 cao nhất 133 ms.
- Khi máy tải nặng, vài test có giới hạn thời gian đỏ (`concurrent_hooks_start_one_server`, `a_single_5_mb_line…`), chạy riêng thì xanh.
- Còn mở: ghi chú gửi bằng `hub_note` chưa đánh dấu nhật ký; `projects/` chưa có dọn dẹp; `scripts/hook-probe/codex/scenarios/e2e-note.json` còn dùng `.ctxhub/notes`.

### 2026-12-24 — Hai + Claude
- Hai duyệt spec. Commit e4ba917 (spec) và f6067e9 (code). Review độc lập: 4 Important, 4 Nit, chưa merge được. Chưa push, chưa mở PR.
- Sửa 4 finding Important ở 3c9f17c. Test Rust: 1811 xanh, 2 đỏ sẵn (`hub_tool`, `mcp_transport`); `bun test` 124/124; p95 cao nhất 195 ms; clippy và fmt sạch. Còn 4 Nit chờ quyết định.
- PR opened: https://github.com/haringuyendev/context-hub/pull/6
