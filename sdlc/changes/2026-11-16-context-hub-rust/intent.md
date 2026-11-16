# Intent: Context Hub bản Rust — phần core và plugin cho agent
Author: Hai (owner). Status: accepted (Hai, 2026-11-16). Source: idea (bộ đặc tả `context-hub-spec-rust-v1.1/`).

## Problem
Mỗi agent hiện phải tự giữ một kho long-term memory riêng. Agent mới vào dự án không dùng được tri thức đã có, và không có nơi nào giữ context kèm nguồn gốc, phiên bản, phân quyền và trạng thái phê duyệt. (Theo README và `01-product-requirements.md` của bộ đặc tả; chưa có số đo.)

Context Hub đang có trong repo (Bun + SQLite, index repo C#) không đáp ứng mô hình này: không có Organization / Workspace / Project, không có version bất biến cho context, không có luồng agent đề xuất và người duyệt, không có tìm kiếm semantic.

## Proposed outcome
Có một Context Hub mới viết bằng Rust theo bộ đặc tả v1.1, thay cho bản Bun, và agent dùng được nó qua plugin trước khi có giao diện quản trị:
1. Agent được cấp quyền tìm và đọc được context (knowledge, memory, decision, entity, fact) của project, kèm nguồn gốc và phiên bản, mà không cần lịch sử chat trước đó.
2. Agent lấy được context bundle gọn theo task, trong giới hạn token.
3. Agent chỉ đề xuất tạo mới hoặc cập nhật context; chỉ đề xuất được người duyệt mới thành phiên bản chính thức.
4. Agent thuộc project này không đọc được dữ liệu project khác khi không có quyền.
5. Mọi hành động đọc/ghi quan trọng có audit log.
6. Agent kết nối qua plugin (MCP + skills), không cần dashboard.

Phạm vi change này, theo lời anh Hai: "làm phần core trước, chạy bằng plugins cho agents trước, phần UI dashboard sẽ làm sau".

"Phần core" là (anh Hai xác nhận 2026-11-16):
- Gồm phase 0–4 trong `10-roadmap-acceptance.md`: foundation, core context (tenancy, item/version, source registry, audit), retrieval, MCP và skills, proposal / review / approval / commit.
- Vì chưa có dashboard, người duyệt approve/reject qua REST API hoặc lệnh admin.
- Để sau, thành change riêng: dashboard Next.js, ingestion file (upload, parser, MinIO, worker chunk/index), hardening (load test, backup/restore, OpenTelemetry).
- Plugin chạy trước cho Claude Code; agent khác để sau.

## Affected users and systems
- Anh Hai: owner, người duyệt đề xuất, người vận hành.
- Agent: đọc context theo quyền, tạo đề xuất. Kịch bản POC của tài liệu 10 dùng hai agent (Developer Agent, Tester Agent) trên một dự án phần mềm.
- Repo `context_hub`: thêm Rust workspace (Giả định của Claude: đặt trong thư mục `hub/` đang trống). Code Bun (`src/`, `engine/`, `plugin/`, `desktop/`) giữ nguyên để tham khảo cho tới khi bản Rust đủ dùng.
- Change `2026-11-16-agent-memory-hub`: anh Hai quyết định bỏ (0/76 task, chưa có dòng code nào); chuyển sang `dropped` khi intent này được duyệt.
- Hạ tầng mới trên máy dev: PostgreSQL + pgvector (chạy bằng Docker; máy có `cargo` 1.94.1 và `docker`, chưa có `psql`).

## Constraints
- Công nghệ theo bộ đặc tả: Rust stable, Tokio, Axum, SQLx + SQL migrations, PostgreSQL + pgvector, `rmcp` cho MCP. Không dùng Prisma.
- REST API là contract chính; MCP là adapter gọi cùng application service, không nhân đôi business logic.
- Domain không phụ thuộc Axum, SQLx hay `rmcp`.
- Mọi truy vấn giới hạn tenant ở server; không tin tenant ID do agent tự khai.
- Agent không tự ghi đè context chính thức; người đề xuất mặc định không tự duyệt được; commit atomic và idempotent.
- Version bất biến; audit log chỉ ghi thêm.
- Không lưu credentials hay secrets dạng plaintext; token chỉ lưu dạng hash.
- Không dùng làm hồ sơ bệnh án hay kho dữ liệu bệnh nhân trong MVP.
- Embedding, LLM, object storage, parser thay thế được qua ports.
- Background job của POC: PostgreSQL outbox + worker polling (khuyến nghị của tài liệu 02), chưa dùng Redis.
- Chưa có deadline.

## Open questions
- Embedding provider và model nào, dimension bao nhiêu? Bản đầu chạy local hay gọi dịch vụ ngoài?
- Agent xác thực bằng gì ở bản đầu: API key / service token do lệnh admin cấp là đủ, hay cần identity provider?
- Người duyệt thao tác qua đâu khi chưa có dashboard: REST, lệnh admin, hay tool MCP dành riêng cho reviewer?
- Phần index repo C# và dữ liệu SQLite của bản Bun có cần chuyển sang bản Rust không, và khi nào?
- Plugin mới thay `plugin/` hiện có hay nằm cạnh nó?
- AGENTS.md đang mô tả bản Bun (lệnh build/test, quy ước "không tích hợp hệ thống ngoài"); cập nhật ở change này hay khi bản Rust thay hẳn?
