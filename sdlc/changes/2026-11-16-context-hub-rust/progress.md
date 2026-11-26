---
change: 2026-11-16-context-hub-rust
title: Context Hub bản Rust — phần core và plugin cho agent
owner: Hai
stage: dropped
next: —
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-16 }
  spec: { by: Hai, at: 2026-11-16 }
  plan: { by: Hai, at: 2026-11-16, method: native }
links: {}
---
## Log

### 2026-11-16 — Hai + Claude
Đọc bộ đặc tả `context-hub-spec-rust-v1.1/` (README, 01, 02, 10). Hai chốt: bản Rust thay bản Bun, bỏ change `2026-11-16-agent-memory-hub`; làm phần core trước, chạy bằng plugin cho agent, dashboard làm sau. Viết intent.md bản draft, chưa duyệt. Chưa viết code, chưa commit. Chưa xong: Hai xác nhận giả định "phần core" = phase 0–4; change cũ chưa chuyển `dropped` (làm cùng commit duyệt intent). Rủi ro: phạm vi lớn (ước 4–7 tuần theo tài liệu 10), có thể cần tách tiếp ở bước spec.

### 2026-11-16 — Hai + Claude (intent accepted)
Hai duyệt intent với phạm vi phase 0–4 (foundation, core context, retrieval FTS + pgvector, MCP + skills + plugin Claude Code, proposal/approval); dashboard, ingestion file, hardening để sau. Chuyển change `2026-11-16-agent-memory-hub` sang `dropped`. Tiếp theo: spec. Rủi ro: phạm vi lớn, spec cần cân nhắc tách tiếp.

### 2026-11-16 — Hai + Claude (spec)
Hai chọn bỏ qua phỏng vấn spec. Đọc hết TL01–TL10; `context-hub-spec-v1.md` là bản v1.0 cũ (NestJS + Prisma), lấy v1.1 làm chuẩn. Viết spec.md bản draft: R1–R48, 5 mốc M0–M4, các chỗ bộ đặc tả để ngỏ ghi nhãn "Claude quyết" (gộp crate, user/membership + token bearer, lệnh admin, MCP qua HTTP, luồng proposal, chunk ghi trong transaction commit, RLS tắt). Đang chạy builder check. Chưa commit spec, chưa viết code. Chờ Hai: chốt embedding provider/model (chặn migration đầu), bật Docker cho integration test. Rủi ro: phạm vi lớn; giả định về rmcp HTTP + bearer chưa kiểm chứng.

### 2026-11-16 — Hai + Claude (spec accepted)
Builder check một vòng: 3 câu hỏi. Hai câu Claude tự quyết và ghi vào spec (trường proposal được sửa + version hoá title/attributes; phạm vi ghi và phạm vi duyệt). Một câu của Hai: embedding provider/model — Hai hỏi lại bge-m3 có nhẹ không, chưa chốt; plan tạm lấy 1024 chiều. Hai duyệt spec. Commit spec cùng thư mục `context-hub-spec-rust-v1.1/`. Tiếp theo: plan. Rủi ro: Docker đang tắt; rmcp HTTP + bearer chưa kiểm chứng.

### 2026-11-16 — Hai + Claude (spec amended)
Hai gửi điều chỉnh thiết kế: retrieval FTS-first, embedding tuỳ chọn (Ollama `bge-m3` 1024 chiều khi bật). Sửa spec.md: R31–R35, R38, R45 và thêm R34a–R34d; schema lõi bỏ pgvector, thêm `migrations-embedding/` với `embedding_profiles` + `context_chunk_embeddings`; năm thành phần retrieval; cấu hình `EMBEDDING_ENABLED`; lệnh admin `embedding install|profile add|reindex`. Flagged concern 1 đóng. Claude quyết: index HNSW theo từng profile bằng index biểu thức + điều kiện (cần kiểm trên tài liệu pgvector). Tiếp theo: viết plan.md.

### 2026-11-16 — Hai + Claude (plan)
Viết plan.md bản nháp: 19 task theo 5 mốc (M0: 1–5, M1: 6–7, M2: 8–10, M3: 11–16, M4: 17–19), có bảng Proof cho R1–R48 và R34a–d. Tự rà 5 mục; sửa: hàm ghi trong transaction chuyển thành hàm của infra-postgres (application không phụ thuộc SQLx), thêm test application với port giả. Chưa commit plan, chưa viết code. Chờ Hai: duyệt plan + chọn Subagent-driven hay Native; bật Docker trước Task 2. Rủi ro: rmcp HTTP + bearer (kiểm ở Task 17 Step 1); index HNSW theo profile (kiểm ở Task 13 Step 1).

### 2026-11-16 — Hai + Claude (plan accepted)
Hai trả lời "native em nhé" cho câu hỏi duyệt plan + chọn cách thực thi; Claude hiểu đó là duyệt plan và chọn Native. Tiếp theo: worktree rồi run từ Task 1.

### 2026-11-26 — Hai + Claude (ghi nhận từ change rename-context-hub)
- Phiên này không làm task nào của change này. Change 2026-11-26-rename-context-hub (đã xong, push `dd89ddd`) đổi tên plugin `medviet-context-hub` thành `context-hub` (0.6.0, tool `mcp__plugin_context-hub_context-hub__*`) và sửa `init` theo CLAUDE_CONFIG_DIR.
- Ảnh hưởng: khi viết lại bằng Rust, dùng tên plugin và tiền tố tool mới.
- Giữ nguyên `next` và checkbox của plan.

### 2026-11-26 — Hai + Claude (dropped)
Hai bỏ change này. Thay bằng 2026-11-26-context-hub-rust-port: viết lại Context Hub hiện tại bằng Rust (SQLite, giữ contract) thay cho sản phẩm mới theo spec v1.1. Chưa có code nào của change này.
