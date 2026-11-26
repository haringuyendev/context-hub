# Spec: `fast_search` Phase 1

## Yêu cầu chức năng

1. **Định dạng `DiscoveryGraph` v1 (`engine/graph/discovery-types.ts`)**:
   - `version: 1`, `producer: "ctxhub-louvain" | "graphify-v1"`, `hub_threshold: number`, `nodes[]`, `edges[]`, `communities[]`.
   - `nodes`: `id`, `label`, `file?`, `line?`, `kind?` (`code | document | section | endpoint | entity | external`), `community`, `degree?`.
   - `edges`: `src`, `dst`, `relation`, `confidence?` (`EXTRACTED | INFERRED | AMBIGUOUS`), `weight?`.
   - `communities`: `id`, `label`, `cohesion`, `node_count`, `top_nodes[]`.
   - Toàn bộ chuỗi trong `discovery_graph` phải qua bước che/kiểm secret (`redactSecrets`, `throwIfSecrets`) trước khi lưu hoặc ghi index.

2. **Producer Hybrid (`engine/graph/discovery.ts`)**:
   - `clusterLouvain`: phân cụm deterministic bằng TypeScript thuần (modularity optimization + contraction).
   - `buildDiscoveryGraphFromGraph`: chuyển `graph.symbols`, `graph.entities`, `graph.routes`, `graph.edges`, kết hợp node tài liệu & heading Markdown (`##`/`###`) cùng cạnh `links_to` / `documents` từ `docs`, tính `hub_threshold = max(50, p99(degree))`.
   - `normalizeGraphifyJson`: chuẩn hóa `graph.json` v1 (`nodes`, `links`/`edges`, `source_location: "L45"`, `file_type: "external"`, `_src`/`_tgt`), tự phân cụm Louvain nếu node chưa có `community` hợp lệ.
   - `ctxhub-index run [--graph-json <path>]`: dùng file `graph.json` chỉ định nếu có, ngược lại tạo baseline `ctxhub-louvain`.

3. **Lưu trữ & Nạp server (`src/fast-search-db.ts`, `src/ingest-fast-search.ts`, `src/api.ts`, `src/mcp.ts`)**:
   - Bảng SQLite `fs_community`, `fs_node`, `fs_edge`, `fs_meta`, cùng `fs_node_fts` (`unicode61 remove_diacritics 2`) và `fs_node_trigram` (`trigram`). Node `external` vẫn giữ để duyệt cạnh nhưng không nạp FTS/trigram.
   - Nạp nguyên tử trong `ingestCodeIndex` khi `IndexJson.discovery_graph` có mặt; xóa sạch theo `submission_id` trong `clearFastSearchGraph` và `deleteSubmission`.
   - Nhập độc lập (vai `dev` / `admin`):
     - `POST /api/submit-discovery` (chấp nhận `DiscoveryGraph` hoặc raw Graphify `graph.json` v1, kiểm tổ tiên `ancestry()`, chặn secret).
     - `hub_submit` với `kind: "discovery-graph"` (tham số `discovery_graph_json`).

4. **Truy vấn `fast_search` (`src/queries/fast-search.ts`)**:
   - Đầu vào: `query` (bắt buộc, không rỗng, ≤ 500 ký tự), `project?`, `repo?`, `branch?`, `depth?` (`0..2`, mặc định `1`), `limit?` (`1..30`, mặc định `12`), `include_external?`, `demote_tests?`, `cursor?`.
   - Tách từ khóa (`splitIdentifier`, `foldText`, biến thể `đ/d`, lọc stopword Việt/Anh và từ chỉ quan hệ), ưu tiên khớp FTS/trigram nhiều tiêu chí + độ phủ từ khóa, đảm bảo mỗi từ khóa giữ tối thiểu 1 seed nếu có, `demote_tests` đẩy file test xuống.
   - Mở rộng BFS 2 chiều `0..depth` hop qua `fs_edge`, chặn đi xuyên qua god node (`degree >= hub_threshold` từ hop thứ 2). Fallback về `g_symbol_fts` / `symbols_fts` nếu repo chưa có `fs_*`.
   - Gộp kết quả từ `search()` (`doc`, `knowledge`, `note`, `feature`, `commit`) và `note_refs` gắn theo file/symbol trúng trên đồ thị.
   - Nhóm `communities`, danh sách `seeds`, `neighbors`, `edges`, `hits`, `note_refs`, `repos` (kèm `commit`, `staleness`).
   - Toàn bộ đầu ra qua `pageObject(..., FAST_SEARCH_BYTES = 6144, ...)` với cursor `"fast_search"`, mỗi node/hit có `ref` (`atOf`) để agent mở tiếp bằng `hub_get` hoặc chuyển sang `hub` (`symbol`/`overview`).

5. **MCP Surface & Kiểm thử**:
   - Top-level `readTool("fast_search", ...)` với `readOnlyHint: true`, `openWorldHint: false`, `usageOf` ghi `mode: "fast_search"`, `"query"` nằm trong `PAYLOAD_ARGS`.
   - `INSTRUCTIONS` (đủ 11 dòng, < 1.280 byte) bổ sung điều hướng: tra cứu diện rộng → `fast_search`, phân tích chi tiết/sửa code → `hub`.
   - Cập nhật test đếm tổng số tool (`14` → `15`, `23` → `24`) và thêm bộ test đầy đủ cho engine, ingest, query, security, byte cap, pagination.
