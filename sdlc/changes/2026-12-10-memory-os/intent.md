# Intent: Memory OS thay cho Context Hub
Author: Hai (owner). Status: accepted (Hai, 2026-12-10). Source: idea (đặc tả `MEMORY_OS_SPEC.md` v1.0 của Hai, bản chép ở `source-MEMORY_OS_SPEC.md`; sửa theo đề xuất v1.1 embedding-free cùng ngày 2026-12-10, tóm tắt ở `source-v1.1-embedding-free.md`).

## Problem
Hai muốn "triển khai lại context_hub" theo hướng Memory OS: một dịch vụ giữ tri thức bền vững cho nhiều AI agent, để có thể thay agent mà không mất kiến thức (§1 đặc tả). Theo v1.1, Hai muốn agent "biết cách tìm, đọc, liên kết và hiểu kiến thức, thay vì chỉ biết tìm những vector giống nhau", và hệ thống không phụ thuộc embedding.

*Giả định (agent suy ra, Hai chưa nói):* hub hiện tại không đáp ứng được hướng này. Bộ nhớ của nó gắn với repo và project. Phân quyền chỉ có 3 vai ba/dev/admin. Không có cách nào cấp cho một agent quyền đọc hay ghi riêng một vùng nhớ. Hub chưa có quan hệ giữa các mục tri thức, chưa có thực thể, chưa có cây namespace để agent duyệt dần. Thao tác quên chỉ đổi trạng thái, không xóa dữ liệu. Chưa có số đo cho các vấn đề này.

## Proposed outcome
Một sản phẩm Memory OS chạy được trên máy của Hai, đạt các điều kiện nghiệm thu bắt buộc ở §13 của đặc tả:
1. Agent A ghi một memory. Agent B có quyền đọc được memory đó sau khi khởi động lại. Agent C không có quyền thì không đọc được qua bất kỳ giao diện nào.
2. Hai agent khác framework dùng chung memory theo quyền được cấp, qua MCP và HTTP.
3. Hai bên cùng sửa một revision thì đúng một bên thành công. Gửi lại cùng idempotency key không tạo bản ghi mới.
4. Hệ thống bị crash giữa chừng không mất memory đã commit và không trả revision cũ.
5. Memory đã xóa thì không quay lại: worker không tạo lại nó, và restore từ backup vẫn áp dụng danh sách đã xóa.
6. Prompt injection nằm trong memory không thay đổi được quyền và không kích hoạt hành động tự động.
7. Restore từ backup khôi phục đủ revision và grant.
8. Chạy được hoàn toàn không cần embedding, vector DB hay API ngoài. Agent tìm được kiến thức bằng từ khóa (có và không dấu tiếng Việt), bằng alias và thực thể, bằng quan hệ, và bằng cách duyệt cây namespace từ summary xuống chi tiết.

Mốc M1–M4 của §13 là MVP, với M2 đổi từ "sqlite-vec, hybrid" sang "FTS5, graph, namespace phân cấp, ghép context". M5 (librarian, dreaming, event bus) là phần mở rộng sau. Vector chỉ là plugin tùy chọn sau này, không nằm trong MVP.

## Affected users and systems
- Hai: người dùng duy nhất lúc đầu (dự án cá nhân, xem change `2026-11-26-context-hub-rust-port`).
- Agent: Claude Code chạy trước; thiết kế không khóa vào một agent (MCP và HTTP).
- Repo mới và DB mới (Hai chốt ngày 2026-12-10). Repo `context_hub` và dữ liệu hub hiện có không bị sửa.

## Current system
Đã kiểm tra trong repo `context_hub` (Rust, `hub/crates/store`):
- **Đã có, gần với đặc tả:**
  - `knowledge`: mỗi phiên bản là một dòng, trạng thái active/superseded/retired/rejected, nằm trong `schema.rs` và `knowledge.rs`.
  - `candidate`: chờ duyệt rồi được nhận hoặc bỏ, gần với proposal (`candidates.rs`).
  - Ghi chú phiên `work_notes` và nhật ký phiên `session_record`, gần với episode.
  - FTS5 với `unicode61 remove_diacritics 2`.
  - Token chỉ lưu SHA-256 (`auth.rs`).
  - Backup bằng tar.gz (`backup.rs`).
  - Che secret khi ghi (`ctxhub_core::secrets`).
  - Server MCP Streamable HTTP và cầu nối stdio (`crates/server`, `crates/plugin/bridge.rs`).
- **Có một phần:**
  - Phân quyền theo 3 vai cố định ba/dev/admin (`auth.rs`), chưa phải capability theo từng namespace.
  - Phạm vi chỉ có project và repo.
- **Chưa có:** tenant, namespace phân cấp có summary, grant, bảng sources, entities và relations, outbox/events/subscription, idempotency, audit_log, xóa vật lý kèm danh sách đã xóa, backup qua SQLite Online Backup API.
- Hub cũ đã có đồ thị `node`/`edge` và recursive traversal cho code (`queries/graph_impact.rs`), có thể tham khảo cách làm graph trong SQLite.
- **Lần trước từng có hướng tương tự:** change `2026-11-16-agent-memory-hub` (TS) bị dừng khi có bộ tài liệu Rust v1.1, rồi chuyển `dropped`.

## Constraints
- Viết bằng Rust, một binary (Hai chốt ngày 2026-12-10). Phần Python ở §2 của v1.0 và §9 của v1.1 không áp dụng.
- Không phụ thuộc embedding: không sqlite-vec, không embedding API, không model local bắt buộc (v1.1). Giữ chỗ cắm `RetrievalProvider` cho vector tùy chọn sau này.
- SQLite-native, local-first, MCP-first, không khóa vào model nào.
- Đặt trong repo mới, dùng DB mới. Không chuyển dữ liệu từ hub cũ. *Giả định: không cần import knowledge hay notes cũ.*
- SQLite là nguồn sự thật. Chỉ một service được mở DB. Không gọi LLM trong transaction.
- Bảo mật và riêng tư theo §8: mặc định từ chối, token chỉ lưu hash, không log nội dung, nội dung memory là dữ liệu chứ không phải lệnh.
- Mặc định theo §14 *(giả định, lấy từ đề xuất của chính đặc tả)*:
  - Một host, một tenant, nhưng schema đã có tenant.
  - Grant phải cấp rõ ràng.
  - Ghi vào global phải qua proposal.
  - Không bật Dreaming tự động cho tới khi có eval.
- Tiếng Việt có dấu phải tìm đúng (§7). Agentic retrieval phải có giới hạn số bước.

## Open questions
- Tên repo mới và nơi đặt? *(Giả định: thư mục mới cạnh `context_hub` trong `~/Workspace`, có harness SDLC riêng. Spec và plan sẽ chuyển sang repo đó.)*
- LLM nằm ở đâu: agent gọi tool tự lập kế hoạch tìm và tự sinh title/keywords/aliases/entities khi ghi, hay server tự gọi một LLM? *(Giả định: agent làm, server không gọi LLM trong MVP, để giữ local-first và không phụ thuộc model. LLM phía server chỉ xuất hiện ở M5 cho librarian/dreaming.)*
- Đo chất lượng tìm kiếm thế nào khi không có vector: bộ câu hỏi có ground truth, ngưỡng Recall@10 (v1.0 đề xuất ≥ 0,85)?
- Chính sách retention, thời hạn purge, RPO/RTO (đặc tả đề xuất 24h/1h, chưa xác nhận).
- Agent thứ hai dùng cho nghiệm thu "hai agent khác framework" là agent nào (Codex? Antigravity?)
- Hub `context_hub` cũ và các change đang mở của nó (`hub-find-ranking`, `hub-skill-store`, `audit-bugfixes`, `ingest-full-scans` chưa merge) xử lý thế nào: làm tiếp song song, đóng băng, hay `dropped`?
- Đặc tả ghi phải kiểm tra mức tương thích với MCP client trước khi khóa thiết kế. Việc này để giai đoạn spec làm.
- v1.0 và v1.1 khác nhau về danh sách tool MCP (8 so với 14). Giai đoạn spec sẽ chốt danh sách tool.
