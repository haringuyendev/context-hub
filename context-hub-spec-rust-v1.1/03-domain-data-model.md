# 03 — Domain & Data Model

## 1. Tenancy hierarchy

```text
Organization
  └── Workspace
       ├── Project
       ├── Memberships
       ├── Agents
       ├── Sources
       └── Context Items
```

Workspace là ranh giới chia sẻ mặc định. Project giúp giới hạn phạm vi context theo sản phẩm/nhóm công việc.

## 2. Core aggregates

### ContextItem
Đại diện một đơn vị context logic có thể được tìm kiếm và tham chiếu.
- id, workspace_id, optional project_id
- type: `knowledge | memory | decision | entity | fact`
- title, canonical_content, metadata
- status: `draft | active | superseded | archived`
- classification, confidence, effective_at, expires_at
- current_version_id, created_by, updated_by

### ContextVersion
Snapshot bất biến của ContextItem.
- id, context_item_id, version_number
- content, structured_data, change_summary
- source references, created_by, created_at
- Không update nội dung version đã commit.

### ContextChunk
Đoạn nội dung phục vụ retrieval.
- id, context_version_id, ordinal
- content, token_count, metadata
- embedding vector theo embedding space/model đã định danh.
- chunk giữ source locator (page, heading, offsets).

### ContextRelation
Typed edge giữa hai ContextItem.
- source_context_id, target_context_id
- relation_type, metadata, created_by
- Không được traverse nếu actor không có quyền đọc cả hai đầu.

### ContextProposal
Đề xuất thay đổi từ Agent hoặc user.
- operation: `create | update | archive | supersede | add_relation`
- target_context_id (nullable khi create)
- proposed_payload, base_version_id
- status, proposer_id, reviewer_id, review_note
- idempotency_key, committed_version_id

### ContextSource
Nguồn gốc dữ liệu.
- source_type: `file | url | manual | connector`
- uri/object_key, checksum, title, owner, metadata
- ingestion_status, last_ingested_at

## 3. Supporting entities

- `organizations`
- `workspaces`
- `projects`
- `users`
- `memberships`
- `agents`
- `agent_credentials` (chỉ lưu hash)
- `roles`, `permissions`, `role_bindings`
- `context_items`
- `context_versions`
- `context_chunks`
- `context_relations`
- `context_sources`
- `source_versions`
- `context_proposals`
- `proposal_reviews`
- `audit_events`
- `outbox_events`
- `embedding_profiles`

## 4. Context types

| Type | Mục đích | Ví dụ |
|---|---|---|
| knowledge | Kiến thức ổn định | Quy trình release |
| memory | Thông tin hữu ích dài hạn | Dự án đang dùng Axum |
| decision | Quyết định có người chịu trách nhiệm | Chọn PostgreSQL |
| entity | Đối tượng có định danh | Pharmacy module |
| fact | Mệnh đề có thể kiểm chứng | API X hiện dùng version v2 |

Không biến mọi chat message thành memory. Chỉ lưu context có giá trị tái sử dụng, có nguồn và được policy cho phép.

## 5. State machines

### Context item
```mermaid
stateDiagram-v2
  [*] --> draft
  draft --> active: approved / publish
  active --> superseded: replaced
  active --> archived: archive approved
  superseded --> archived
```

### Proposal
```mermaid
stateDiagram-v2
  [*] --> pending
  pending --> in_review
  in_review --> changes_requested
  changes_requested --> pending
  in_review --> approved
  in_review --> rejected
  pending --> withdrawn
  approved --> committed
  approved --> failed
```

Proposal `approved` chưa đồng nghĩa dữ liệu đã commit. Commit là bước riêng, transactional và idempotent.

## 6. Invariants

1. Version đã commit là immutable.
2. `current_version_id` phải trỏ tới version thuộc cùng context item.
3. Proposal update phải có `base_version_id`; nếu current version thay đổi, phát hiện conflict.
4. Không có agent credential plaintext.
5. Relation không được vượt tenant/workspace boundary trừ khi có explicit policy.
6. Active context phải có provenance hoặc được đánh dấu `source_type=manual` với actor rõ ràng.
7. Approval actor không được là chính proposer nếu policy yêu cầu separation of duties.
8. Mọi commit phải ghi audit event.

## 7. Retention và lifecycle

- Soft archive context item; không hard-delete qua Agent API.
- Source binary có retention riêng.
- Audit retention cấu hình theo organization.
- Hỗ trợ expiry và review date cho memory/facts có thể lỗi thời.
- Supersede thay vì ghi đè quyết định cũ.
