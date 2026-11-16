# 10 — Roadmap, Acceptance Criteria & Test Plan

## 1. Delivery roadmap

| Phase | Estimate | Scope | Deliverable |
|---|---:|---|---|
| 0. Foundation | 1 week | Rust workspace, CI, config, migrations, auth skeleton | Runnable services |
| 1. Core context | 1–2 weeks | tenancy, context items/versions, source registry, audit | CRUD + versioning |
| 2. Retrieval | 1–2 weeks | FTS, pgvector, embedding adapter, bundle builder | Search API |
| 3. MCP & Skills | 1 week | rmcp server, read/proposal tools, skills | Agent integration |
| 4. Governance | 1–2 weeks | proposal review, approval, commit, policies | Human approval flow |
| 5. Ingestion | 1–2 weeks | upload, parser adapter, chunk/index worker | Document pipeline |
| 6. Hardening | 1–2 weeks | security, observability, load tests, backup/restore | POC production candidate |

Estimate depends on team size, parser scope and auth integration.

## 2. Acceptance criteria

### AC-01 Tenant isolation
- Agent A cannot read/search/bundle Project B without permission.
- Test covers direct ID, search result, relation traversal and citation endpoints.
- Unauthorized data leakage must be zero.

### AC-02 Immutable versioning
- Update creates a new version.
- Previous version remains readable by authorized actors.
- Concurrent proposal commit detects stale base version.

### AC-03 Approval governance
- Agent proposal is not active before approval.
- Reviewer action is audited.
- Proposer cannot self-approve by default.
- Commit is idempotent.

### AC-04 Retrieval
- Search supports lexical + semantic + filters.
- Result includes item/version/provenance.
- Unauthorized items are filtered before snippet generation.
- Evaluation dataset reports Recall@K and MRR/nDCG.

### AC-05 MCP
- MCP tools use same authorization and application services as REST.
- Agent identity is derived from authenticated session.
- Read and proposal tools work from at least one independent Agent runtime.

### AC-06 Ingestion
- File validation, checksum, parse status and retry work.
- Failed parser job preserves original file.
- Re-ingesting same checksum is deduplicated or versioned according to policy.

### AC-07 Operations
- Health checks, structured logs and metrics available.
- Backup and restore procedure tested.
- Secrets absent from logs and repository.

## 3. Test layers

- Unit tests: domain invariants, state transitions, scoring.
- Application tests: use cases with mock ports.
- Integration tests: PostgreSQL/pgvector, SQLx transactions, outbox.
- Contract tests: OpenAPI and MCP tool schemas.
- Security tests: cross-tenant, IDOR, scope escalation, prompt injection fixtures, SSRF.
- End-to-end tests: source ingestion → retrieval → proposal → approval → commit.
- Load tests: search concurrency, bundle latency, ingestion throughput.

## 4. Suggested initial POC

Use one software project and two Agents:
- Developer Agent: reads architecture/API/decisions, proposes technical updates.
- Tester Agent: reads requirements/test cases, proposes verified bug patterns and regression knowledge.

POC scenarios:
1. Developer Agent searches an API contract.
2. Tester Agent finds relevant decision and test strategy.
3. Both Agents propose context updates.
4. Human reviewer approves one and rejects another.
5. A new Agent can retrieve the approved context without prior chat history.

## 5. Go-live gates

- Threat model reviewed.
- Tenant isolation tests pass.
- Backup restore demonstrated.
- Approval and audit flow pass.
- Embedding model/profile documented.
- Data retention/classification approved.
- Operational owner and incident process assigned.
