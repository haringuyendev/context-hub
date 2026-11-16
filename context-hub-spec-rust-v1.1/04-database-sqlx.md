# 04 — Database & SQLx Specification

## 1. Conventions

- PostgreSQL 16+ (hoặc phiên bản được kiểm chứng khi triển khai).
- UUID primary keys; `timestamptz` UTC.
- `jsonb` cho metadata/payload linh hoạt; không dùng JSON thay cho cột quan hệ cốt lõi.
- Foreign keys, unique constraints và check constraints.
- SQL migrations được version control trong `/migrations`.
- SQLx dùng bind parameters; không nối chuỗi input vào SQL.
- Bật RLS như lớp phòng thủ bổ sung nếu phù hợp, nhưng vẫn enforce tenant trong application/repository.

## 2. Extensions

```sql
CREATE EXTENSION IF NOT EXISTS pgcrypto;
CREATE EXTENSION IF NOT EXISTS vector;
```

## 3. Core schema (baseline)

```sql
CREATE TABLE organizations (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  name text NOT NULL,
  slug text NOT NULL UNIQUE,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE workspaces (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  organization_id uuid NOT NULL REFERENCES organizations(id),
  name text NOT NULL,
  slug text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (organization_id, slug)
);

CREATE TABLE projects (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  name text NOT NULL,
  slug text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (workspace_id, slug)
);

CREATE TABLE agents (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  name text NOT NULL,
  description text,
  status text NOT NULL DEFAULT 'active'
    CHECK (status IN ('active','disabled','revoked')),
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE agent_credentials (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  agent_id uuid NOT NULL REFERENCES agents(id),
  secret_hash text NOT NULL,
  scopes text[] NOT NULL DEFAULT '{}',
  expires_at timestamptz,
  revoked_at timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE context_sources (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  project_id uuid REFERENCES projects(id),
  source_type text NOT NULL
    CHECK (source_type IN ('file','url','manual','connector')),
  title text NOT NULL,
  uri text,
  object_key text,
  checksum text,
  ingestion_status text NOT NULL DEFAULT 'pending',
  metadata jsonb NOT NULL DEFAULT '{}',
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE context_items (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  project_id uuid REFERENCES projects(id),
  context_type text NOT NULL
    CHECK (context_type IN ('knowledge','memory','decision','entity','fact')),
  title text NOT NULL,
  status text NOT NULL DEFAULT 'draft'
    CHECK (status IN ('draft','active','superseded','archived')),
  classification text NOT NULL DEFAULT 'internal',
  confidence real,
  effective_at timestamptz,
  expires_at timestamptz,
  current_version_id uuid,
  metadata jsonb NOT NULL DEFAULT '{}',
  created_by uuid,
  updated_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE context_versions (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  context_item_id uuid NOT NULL REFERENCES context_items(id),
  version_number integer NOT NULL CHECK (version_number > 0),
  content text NOT NULL,
  structured_data jsonb NOT NULL DEFAULT '{}',
  change_summary text,
  source_id uuid REFERENCES context_sources(id),
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (context_item_id, version_number),
  UNIQUE (context_item_id, id)
);

ALTER TABLE context_items
  ADD CONSTRAINT fk_context_current_version
  FOREIGN KEY (id, current_version_id)
  REFERENCES context_versions(context_item_id, id)
  DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE context_chunks (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  context_version_id uuid NOT NULL REFERENCES context_versions(id),
  ordinal integer NOT NULL,
  content text NOT NULL,
  token_count integer,
  locator jsonb NOT NULL DEFAULT '{}',
  search_vector tsvector GENERATED ALWAYS AS
    (to_tsvector('simple', coalesce(content, ''))) STORED,
  embedding vector(1536),
  embedding_profile text,
  created_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (context_version_id, ordinal)
);

CREATE TABLE context_relations (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  source_context_id uuid NOT NULL REFERENCES context_items(id),
  target_context_id uuid NOT NULL REFERENCES context_items(id),
  relation_type text NOT NULL,
  metadata jsonb NOT NULL DEFAULT '{}',
  created_by uuid,
  created_at timestamptz NOT NULL DEFAULT now(),
  CHECK (source_context_id <> target_context_id),
  UNIQUE (source_context_id, target_context_id, relation_type)
);

CREATE TABLE context_proposals (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  workspace_id uuid NOT NULL REFERENCES workspaces(id),
  proposer_agent_id uuid REFERENCES agents(id),
  proposer_user_id uuid,
  operation text NOT NULL
    CHECK (operation IN ('create','update','archive','supersede','add_relation')),
  target_context_id uuid REFERENCES context_items(id),
  base_version_id uuid REFERENCES context_versions(id),
  proposed_payload jsonb NOT NULL,
  status text NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending','in_review','changes_requested','approved',
                      'rejected','withdrawn','committed','failed')),
  idempotency_key text,
  reviewer_id uuid,
  review_note text,
  committed_version_id uuid REFERENCES context_versions(id),
  created_at timestamptz NOT NULL DEFAULT now(),
  updated_at timestamptz NOT NULL DEFAULT now(),
  UNIQUE (workspace_id, idempotency_key)
);

CREATE TABLE audit_events (
  id bigserial PRIMARY KEY,
  workspace_id uuid,
  actor_type text NOT NULL,
  actor_id text NOT NULL,
  action text NOT NULL,
  resource_type text NOT NULL,
  resource_id text,
  outcome text NOT NULL,
  request_id text,
  details jsonb NOT NULL DEFAULT '{}',
  created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE outbox_events (
  id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  aggregate_type text NOT NULL,
  aggregate_id uuid NOT NULL,
  event_type text NOT NULL,
  payload jsonb NOT NULL,
  status text NOT NULL DEFAULT 'pending'
    CHECK (status IN ('pending','processing','published','failed')),
  attempts integer NOT NULL DEFAULT 0,
  available_at timestamptz NOT NULL DEFAULT now(),
  locked_until timestamptz,
  created_at timestamptz NOT NULL DEFAULT now()
);
```

## 4. Indexes

```sql
CREATE INDEX idx_context_items_scope
  ON context_items(workspace_id, project_id, status, context_type);

CREATE INDEX idx_context_chunks_fts
  ON context_chunks USING GIN(search_vector);

CREATE INDEX idx_context_chunks_embedding
  ON context_chunks USING hnsw (embedding vector_cosine_ops);

CREATE INDEX idx_context_relations_source
  ON context_relations(workspace_id, source_context_id);

CREATE INDEX idx_proposals_queue
  ON context_proposals(workspace_id, status, created_at DESC);

CREATE INDEX idx_outbox_ready
  ON outbox_events(status, available_at);
```

**Important:** `vector(1536)` chỉ là ví dụ. Chốt dimension theo embedding model trước khi migration production. Nếu cần nhiều model/dimension, dùng bảng embedding riêng theo profile hoặc partition/table theo dimension; không cố nhét các dimension khác nhau vào một cột vector cố định.

## 5. SQLx usage

- Dùng `PgPool` dùng chung theo process.
- Mỗi use case cần transaction thì nhận `&mut Transaction`.
- Dùng `query!` / `query_as!` cho query tĩnh khi build environment có schema.
- Với query động, dùng `QueryBuilder` và bind parameters.
- Không trả SQL row trực tiếp ra HTTP/MCP DTO.
- Migration chạy trong pipeline deploy; không tự migrate đồng thời từ nhiều replica khi startup production.

## 6. Transaction patterns

Proposal commit:
1. Begin transaction.
2. Lock proposal row `FOR UPDATE`.
3. Verify status `approved`.
4. Verify target current version == base version (optimistic concurrency).
5. Insert immutable version.
6. Update context item pointer/status.
7. Insert audit event và outbox event.
8. Mark proposal `committed`.
9. Commit transaction.

## 7. RLS / tenant isolation

Nếu bật Row-Level Security:
- Set tenant context bằng transaction-local setting.
- Không dùng session-level setting trên pooled connection.
- Policy phải fail closed khi tenant context thiếu.
- Integration tests phải xác minh cross-tenant access bị từ chối.
- Application-level authorization vẫn bắt buộc.
