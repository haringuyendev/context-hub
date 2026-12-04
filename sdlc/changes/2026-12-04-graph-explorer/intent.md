# Intent: Duyệt đồ thị code offline kiểu Graphify

## Problem
Index local đã có `discovery_graph` (cụm Louvain hoặc đồ thị Graphify nhập qua `--graph-json`), nhưng dev không có cách nào xem nó ngoài hub: không duyệt được cụm, không đọc được quan hệ của một symbol, không truy được đường giữa hai symbol.

## Proposed outcome
Cho dev mở index local để duyệt cụm, đọc quan hệ của một symbol, truy đường giữa hai symbol và xem tổng quan đồ thị.

- HTML mở trực tiếp, tìm symbol toàn snapshot, chọn cụm và xem nguồn cùng quan hệ.
- Lệnh `path` tìm đường ít cạnh nhất, lệnh `explain` cho biết quan hệ trực tiếp, lệnh `report` xuất Markdown.
- Dùng lại `discovery_graph` của index hiện tại và index đã nhập đồ thị Graphify.

## Affected users and systems
Dev dùng `ctxhub index` trên máy mình. Chạm `crates/index` (lệnh mới `index graph`) và bộ nhập Graphify trong `crates/core/src/discovery.rs`. Server, store và plugin không đổi.

## Constraints
Chạy local, không cần server, không gọi mạng. File HTML tự chứa dữ liệu. Không ghi đè file của người dùng khi không được yêu cầu.

## Open questions
Không còn. Hai đồng ý phạm vi ngày 2026-12-04.
