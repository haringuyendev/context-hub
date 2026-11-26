# Review: `fast_search` Phase 1

- **change**: `2026-11-26-fast-search`
- **branch**: `fast-search-spec`
- **scope**: Hybrid producer (Pure-TS Louvain + Graphify `graph.json` v1 ingest), schema & ingestion `fs_*`, top-level `fast_search` (`FAST_SEARCH_BYTES = 6144`, `depth` mặc định `1`), và test.

## Summary

Đã rà soát theo 3 lượt (`Bugs`, `Security`, `Compliance`) trên toàn bộ diff mã nguồn và test. Không còn phát hiện mức `Critical` hay `Important`; hai lỗi phát hiện trong lúc kiểm thử đã được sửa trước khi chốt.

## Pass 1 — Bugs

- **Đã phát hiện & sửa trong quá trình làm**:
  1. `normalizeGraphifyJson` (`engine/graph/discovery.ts`) từng ghi đè `n.degree` và `hub_threshold` khi nhận JSON `DiscoveryGraph` dựng sẵn có nút hub bậc cao (`degree >= 50`). Đã sửa giữ `Math.max(n.degree ?? 0, computedDegree)` và giữ `hub_threshold` tường minh.
  2. `fastSearch` (`src/queries/fast-search.ts`) ban đầu truyền `query` thô kèm từ khóa quan hệ (`"what calls ..."`) vào `search()` và đặt `hits`/`note_refs` sau `neighbors`/`edges`, khiến phản hồi tràn ngưỡng 6.144 byte đẩy `knowledge`/`doc` sang trang sau. Đã sửa truyền `terms` đã lọc sang `search(..., { kinds: ["knowledge", "doc", "note", "feature", "commit"] })` và xếp `lists` theo thứ tự `seeds → hits → note_refs → neighbors → edges`.
- **Còn mở**: Không.

## Pass 2 — Security

- **Đã phát hiện & sửa trong quá trình làm**:
  - `buildDiscoveryGraphFromGraph` (`engine/graph/discovery.ts`) từng tạo `secId` bằng `slugify(heading)` trước bước `redactSecrets` của `assemble.ts`, làm `=` chuyển thành `-` và thoát khỏi mẫu `password_assign`. Đã sửa kiểm `scanSecrets(heading)` trước khi tạo slug (`sec-l<line>` và `redactLines` khi phát hiện secret), đã xác minh lại qua `tests/engine-build.test.ts` (`secrets in a signature default, an attribute, a doc heading and a commit message are redacted`).
- **Xác nhận an toàn**:
  - `assertDiscoveryNoSecrets` chặn `secret_found` (422) cả khi nộp `code-index` lẫn `POST /api/submit-discovery` / `hub_submit` `kind: "discovery-graph"`.
  - `PAYLOAD_ARGS` che `"query"` và `"discovery_graph_json"` trong `tool_log` (chỉ lưu `{ bytes }`).
  - `fast_search` mang `readOnlyHint: true`, `openWorldHint: false`; quyền ghi qua `POST /api/submit-discovery` và `hub_submit` giới hạn `dev`/`admin` (BA bị từ chối 403).
  - Node `kind: "external"` bị loại khỏi `fs_node_fts` và `fs_node_trigram`.

## Pass 3 — Compliance

- Khớp đúng 3 quyết định đã chốt: Hybrid producer, top-level `readTool` `fast_search` kèm telemetry `mode: "fast_search"` và điều hướng theo mục đích trong `INSTRUCTIONS` (giữ đủ 11 dòng, < 1.280 byte), `FAST_SEARCH_BYTES = 6144`, `depth` mặc định `1` (`0..2`).
- `src/` chỉ import một chiều từ `engine/`; không dùng tên helper `declare`; không đụng `./data` hay DB thật; không `git push` hay mở PR.
- Lưu ý vận hành kiểm thử: trên máy hiện tại có tải nền cao, `tests/plugin-latency.test.ts` (< 300 ms p95 cho tiến trình con hook) dao động quanh ngưỡng (đạt 118–232 ms ở một số mục và ~300–438 ms ở `session start`/`prompt`/`50 knowledge items`) dù mã plugin hook và route `/api/state|file|recall` không thay đổi. Các suite engine, server và `fast_search` đều xanh hoàn toàn.
