# 09 — Deployment & Operations

## 1. Deployment units

- `api`: Axum REST API.
- `mcp`: MCP server using `rmcp`.
- `worker`: ingestion/indexing/background jobs.
- `web`: Next.js admin.
- `postgres`: PostgreSQL + pgvector.
- `minio`: S3-compatible object store.
- `redis`: optional cache/queue; not mandatory for initial outbox worker.

## 2. Docker Compose baseline

Compose is a development/POC baseline. Pin tested image versions and use secrets outside source control.

```yaml
services:
  postgres:
    image: pgvector/pgvector:pg16
    environment:
      POSTGRES_DB: context_hub
      POSTGRES_USER: context_hub
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD}
    volumes:
      - postgres_data:/var/lib/postgresql/data
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U context_hub -d context_hub"]
      interval: 10s
      timeout: 5s
      retries: 10

  minio:
    image: minio/minio:RELEASE.2025-04-22T22-12-26Z
    command: server /data --console-address ":9001"
    environment:
      MINIO_ROOT_USER: ${MINIO_ROOT_USER}
      MINIO_ROOT_PASSWORD: ${MINIO_ROOT_PASSWORD}
    volumes:
      - minio_data:/data

  api:
    build:
      context: .
      dockerfile: deploy/api.Dockerfile
    environment:
      DATABASE_URL: ${DATABASE_URL}
      S3_ENDPOINT: http://minio:9000
      S3_ACCESS_KEY: ${MINIO_ROOT_USER}
      S3_SECRET_KEY: ${MINIO_ROOT_PASSWORD}
    depends_on:
      postgres:
        condition: service_healthy
      minio:
        condition: service_started

  mcp:
    build:
      context: .
      dockerfile: deploy/mcp.Dockerfile
    environment:
      DATABASE_URL: ${DATABASE_URL}
    depends_on:
      postgres:
        condition: service_healthy

  worker:
    build:
      context: .
      dockerfile: deploy/worker.Dockerfile
    environment:
      DATABASE_URL: ${DATABASE_URL}
      S3_ENDPOINT: http://minio:9000
    depends_on:
      postgres:
        condition: service_healthy

volumes:
  postgres_data:
  minio_data:
```

Before production, verify image tag availability, licensing, security updates and compatibility. Configure MinIO bucket/user policies separately; do not expose root credentials to application processes in production.

## 3. Environment variables

```dotenv
APP_ENV=development
HTTP_HOST=0.0.0.0
HTTP_PORT=8080
DATABASE_URL=postgres://context_hub:***@postgres:5432/context_hub
DATABASE_MAX_CONNECTIONS=20
MCP_TRANSPORT=stdio
S3_ENDPOINT=http://minio:9000
S3_BUCKET=context-hub
S3_ACCESS_KEY=***
S3_SECRET_KEY=***
EMBEDDING_PROVIDER=openai-compatible
EMBEDDING_MODEL=your-model
EMBEDDING_DIMENSION=1536
LOG_LEVEL=info
```

Secrets phải inject qua secret manager hoặc runtime environment. Không commit `.env`.

## 4. Health endpoints

- `GET /health/live`: process sống.
- `GET /health/ready`: dependency readiness.
- `GET /metrics`: Prometheus metrics, chỉ expose nội bộ.

Readiness không nên fail chỉ vì embedding provider tạm unavailable nếu API read vẫn hoạt động.

## 5. Observability

Metrics:
- HTTP request count/latency/error.
- MCP tool call count/latency/error.
- DB pool saturation/query latency.
- Outbox backlog/oldest event age.
- Ingestion job success/failure/retry.
- Embedding latency/error.
- Retrieval latency and result count.

Tracing:
- propagate `trace_id` / `request_id` REST → application → DB/worker.
- redact PII, tokens and sensitive context content.

## 6. Backup and recovery

- PostgreSQL automated backups + WAL/PITR nếu cần.
- MinIO bucket versioning/replication tùy RPO/RTO.
- Test restore định kỳ.
- Document recovery order: DB metadata, object store, queue/outbox replay, reindex.
- Define RPO/RTO trước production.

## 7. Scaling

Scale API, MCP and worker independently. Retrieval performance thường phụ thuộc DB/index/model latency hơn là ngôn ngữ backend; benchmark trước khi tăng replica hoặc chuyển queue.
