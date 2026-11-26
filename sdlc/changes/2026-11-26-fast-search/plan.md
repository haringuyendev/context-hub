# Plan: `fast_search` Phase 1

**Goal:** Triển khai `fast_search` Phase 1 (Hybrid producer: Pure-TS Louvain + Graphify `graph.json` v1 ingest, standalone top-level MCP tool `fast_search`, budget 6.144 byte, depth mặc định 1 hop).

**Spec:** `sdlc/changes/2026-11-26-fast-search/spec.md`

## Tasks

- [x] **Task 1: Engine DiscoveryGraph & Louvain (`engine/graph/discovery-types.ts`, `engine/graph/discovery.ts`, `engine/build.ts`, `engine/assemble.ts`, `engine/cli.ts`, `engine/run.ts`, `engine/types.ts`)**
  - Định nghĩa `DiscoveryGraph`, viết `clusterLouvain` deterministic, `buildDiscoveryGraphFromGraph` (code + Markdown sections/links), `normalizeGraphifyJson` (Graphify `graph.json` v1), tích hợp `buildIndex` + `--graph-json` + kiểm che secret.
- [x] **Task 2: SQLite Schema & Ingestion (`src/fast-search-db.ts`, `src/ingest-fast-search.ts`, `src/db.ts`, `src/ingest-rows.ts`, `src/ingest.ts`, `src/submissions.ts`, `src/api.ts`)**
  - Tạo bảng `fs_community`, `fs_node`, `fs_edge`, `fs_meta`, `fs_node_fts`, `fs_node_trigram`; tích hợp `ingestCodeIndex`, `deleteSubmission`, và route `POST /api/submit-discovery`.
- [x] **Task 3: Query Engine & MCP Surface (`src/queries/fast-search.ts`, `src/mcp.ts`, `src/hub-tool.ts`, `docs/data-format.md`)**
  - Viết `fastSearch`, đăng ký `fast_search` top-level `readTool` (`FAST_SEARCH_BYTES = 6144`, `depth = 1`), cập nhật `hub_submit` `kind: "discovery-graph"`, `INSTRUCTIONS` (< 1.280 byte, 11 dòng), mô tả tool.
- [x] **Task 4: Tests & Verification (`tests/engine-discovery.test.ts`, `tests/server-fast-search-ingest.test.ts`, `tests/server-fast-search.test.ts`, cập nhật count tool)**
  - Viết test đơn vị + tích hợp, cập nhật count 14→15 / 23→24 trong test cũ, chạy `tsc --noEmit` và `bun test`, thực hiện review 3 lượt và ghi `review.md`.
