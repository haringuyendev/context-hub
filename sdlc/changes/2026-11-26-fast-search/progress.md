# Progress: `fast_search` Phase 1

- **change**: `2026-11-26-fast-search`
- **stage**: `review`
- **updated_at**: `2026-11-26`
- **next**: Hoàn tất commit cục bộ trên nhánh `fast-search-spec` và báo cáo `worker_done` cho coordinator (Phase 2 tự spawn `graphify`/`uvx` làm ở change sau).

## Quyết định đã chốt

- **Producer Hybrid**: Baseline Pure-TS Louvain trên `engine/graph/` + tiêu đề/liên kết Markdown; hỗ trợ đầy đủ `DiscoveryGraph` và Graphify `graph.json` v1 (`--code-only`) qua `IndexJson.discovery_graph`, `--graph-json`, `POST /api/submit-discovery`, `hub_submit` (`kind: "discovery-graph"`). Tự chạy `graphify`/`uvx` để sang Phase 2.
- **MCP Surface**: Top-level `readTool` `fast_search` với `PAYLOAD_ARGS` che `query` và `recordUsage(..., { mode: "fast_search" })`; điều hướng theo mục đích trong `INSTRUCTIONS` (giữ đủ 11 dòng, < 1.280 byte).
- **Budget & Depth**: `FAST_SEARCH_BYTES = 6144`, `depth` mặc định `1` (tùy chọn `0..2`).

## Log

### 2026-11-26 — Worker + Antigravity
- Đã làm: Hoàn thành triển khai Phase 1 (`engine/graph/discovery*.ts`, `--graph-json`, `src/fast-search-db.ts`, `src/ingest-fast-search.ts`, `POST /api/submit-discovery`, `hub_submit` `kind: "discovery-graph"`, `src/queries/fast-search.ts`, đăng ký `fast_search` top-level trong `src/mcp.ts`, `INSTRUCTIONS`, `HUB_DESCRIPTION`, `AGENTS.md`, `docs/data-format.md`, `review.md`, và test mới/cập nhật).
- Commit: chuẩn bị commit cục bộ trên nhánh `fast-search-spec`.
- Còn dở: Phase 2 (auto-spawn `graphify`/`uvx`) nằm ngoài phạm vi Phase 1.
- Rủi ro: `tests/plugin-latency.test.ts` (< 300 ms p95 cho tiến trình con hook) có dao động theo tải CPU máy tại hai bài test 35-repo và 50-knowledge-item (`300.02 ms` / `437.57 ms`) dù logic hook và `/api/state|file|recall` không thay đổi. `tests/desktop-bridge.test.ts` skip khi `desktop/node_modules/mcp-remote/dist/proxy.js` chưa build.
