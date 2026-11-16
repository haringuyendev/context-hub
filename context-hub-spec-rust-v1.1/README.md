# Context Hub — Technical Specification v1.1 (Rust-first)

**Trạng thái:** Draft for implementation  
**Ngày:** 2026-11-16  
**Ngôn ngữ:** Tiếng Việt  
**Kiến trúc:** Framework-independent Shared Context Infrastructure  
**Backend:** Rust  
**Database:** PostgreSQL + pgvector

## 1. Mục tiêu

Context Hub là hạ tầng ngữ cảnh dùng chung cho nhiều AI Agent. Agent không cần tự duy trì một kho long-term memory riêng; thay vào đó, chúng truy xuất context có nguồn gốc, phiên bản, phân quyền và trạng thái phê duyệt từ Context Hub.

Context Hub quản lý:
- **Knowledge:** tài liệu, quy trình, hướng dẫn, kiến thức kỹ thuật/nghiệp vụ.
- **Memory:** thông tin đã được xác nhận về dự án, tiến trình, sở thích làm việc và các sự kiện có ích lâu dài.
- **Decisions:** quyết định, lý do, người phê duyệt, phạm vi và trạng thái hiệu lực.
- **Entities / Facts:** các đối tượng và sự kiện có cấu trúc.
- **Relationships:** quan hệ giữa tài liệu, quyết định, entity, fact, dự án và context khác.

## 2. Nguyên tắc kiến trúc

1. Framework-independent: không phụ thuộc runtime hoặc framework Agent.
2. API-first: REST API là application contract; MCP là adapter.
3. Rust-first: domain/application logic nằm trong Rust workspace.
4. Human-governed: Agent không tự ghi đè context chính thức.
5. Provenance-first: mọi context cần truy ngược nguồn, thời điểm và phiên bản.
6. Tenant isolation: dữ liệu được cô lập theo Organization / Workspace / Project.
7. Secure-by-default: quyền được kiểm tra ở server cho mọi lần đọc/ghi.
8. Replaceable providers: embedding, LLM, object storage, parser và reranker có thể thay thế.

## 3. Stack đề xuất

| Layer | Công nghệ |
|---|---|
| Language / async | Rust stable, Tokio |
| HTTP | Axum |
| Database | PostgreSQL, pgvector |
| DB access | SQLx, SQL migrations |
| MCP | Rust MCP SDK `rmcp` |
| Validation | Serde + validator / domain validation |
| API schema | utoipa + OpenAPI |
| Queue | Redis Streams hoặc PostgreSQL outbox + worker; chọn một cho POC |
| Object storage | S3-compatible API, MinIO |
| Cache | Redis (optional) |
| Observability | tracing, OpenTelemetry, Prometheus metrics |
| Frontend | Next.js |
| Agent instructions | Markdown Skills trong Git |

Không dùng Prisma trong backend Rust. SQLx compile-time checked queries có thể được áp dụng cho query tĩnh; query động cần bind parameters và test integration.

## 4. Thành phần chính

- `api`: Axum REST API.
- `mcp-server`: MCP adapter sử dụng `rmcp`, gọi application services.
- `worker`: ingestion, parsing, chunking, embedding, indexing và maintenance jobs.
- `web`: Next.js dashboard quản trị.
- `postgres`: canonical data, full-text search, vector search.
- `redis`: queue/cache nếu được bật.
- `minio`: raw files và derived artifacts.

## 5. Phạm vi MVP

MVP cần có:
- Organization / Workspace / Project và membership.
- Agent identity, API key/service token, scopes.
- Context item + immutable versions.
- Source registry và file ingestion.
- Hybrid retrieval (PostgreSQL FTS + pgvector + metadata filters).
- Context bundle với token budget.
- Proposal / review / approval / commit.
- Audit log.
- REST API và MCP tools cơ bản.
- Skills mẫu cho discovery, verification và context proposal.

Chưa đưa vào MVP:
- Knowledge graph engine chuyên biệt.
- Multi-hop reasoning phức tạp.
- Tự động approve proposal.
- Fine-tuning hoặc huấn luyện model riêng.
- Patient-level / dữ liệu nhạy cảm thực tế nếu chưa có DPIA, policy và kiểm soát bảo mật phù hợp.

## 6. Tài liệu trong bộ đặc tả

1. `01-product-requirements.md` — yêu cầu sản phẩm.
2. `02-architecture.md` — kiến trúc Rust workspace và luồng dữ liệu.
3. `03-domain-data-model.md` — domain model và state machine.
4. `04-database-sqlx.md` — PostgreSQL schema, SQLx và migrations.
5. `05-api-contracts.md` — REST API contracts.
6. `06-mcp-and-skills.md` — MCP tools và Skills.
7. `07-security-governance.md` — security, authorization, approval.
8. `08-ingestion-retrieval.md` — ingestion và retrieval.
9. `09-deployment-operations.md` — Docker, cấu hình, vận hành.
10. `10-roadmap-acceptance.md` — roadmap và tiêu chí nghiệm thu.

## 7. Quyết định cần chốt trước production

- Identity provider và cách phát hành/rotate agent credentials.
- Redis Streams hay PostgreSQL outbox polling cho background jobs.
- Embedding provider/model và dimension cố định cho từng embedding space.
- Quy tắc retention, classification và data residency.
- Parser service có cần tách riêng (ví dụ Python) hay dùng parser Rust/provider ngoài.
- Cơ chế SSO, MFA và approval delegation cho dashboard.
