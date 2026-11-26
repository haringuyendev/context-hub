# Intent: `fast_search` cho tra cứu diện rộng (Phase 1)

## Bối cảnh

`hub` hiện tại tối ưu cho lập kế hoạch và triển khai chi tiết trên repo C#/TS (8 mode `find`, `symbol`, `impact`, `changes`, `recall`, `get`, `feature`, `overview`, giới hạn 4.096 byte). Khi agent chỉ cần **khám phá / tra cứu thông tin diện rộng** (tổng quan kiến trúc, các cụm tính năng liên quan, mở rộng theo quan hệ đồ thị 1–2 hop, kết hợp code + docs + work notes + knowledge + features + commits, hoặc repo nhiều ngôn ngữ được đánh dấu từ Graphify `graph.json`), agent phải tự nối nhiều lượt tìm kiếm hoặc grep nhiều file.

## Mong muốn

Thêm công cụ MCP **`fast_search`** độc lập ở cấp cao nhất, hoạt động song song với `hub`:
1. **Nguồn dữ liệu hybrid**:
   - Baseline zero-Python: thuật toán Louvain viết bằng TypeScript thuần trên đồ thị `engine/graph/` + tiêu đề/liên kết tài liệu Markdown trong `ctxhub-index`, tạo `discovery_graph` tự động ngay cả khi máy dev không có Python/`graphify`.
   - Hỗ trợ đầy đủ nhập `DiscoveryGraph` chuẩn hóa hoặc `graph.json` v1 từ Graphify (`--code-only`) qua `IndexJson.discovery_graph`, flag `--graph-json <path>` ở `ctxhub-index`, route `POST /api/submit-discovery`, và `hub_submit` `kind: "discovery-graph"`. (Tự động chạy tiến trình con `graphify`/`uvx` để sang Phase 2.)
2. **Bề mặt MCP rõ vai**:
   - Đăng ký `fast_search` là top-level `readTool` (`readOnlyHint: true`, `openWorldHint: false`), che tham số `query` khỏi `tool_log`, ghi telemetry `mode: "fast_search"`.
   - Hướng dẫn trong `INSTRUCTIONS` (giữ đủ 11 dòng và < 1.280 byte theo kiểm tra hiện hành) và mô tả tool phân luồng theo mục đích: tra cứu/khám phá diện rộng → `fast_search`; lập kế hoạch/phân tích tác động/triển khai chi tiết → `hub`.
3. **Ngân sách và độ sâu**:
   - Trần phản hồi mặc định `FAST_SEARCH_BYTES = 6144` byte, phân trang qua cursor `"fast_search"`.
   - Độ sâu duyệt đồ thị mặc định `1` hop (cho phép `0..2`).

## Ngoài phạm vi (Phase 1)

- Không tự động spawn tiến trình ngoài (`graphify` / `uvx`) trong `ctxhub-index` (Phase 2).
- Không giữ nguyên kết quả lớn hơn 6.144 byte khi thiếu phân trang.
- Không sửa hành vi chi tiết của 8 mode `hub` hiện có.
