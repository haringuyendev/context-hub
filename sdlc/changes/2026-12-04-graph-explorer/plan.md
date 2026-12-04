# Plan: Duyệt đồ thị code offline

## Files that change
`hub/crates/index/src/graph_view.rs` (mới), `hub/crates/index/src/cli.rs`, `hub/crates/index/src/lib.rs`, `hub/crates/index/assets/graph.html` (mới), `hub/crates/index/tests/graph_view.rs` (mới), `hub/crates/core/src/discovery.rs`, `README.md`, `README.vi.md`.

## Order of work
- [x] Thêm test CLI cho đường đi, tên trùng, dữ liệu HTML và index thiếu đồ thị.
- [x] Thêm lệnh local và giao diện cho discovery graph.
- [x] Mở bản đồ xuất từ index Context Hub trong trình duyệt offline và kiểm tra 15 kích thước.
- [x] Chạy kiểm tra toàn workspace và kiểm tra Bun với binary release.
- [x] Review lần 2: `export --force`, code span trong báo cáo, xếp hạng cạnh liên cụm.

## Risks
Đồ thị lớn làm file HTML lớn; bản đồ giới hạn số nút vẽ cùng lúc. Sửa chiều cạnh Graphify đổi dữ liệu nhập qua `--graph-json` cho cả hub.

## Proof
`cargo test -p ctxhub-index --test graph_view`, unit test `shortest_path_matches_all_four_node_graphs`, `cargo test --workspace`, clippy, `bun test` với binary release.
