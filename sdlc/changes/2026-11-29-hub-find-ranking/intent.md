# Intent: hub find nhanh hơn và xếp kết quả đúng hơn, vẫn trên FTS5
Author: Hai (owner). Status: accepted (Hai, 2026-11-29). Source: idea (spike đo tìm kiếm ngày 2026-11-29; mục tri thức `search-engine-direction`).

## Problem
Tool `hub` mode find (agent dùng nhiều nhất để tra code) chậm và hay xếp sai:
- **Chậm:** đo qua MCP trên hub thật (project medviet, 23 repo): 600–1100 ms mỗi lần gọi; mục tiêu R29 của rust-port là p95 ≤ 50 ms phía server (perf-report ghi 568 ms).
- **Xếp sai:** thử 15 câu hỏi về code của chính repo context-hub (đáp án là một file): file đúng ở vị trí 1 chỉ 1/15, trong top-5 chỉ 6/15. Gõ đúng tên symbol (`sandbox_mode`) vẫn chỉ ở vị trí 3; vị trí 2 gần như luôn là một tính năng không liên quan (ví dụ `M02F00720` từ fixture mini-his); flow đứng đầu thường là hàm test.
- Chưa có bộ đo chất lượng tìm kiếm nào trong repo; `bench/` chỉ đo cả agent (chạy Claude/Codex, tốn tiền, lâu).

## Proposed outcome
- `hub` find nhanh rõ rệt trên hub thật, tiến gần mục tiêu R29.
- Kết quả xếp theo mức liên quan thật: gõ đúng tên symbol hoặc đường dẫn thì kết quả đó đứng đầu; code test và tính năng không liên quan không chiếm chỗ trong top-5.
- Có bộ câu hỏi chuẩn trong repo (đáp án là file hoặc symbol) và một lệnh đo tỉ lệ đúng ở vị trí 1, trong top-5 và độ trễ, không cần chạy agent; mỗi lần chỉnh tìm kiếm đều đo được tăng hay giảm.
- Vẫn dùng SQLite FTS5 (Hai chốt 2026-11-29: không làm Tantivy trong change này).

## Affected users and systems
- Agent (Claude Code, Codex, Antigravity) và người dùng hỏi qua tool `hub` mode find; có thể cả `hub_search` vì dùng chung hàm `search()`.
- `hub/crates/server/src/mcp/hub_tool.rs` (mode find), `hub/crates/store/src/queries/search.rs`, `flows.rs`; test của crate store/server; bộ đo mới.

## Current system
Từ spike (chỉ đọc DB thật bằng script bun):
- `find_flows` (`store/src/queries/flows.rs`) chạy truy vấn `node_fts MATCH` riêng cho từng repo: 23 lần, 7–20 ms mỗi lần, tổng ~225 ms; một truy vấn chung cho cả 23 repo (`n.rsk IN (...)`) mất ~15 ms. Bước tìm flow chứa symbol khớp ~105 ms.
- `search()` (`store/src/queries/search.rs`) tính `snippet()` cho mọi dòng `chunk_fts` khớp, không LIMIT: 138–221 ms với 1.500–2.800 dòng; bỏ snippet còn 38–73 ms. Truy vấn node (symbol/feature) cũng tính snippet và đếm cạnh cho mọi dòng.
- Mode find trong `hub_tool.rs` ghép kết quả bằng `interleave` theo loại cố định (flow, feature, hit, symbol), không theo điểm.
- `fts_terms`/`fts_query` nối các từ bằng OR.
- Còn ~300–600 ms chưa đo ra (tìm theo đường dẫn, commit, danh sách tính năng, phần MCP).
- Mục tri thức `search-engine-direction` (Hai đồng ý 2026-11-29) ghi thứ tự: bộ đo → profile → chỉnh xếp hạng trên FTS5 → liên kết chính xác → mới xét Tantivy.

## Constraints
- Giữ FTS5 và SQLite; không thêm dependency tìm kiếm mới.
- Giữ contract của tool `hub` (khuôn JSON, trần kích thước trả lời, phân trang bằng cursor); thứ tự trong `items` được phép đổi. (Giả định: đổi thứ tự không phá agent nào, vì agent đọc theo nội dung.)
- Bộ câu hỏi trong repo chỉ dùng dữ liệu không nhạy cảm (code context-hub và fixture); câu hỏi về repo thật của MedViet để ngoài repo, như quy ước của `bench/`.
- Đo hiệu năng trên bản sao DB, không ghi vào hub thật.

## Open questions
- Mục tiêu cụ thể cho change này: em giả định p95 phía server ≤ 150 ms và top-5 ≥ 12/15 trên bộ câu hỏi; mục tiêu 50 ms của R29 có thể cần change sau. Spec sẽ chốt sau khi đo được phần ~300–600 ms còn lại.
- `hub_search` dùng chung `search()`: chỉnh xếp hạng cho cả hai hay chỉ mode find? (Giả định: phần tăng tốc áp cho cả hai, phần xếp chung theo điểm chỉ ở mode find.)
