# 02 — Architecture

## 1. Logical architecture

```mermaid
flowchart TB
  A[Agent runtimes] -->|MCP| M[MCP Server - rmcp]
  A2[Applications / Admin UI] -->|HTTPS REST| API[Axum API]
  M --> APP[Application Services]
  API --> APP
  APP --> DOM[Domain Layer]
  APP --> REPO[Ports / Repository Traits]
  REPO --> DB[(PostgreSQL + pgvector)]
  APP --> OBJ[(S3 / MinIO)]
  APP --> Q[Outbox / Queue]
  Q --> W[Worker - Tokio]
  W --> PARSE[Parser / Extractor]
  W --> EMB[Embedding Provider]
  W --> DB
  W --> OBJ
  WEB[Next.js Admin] -->|HTTPS REST| API
```

## 2. Rust workspace

Đề xuất monorepo:

```text
context-hub/
├── Cargo.toml
├── Cargo.lock
├── apps/
│   ├── api/
│   ├── mcp-server/
│   └── worker/
├── crates/
│   ├── domain/
│   ├── application/
│   ├── ports/
│   ├── infrastructure-postgres/
│   ├── infrastructure-object-store/
│   ├── infrastructure-queue/
│   ├── identity/
│   ├── authorization/
│   ├── context/
│   ├── knowledge/
│   ├── memory/
│   ├── decisions/
│   ├── relationships/
│   ├── retrieval/
│   ├── context-builder/
│   ├── proposals/
│   ├── ingestion/
│   └── observability/
├── migrations/
├── skills/
├── deploy/
└── docs/
```

### Responsibility boundaries
- `domain`: entities, value objects, domain errors, invariants; không phụ thuộc Axum/SQLx.
- `application`: use cases và orchestration; phụ thuộc domain + ports.
- `ports`: traits cho repository, embedding, object storage, queue, clock, ID generation.
- `infrastructure-*`: triển khai ports bằng SQLx, Redis, S3.
- `apps/api`: HTTP routing, auth middleware, DTO mapping.
- `apps/mcp-server`: MCP tool schemas và mapping sang application use cases.
- `apps/worker`: job consumers và pipeline execution.

## 3. Dependency rule

```text
apps -> application -> domain
             |
             v
           ports
             ^
             |
      infrastructure
```

Domain không import Axum, SQLx, Redis, S3 SDK hay `rmcp`. MCP và REST gọi cùng application service, tránh business logic bị nhân đôi.

## 4. Deployment topology

MVP có thể deploy dạng modular monolith gồm ba process:
- API process.
- MCP process.
- Worker process.

Chúng dùng chung Rust crates và PostgreSQL. Không tách microservice theo từng domain ngay từ đầu. Chỉ tách parser/embedding service khi workload, runtime hoặc dependency ecosystem thực sự yêu cầu.

## 5. Core request flow

1. Authenticate request thành `ActorContext`.
2. Resolve organization/workspace/project membership.
3. Authorize action bằng RBAC + ABAC policy.
4. Validate command/query.
5. Execute application use case.
6. Repository áp dụng tenant filters.
7. Persist transaction + audit/outbox khi cần.
8. Return DTO; không expose internal DB model.

## 6. Rust technology choices

| Concern | Choice | Notes |
|---|---|---|
| Async runtime | Tokio | Runtime cho API, MCP, workers |
| HTTP | Axum | Router, middleware, extractors |
| DB | SQLx | Async SQL, migrations, compile-time query checking |
| MCP | `rmcp` | Dùng official Rust SDK; pin version |
| Serialization | Serde | DTO và MCP payload |
| Validation | validator + domain validation | Domain invariant không chỉ dựa DTO |
| OpenAPI | utoipa | Generate spec từ HTTP layer |
| Logging | tracing | Structured spans |
| Metrics | Prometheus exporter | Request/job metrics |
| Object storage | S3-compatible client | MinIO/S3 |

## 7. Background jobs

Khuyến nghị POC bắt đầu với PostgreSQL outbox + worker polling để giảm số thành phần vận hành:
- API ghi domain changes và outbox event trong cùng transaction.
- Worker claim event bằng `FOR UPDATE SKIP LOCKED`.
- Job có retry count, next_attempt_at, lease/lock expiry và dead-letter state.
- Handler idempotent theo event ID.

Khi throughput hoặc latency yêu cầu, chuyển sang Redis Streams/NATS mà không thay application contract.

## 8. Failure boundaries

- DB transaction là ranh giới commit dữ liệu chuẩn.
- Object storage upload trước, DB record sau; có cleanup job cho orphan objects.
- Embedding provider lỗi không được làm mất raw source; job retry.
- MCP disconnect không được hủy mutation đã commit.
- Worker retry không được tạo version trùng.
