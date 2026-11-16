# 05 — REST API Contracts

Base path: `/v1`  
Content type: `application/json`  
Authentication: `Authorization: Bearer <token>`

## 1. Conventions

- UUID cho resource IDs.
- Cursor pagination cho list/search lớn.
- `request_id` trong response/error.
- Mutations hỗ trợ `Idempotency-Key`.
- Không expose DB schema trực tiếp.
- Tenant scope được resolve từ authenticated identity; client-supplied workspace ID chỉ là selector cần authorize.

## 2. Standard error

```json
{
  "error": {
    "code": "CONTEXT_VERSION_CONFLICT",
    "message": "Context changed since the proposal was created.",
    "request_id": "req_..."
  }
}
```

HTTP status:
- 400 invalid request
- 401 unauthenticated
- 403 forbidden
- 404 not found or intentionally hidden
- 409 version/idempotency conflict
- 413 payload too large
- 422 semantic validation error
- 429 rate limited
- 500 unexpected error

## 3. Context search

`POST /v1/context/search`

Request:
```json
{
  "query": "quy trình release",
  "workspace_id": "uuid",
  "project_id": "uuid",
  "types": ["knowledge", "decision"],
  "limit": 10,
  "filters": {
    "status": ["active"],
    "classification_max": "internal"
  }
}
```

Response:
```json
{
  "items": [
    {
      "id": "uuid",
      "type": "knowledge",
      "title": "Release process",
      "snippet": "...",
      "score": 0.91,
      "version_id": "uuid",
      "provenance": [{"source_id": "uuid", "locator": {"section": "Deploy"}}]
    }
  ],
  "next_cursor": null,
  "request_id": "req_..."
}
```

## 4. Context bundle

`POST /v1/context/bundles`

Request:
```json
{
  "task": "Implement pharmacy stock export",
  "workspace_id": "uuid",
  "project_id": "uuid",
  "token_budget": 6000,
  "include_types": ["knowledge", "decision", "entity", "fact"],
  "include_related": true
}
```

Response:
```json
{
  "bundle_id": "uuid",
  "items": [],
  "total_tokens": 4200,
  "omitted_count": 3,
  "citations": [],
  "request_id": "req_..."
}
```

## 5. Read APIs

- `GET /v1/context/{contextId}`
- `GET /v1/context/{contextId}/versions`
- `GET /v1/context/{contextId}/relations`
- `GET /v1/decisions`
- `GET /v1/proposals/{proposalId}`
- `GET /v1/sources/{sourceId}`

## 6. Proposal APIs

- `POST /v1/proposals` — create proposal.
- `POST /v1/proposals/{id}/submit` — submit for review.
- `POST /v1/proposals/{id}/request-changes` — reviewer requests changes.
- `POST /v1/proposals/{id}/approve` — approve.
- `POST /v1/proposals/{id}/reject` — reject.
- `POST /v1/proposals/{id}/withdraw` — proposer withdraws.
- `POST /v1/proposals/{id}/commit` — privileged commit operation; normally system-triggered after approval.

Example create proposal:
```json
{
  "operation": "update",
  "target_context_id": "uuid",
  "base_version_id": "uuid",
  "proposed_payload": {
    "title": "Release process",
    "content": "Updated steps..."
  },
  "change_summary": "Clarify rollback step"
}
```

## 7. Source APIs

- `POST /v1/sources` — register source.
- `POST /v1/sources/{id}/upload-url` — obtain short-lived upload URL.
- `POST /v1/sources/{id}/ingest` — enqueue ingestion.
- `GET /v1/sources/{id}/ingestion` — inspect status.

## 8. Admin APIs

- `GET/POST /v1/workspaces`
- `GET/POST /v1/projects`
- `GET/POST /v1/agents`
- `POST /v1/agents/{id}/credentials/rotate`
- `GET/POST /v1/policies`
- `GET /v1/audit-events`

## 9. Contract rules

- Search and bundle are read-only.
- Agents cannot call approve/reject/commit unless explicitly granted a special policy; default is deny.
- API must filter unauthorized results before constructing snippets/bundles.
- `404` may be used instead of `403` to avoid resource enumeration.
- OpenAPI is generated and versioned; breaking changes require `/v2` or compatibility period.
