---
change: 2026-11-26-context-hub-rust-port
title: Context Hub hiện tại viết lại bằng Rust
owner: Hai
stage: spec
next: ai-native-sdlc:spec → spec.md
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-26 }
links: {}
---
## Log

### 2026-11-26 — Hai + Claude (intent accepted)
- Đo nhanh bản Bun: server ~79 MB RSS (có 2 tiến trình server chạy song song), mcp-bridge ~18 MB × 6, khởi động bun 40–60 ms mỗi hook.
- Viết intent: port 1:1 sang Rust và giữ nguyên contract; index mọi ngôn ngữ qua tree-sitter, bộ trích framework chạy chồng lên; một đồ thị chung; index tăng dần; vẫn nhận graph.json của Graphify. Dùng cho cá nhân; tham khảo Graphify/GitNexus, không chép mã.
- Hai duyệt intent. Change 2026-11-16-context-hub-rust chuyển sang dropped.
- Giả định mang sang spec: giữ SQLite; macOS trước; hub_exec vẫn gọi bun/node; bench giữ TS; desktop không port. Còn mở: cách phân phối binary, ngôn ngữ ưu tiên, thứ tự các mốc.
