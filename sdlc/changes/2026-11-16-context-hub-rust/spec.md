# Spec: Context Hub bản Rust — phần core và plugin cho agent
From: intent.md (2026-11-16). Status: accepted (Hai, 2026-11-16); sửa đổi 2026-11-16 theo chỉ đạo của Hai: retrieval FTS-first, embedding là tuỳ chọn.

Nguồn: bộ đặc tả `context-hub-spec-rust-v1.1/` (tài liệu 01–10, gọi tắt là "TL01"… "TL10"). File `context-hub-spec-v1.md` trong cùng thư mục là bản v1.0 cũ (NestJS + Prisma); khi hai bản khác nhau thì v1.1 là chuẩn. Hai chọn bỏ qua phỏng vấn spec, nên mọi chỗ bộ đặc tả để ngỏ đều do Claude quyết và được ghi nhãn **(Claude quyết)**.

Phạm vi: phase 0–4 của TL10. Chia thành 5 mốc, mỗi mốc kết thúc bằng thứ chạy được:

| Mốc | Nội dung | Chạy được gì | Tiêu chí TL10 |
|---|---|---|---|
| M0 | Workspace Rust, config, migrations, health, lệnh admin, xác thực | `api` trả `/health/ready`; cấp token bằng lệnh admin | — |
| M1 | Tenancy, phân quyền, context item/version, source, audit | Đọc item qua REST đúng quyền | AC-01, AC-02 |
| M2 | Proposal → duyệt → commit | Agent đề xuất, người duyệt, version mới xuất hiện | AC-03 |
| M3 | Chunk, FTS, relations, xếp hạng, bundle; embedding tuỳ chọn (Ollama `bge-m3`) và hybrid | Search và bundle qua REST, chạy được khi không có Ollama | AC-04 |
| M4 | MCP server, skills, plugin Claude Code | 5 kịch bản POC ở TL10 mục 4 chạy từ Claude Code | AC-05 |

## Requirements

### Nền tảng (M0)
- **R1.** Có Rust workspace trong `hub/`, build bằng Rust stable, gồm ba process `api`, `mcp`, `worker` và một lệnh `admin`, dùng chung crates.
- **R2.** Cấu hình đọc từ biến môi trường (TL09 mục 3); thiếu biến bắt buộc thì process dừng ngay với thông báo nêu tên biến. Không commit `.env`.
- **R3.** Schema PostgreSQL tạo bằng SQL migrations có version trong `hub/migrations/`. Migration chạy bằng lệnh admin, không tự chạy khi `api`/`mcp`/`worker` khởi động.
- **R4.** `GET /health/live` trả 200 khi process sống. `GET /health/ready` trả 200 khi kết nối được DB và schema đúng version, ngược lại 503. Embedding provider hỏng không làm `ready` fail.
- **R5.** Log có cấu trúc (JSON), mỗi request có `request_id`; `request_id` có trong mọi response và mọi lỗi. Log không chứa header Authorization, token, hay nội dung context.

### Danh tính và phân quyền (M0–M1)
- **R6.** Có Organization → Workspace → Project. Context item thuộc đúng một workspace và có thể gắn một project.
- **R7.** Có hai loại danh tính: user (người) và agent. Cả hai xác thực bằng `Authorization: Bearer <token>`. Token chỉ lưu dạng hash, chỉ hiển thị một lần khi cấp, có thể hết hạn, rotate và thu hồi. Token của agent bị `disabled`/`revoked` hoặc token đã thu hồi/hết hạn trả 401.
- **R8.** Danh tính, workspace và quyền luôn suy ra từ token. `workspace_id`/`project_id` do client gửi chỉ là bộ chọn và phải được kiểm quyền; không có tham số nào cho phép client tự khai `agent_id`/`user_id`.
- **R9.** Phân quyền theo vai (bảng ở Design) cộng thuộc tính: workspace, project được cấp, mức classification tối đa. Mặc định là từ chối. Kiểm quyền ở application service và repository, dùng chung cho REST và MCP.
- **R10.** Classification có 4 mức theo thứ tự `public < internal < confidential < restricted`. Mỗi danh tính có mức tối đa được đọc; item vượt mức không xuất hiện trong bất kỳ kết quả nào.
- **R11.** Danh tính không có quyền với một resource nhận `404` (không phải `403`) cho mọi đường đọc theo ID, để không dò được ID tồn tại.
- **R12.** Danh tính của project A không đọc được dữ liệu project B qua: ID trực tiếp, kết quả search, bundle, duyệt relation, danh sách version, citation/provenance, trạng thái proposal. (AC-01)

### Context (M1)
- **R13.** Context item có loại `knowledge | memory | decision | entity | fact`, trạng thái `draft | active | superseded | archived`, classification, confidence, `effective_at`, `expires_at`, metadata.
- **R14.** Mỗi thay đổi nội dung tạo một version mới, đánh số tăng dần từ 1. Version đã ghi không bao giờ bị sửa hay xoá; version cũ vẫn đọc được bởi danh tính có quyền. (AC-02)
- **R15.** Item `active` luôn có provenance: tham chiếu tới một source, hoặc source loại `manual` kèm danh tính người tạo.
- **R16.** Đăng ký được source loại `manual` và `url` (chỉ lưu metadata, hub không tải URL). Đọc được source theo ID.
- **R17.** Không có đường nào (REST, MCP) cho phép hard-delete item, version, hay audit event.
- **R18.** Decision lưu được: bối cảnh, các lựa chọn, lý do, người quyết định, ngày hiệu lực. Liệt kê được decision theo project và trạng thái.

### Audit (M1)
- **R19.** Ghi audit event cho: mọi mutation, mọi lần bị từ chối quyền, mọi lần xác thực thất bại, và mọi lần đọc item `confidential`/`restricted`. Mỗi event có loại và ID của actor, action, loại và ID resource, workspace, thời điểm, `request_id`, outcome.
- **R20.** Audit event chỉ ghi thêm. Chỉ `workspace_admin` và `auditor` đọc được, qua `GET /v1/audit-events`. Chi tiết event không chứa nội dung context hay token.

### Proposal và duyệt (M2)
- **R21.** Agent và user có quyền `proposal:create` tạo được proposal với operation `create | update | archive | supersede | add_relation`. Proposal mới ở trạng thái `pending`; nó không thay đổi context chính thức.
- **R22.** Proposal `update`, `archive`, `supersede` bắt buộc có `base_version_id` bằng version hiện tại của item đích lúc tạo.
- **R23.** Tạo proposal nhận `Idempotency-Key`: gửi lại cùng key và cùng nội dung trả về proposal cũ; cùng key khác nội dung trả 409.
- **R24.** Người có quyền `proposal:review` trong đúng workspace/project approve, reject hoặc request-changes được, kèm ghi chú. Danh tính người duyệt lấy từ token. Mỗi lần duyệt được lưu lại và ghi audit.
- **R25.** Người đề xuất không duyệt được proposal của chính mình, trừ khi workspace bật `allow_self_approval` (mặc định tắt). Agent không bao giờ có quyền approve/reject/commit.
- **R26.** Approve kích hoạt commit ngay. Commit chạy trong một transaction: khoá proposal, kiểm trạng thái `approved`, kiểm version hiện tại bằng `base_version_id`, ghi version mới, cập nhật con trỏ và trạng thái item, ghi chunk, ghi audit và outbox, đánh dấu `committed`.
- **R27.** Nếu version hiện tại đã khác `base_version_id`, commit không ghi gì, proposal chuyển `failed` với mã `CONTEXT_VERSION_CONFLICT`, response là 409. Agent phải đề xuất lại trên version mới.
- **R28.** Commit idempotent: gọi lại trên proposal đã `committed` trả về cùng `committed_version_id`, không tạo version thứ hai. Hai lần approve đồng thời chỉ tạo một version. (AC-03)
- **R29.** Người đề xuất rút được proposal `pending`/`changes_requested` của mình, và gửi lại proposal `changes_requested` sau khi sửa payload. Người đề xuất đọc được trạng thái proposal của mình; không đọc được proposal của người khác trừ khi có quyền `proposal:review`.

### Retrieval (M3)
- **R30.** Mỗi version được commit được chia chunk theo ranh giới heading/đoạn, mỗi chunk giữ locator (heading, offset). Chunk được ghi trong transaction commit, nên tìm theo từ khoá thấy version mới ngay sau khi commit.
- **R31.** Hub chạy đầy đủ khi không có embedding model, không có Ollama và không có extension pgvector: search, bundle, proposal, MCP đều hoạt động với `EMBEDDING_ENABLED=false` (mặc định). Ở chế độ này không process nào kết nối tới Ollama và worker embedding không được khởi tạo.
- **R32.** `POST /v1/context/search` tìm bằng full-text PostgreSQL (`tsvector`/`tsquery`, index GIN), lọc theo workspace, project, loại, trạng thái (mặc định chỉ `active`), classification và thời gian. Response ghi `mode: "lexical"` hoặc `"hybrid"`.
- **R33.** Lọc quyền và classification áp dụng trong câu truy vấn DB, trước khi xếp hạng và trước khi tạo snippet.
- **R34.** Mỗi kết quả có: item ID, loại, tiêu đề, snippet, điểm, `version_id`, provenance (source + locator), và `match` cho biết khớp theo `lexical`, `semantic` hay cả hai. Kết quả phân trang bằng cursor; `limit` tối đa 50.
- **R34a.** Bật embedding chỉ bằng cấu hình (`EMBEDDING_ENABLED=true` cùng provider, model, dimension) và lệnh admin cài phần schema embedding; không sửa domain hay application. Khi bật, search chạy hybrid: full-text + độ tương tự vector dày (cosine) gộp bằng Reciprocal Rank Fusion. Nếu không tạo được embedding cho câu truy vấn, search chạy full-text và response ghi `degraded: true`.
- **R34b.** Embedding provider thay thế được qua port. Mỗi vector gắn với một embedding profile (provider, model, digest, dimension, metric, preprocessing version); vector của profile khác nhau không bao giờ được so với nhau. Thêm được profile mới và re-index toàn bộ chunk sang profile đó bằng lệnh admin, không mất nội dung.
- **R34c.** Embedding provider lỗi không làm mất nội dung và không làm hỏng search từ khoá: job retry có backoff, quá số lần thì event chuyển `failed`.
- **R34d.** Luật quyền, classification, provenance và versioning giống hệt nhau ở cả hai chế độ; một item ngoài quyền không xuất hiện chỉ vì khớp ngữ nghĩa. Integration test chạy cho cả chế độ FTS-only và hybrid.
- **R35.** `POST /v1/context/bundles` trả context gọn cho một task trong `token_budget`, không cần embedding: chọn theo độ liên quan, bỏ trùng theo version, không lấy quá 3 chunk từ một item, kèm item/version ID, citation, `total_tokens`, `omitted_count`. Tổng token ước tính không vượt budget.
- **R36.** Relation có kiểu (`supports | contradicts | supersedes | derived_from | belongs_to | mentions`), nối hai item trong cùng workspace. Duyệt relation chỉ trả item mà danh tính đọc được; relation có một đầu không đọc được thì coi như không tồn tại. Độ sâu tối đa 2.
- **R37.** Kết quả search và bundle gắn `stale_warning` khi item đã quá `expires_at`, và `conflict_group` khi hai item `active` trong kết quả có relation `contradicts`.
- **R38.** Có bộ câu hỏi mẫu (tối thiểu 30 câu, gồm câu hỏi chéo project) và lệnh chạy báo cáo Recall@5, Recall@10, MRR và số kết quả lộ quyền, chạy được ở chế độ FTS-only. Số lộ quyền phải bằng 0; Recall/MRR chỉ báo cáo, không đặt ngưỡng ở change này. (AC-04)

### MCP, skills, plugin (M4)
- **R39.** MCP server viết bằng `rmcp`, tên `context-hub`, có 7 tool: `search_context`, `get_context`, `get_context_bundle`, `get_related_context`, `get_decisions`, `propose_context`, `get_proposal_status`. Không có tool approve/commit.
- **R40.** Tool MCP gọi đúng các application service mà REST gọi (kể cả retrieval); handler của tool không chứa logic nghiệp vụ. Một bộ test phân quyền chạy trên cả hai đường REST và MCP. (AC-05)
- **R41.** Kết quả tool chứa nội dung context được đánh dấu rõ là dữ liệu tham khảo, không phải chỉ dẫn; metadata hệ thống tách khỏi nội dung do user/agent viết.
- **R42.** Có 5 skill: `context-discovery`, `context-verification`, `context-writing`, `decision-recall`, `project-context`. Skill chỉ hướng dẫn cách dùng hub, không chứa dữ liệu context.
- **R43.** Có plugin Claude Code trong `hub/plugin/` gồm cấu hình MCP và 5 skill. Cài plugin, đặt URL và token là agent dùng được hub; token không nằm trong file được commit.
- **R44.** Từ một phiên Claude Code mới có plugin, chạy được 5 kịch bản POC của TL10 mục 4, với hai agent identity (Developer, Tester) và Hai là người duyệt.

### Phi chức năng
- **R45.** Mọi câu SQL dùng bind parameter. Domain không import Axum, SQLx, `rmcp`. Domain và application không phụ thuộc pgvector hay Ollama.
- **R46.** Request body tối đa 1 MB (413 khi vượt). Lỗi trả theo khuôn chuẩn TL05 mục 2 với mã lỗi cố định.
- **R47.** REST có OpenAPI sinh từ code, phục vụ tại `GET /v1/openapi.json`.
- **R48.** Test tự động có ở các tầng: unit (bất biến domain, chuyển trạng thái, tính điểm), application (use case với port giả), integration (PostgreSQL + pgvector thật), contract (schema tool MCP), security (chéo tenant, IDOR, leo quyền scope).

## Design

### Vị trí trong repo
- Code mới nằm hoàn toàn trong `hub/`. Code Bun (`src/`, `engine/`, `plugin/`, `desktop/`, `tests/`) không bị sửa ở change này.
- `AGENTS.md` và `sdlc/config.json` được cập nhật ở task đầu tiên của plan: thêm lệnh build/test của `hub/` và ghi bản Bun là bản cũ để tham khảo. `sdlc/config.json.verify` đổi sang lệnh cargo, vì từ change này trở đi code được sửa là code Rust. **(Claude quyết)**
- Thư mục `context-hub-spec-rust-v1.1/` được commit cùng spec này để spec có nguồn tham chiếu.

### Workspace Rust **(Claude quyết: gộp crate so với TL02)**
TL02 liệt kê 18 crate. Change này dùng ít crate hơn và giữ nguyên luật phụ thuộc `apps → application → domain`, `infrastructure → ports`; các bounded context (identity, context, proposals, retrieval…) là module trong crate, tách thành crate riêng khi có lý do.

```text
hub/
├── Cargo.toml  Cargo.lock  rust-toolchain.toml
├── apps/
│   ├── api/        Axum: routing, auth middleware, DTO, OpenAPI
│   ├── mcp/        rmcp: schema tool, ánh xạ sang use case
│   ├── worker/     đọc outbox, tạo embedding (chỉ chạy khi bật embedding)
│   └── admin/      lệnh `ctxhub-admin`
├── crates/
│   ├── domain/         entity, value object, state machine, lỗi domain
│   ├── application/    use case, ActorContext, authorization, ports (trait)
│   ├── infra-postgres/ repository bằng SQLx, outbox
│   ├── infra-embedding/ provider Ollama + provider giả + kho vector pgvector
│   └── testkit/        dựng DB test, dữ liệu mẫu, client REST/MCP cho test
├── migrations/            schema lõi, không có pgvector
├── migrations-embedding/  schema embedding, cài riêng khi bật
├── plugin/         plugin Claude Code (.claude-plugin/, .mcp.json, skills/)
├── eval/           bộ câu hỏi mẫu R38
└── deploy/         docker-compose.yml (postgres pgvector), .env.example
```

### Lựa chọn kỹ thuật
| Việc | Chọn | Ghi chú |
|---|---|---|
| HTTP | Axum + Tokio | theo TL02 |
| DB | PostgreSQL 16; image `pgvector/pgvector:pg16` để sẵn extension, nhưng schema lõi không tạo extension `vector` | Hub chạy được trên PostgreSQL thường |
| Truy cập DB | SQLx, `query_as` + bind, kiểm bằng integration test | **(Claude quyết)** không dùng macro `query!` kiểm lúc compile, để build không cần DB đang chạy |
| MCP | `rmcp`, pin version | Task đầu của M4 kiểm transport HTTP và xác thực bearer trên tài liệu của đúng version được pin, trước khi viết code |
| Job nền | outbox PostgreSQL + worker polling `FOR UPDATE SKIP LOCKED` | theo TL02 mục 7; không dùng Redis |
| OpenAPI | utoipa | theo TL02 |
| Object storage | không có ở change này | ingestion file để sau |
| RLS | tắt | **(Claude quyết)** tenant được ép ở repository; mọi hàm repository bắt buộc nhận `Scope` |

### Danh tính, vai và quyền
Bộ đặc tả không có DDL cho user/membership và không nói người duyệt xác thực thế nào khi chưa có dashboard. **(Claude quyết)** toàn bộ phần dưới.

- Bảng thêm so với TL04: `users`, `user_credentials`, `memberships(user_id, workspace_id, project_id NULL, role, max_classification)`, `agent_grants(agent_id, project_id NULL, role, max_classification)`, `proposal_reviews`. `project_id NULL` nghĩa là áp dụng cho cả workspace. Không có bảng `roles`/`permissions`/`role_bindings`/`policies`: vai là tập cố định, ánh xạ vai → quyền nằm trong code.
- Token dạng `chk_<id>_<bí mật ngẫu nhiên 32 byte>`; DB lưu SHA-256 của phần bí mật (bí mật ngẫu nhiên đủ dài nên không cần hàm băm chậm). So khớp bằng so sánh thời gian hằng.
- Người dùng (kể cả người duyệt) dùng token user với cùng REST API. Không có OIDC/SSO ở change này.

| Vai | Cho | Quyền |
|---|---|---|
| `workspace_admin` | user | mọi quyền trong workspace, gồm quản lý project/agent/token, đọc audit, gọi lại commit |
| `reviewer` | user | `context:read`, `decision:read`, `proposal:create`, `proposal:read`, `proposal:review` |
| `member` | user | `context:read`, `decision:read`, `proposal:create`, `proposal:read_own` |
| `auditor` | user | `context:read`, `audit:read` |
| `agent_reader` | agent | `context:read`, `decision:read` |
| `agent_contributor` | agent | như `agent_reader` + `proposal:create`, `proposal:read_own` |

Phạm vi đọc của một danh tính = item trong workspace của nó mà (`project_id` rỗng hoặc thuộc project được cấp, hoặc danh tính có grant cả workspace) và classification ≤ mức tối đa. Item không gắn project thì mọi danh tính trong workspace đọc được (nếu đủ classification).

`ActorContext { actor_type, actor_id, organization_id, workspace_id, grants[], request_id }` được dựng một lần ở middleware (REST) hoặc ở tầng phiên (MCP) và truyền vào mọi use case.

### Lệnh admin (`ctxhub-admin`)
Chạy trên máy có `DATABASE_URL`, nối thẳng DB, là đường khởi tạo duy nhất **(Claude quyết)**:
`migrate` · `org create` · `workspace create` · `project create` · `user add --role … [--project …]` · `agent add --role … [--project …] [--max-classification …]` · `token issue|rotate|revoke` · `seed poc` (dữ liệu mẫu cho R44) · `eval run` (R38). Mọi lệnh ghi audit với actor `system:admin-cli`.

REST admin của TL05 mục 8 chỉ làm phần đọc ở change này (`GET /v1/workspaces`, `/v1/projects`, `/v1/agents`, `/v1/audit-events`); phần tạo/sửa đi qua lệnh admin. Không có `/v1/policies`.

### Schema
Lấy nguyên TL04 mục 3–4, với các thay đổi:
- Thêm các bảng ở mục danh tính (trừ `embedding_profiles`, nằm trong schema embedding).
- Schema lõi không có `CREATE EXTENSION vector` và không có index HNSW.
- Schema embedding (`hub/migrations-embedding/`, cài bằng `ctxhub-admin embedding install`): `CREATE EXTENSION vector`; `embedding_profiles(id, name UNIQUE, provider, model, digest, dimensions, metric, preprocessing_version, is_active, created_at)`; `context_chunk_embeddings(chunk_id → context_chunks, profile_id → embedding_profiles, embedding vector, created_at, PRIMARY KEY (chunk_id, profile_id))`. Cột `embedding` không cố định dimension; mỗi profile có một index HNSW riêng dạng index biểu thức + điều kiện (`(embedding::vector(<dimensions>)) vector_cosine_ops WHERE profile_id = <id>`), tạo khi thêm profile. **(Claude quyết)** — cách này cho nhiều profile khác dimension sống chung một bảng mà không trộn vector; task đầu của phần embedding kiểm lại trên tài liệu pgvector trước khi viết migration.
- `context_chunks` không có cột `embedding` và `embedding_profile`. Thêm `context_chunks.workspace_id`, `project_id`, `classification` (sao từ item lúc ghi chunk) để lọc quyền ngay trong câu truy vấn chunk mà không cần join rồi mới lọc.
- `context_items` thêm cột `search_title tsvector` sinh từ tiêu đề.
- `context_versions` thêm `title text NOT NULL` và `attributes jsonb NOT NULL` (xem Luồng proposal).
- `context_proposals` thêm `project_id`, `change_summary`, `failure_code`, `request_hash` (cho R23).
- `workspaces` thêm `allow_self_approval boolean NOT NULL DEFAULT false`.
- `audit_events`: trigger chặn UPDATE/DELETE.
- `context_versions`: trigger chặn UPDATE/DELETE.
- Cấu hình full-text là `simple` như TL04 (không stemming, hợp với tiếng Việt có dấu). Tìm không dấu không được hỗ trợ ở change này.

### REST
Theo TL05. Các endpoint có ở change này:

- Đọc: `GET /v1/context/{id}` (kèm `?version=`), `/v1/context/{id}/versions`, `/v1/context/{id}/relations?depth=`, `GET /v1/decisions`, `GET /v1/sources/{id}`, `GET /v1/proposals`, `GET /v1/proposals/{id}`.
- Tìm: `POST /v1/context/search`, `POST /v1/context/bundles`.
- Source: `POST /v1/sources` (chỉ `manual`, `url`).
- Proposal: `POST /v1/proposals`, `…/{id}/submit`, `…/request-changes`, `…/approve`, `…/reject`, `…/withdraw`, `…/commit`.
- Admin (đọc): như mục lệnh admin.
- Hệ thống: `/health/live`, `/health/ready`, `/v1/openapi.json`.

Không có: `upload-url`, `ingest`, `ingestion`, `/v1/policies`, `/metrics`.

Mã lỗi cố định: `AUTHENTICATION_REQUIRED` (401), `ACCESS_DENIED` (403, chỉ cho action không phải đọc theo ID), `NOT_FOUND` (404), `VALIDATION_ERROR` (400/422), `CONTEXT_VERSION_CONFLICT` (409), `PROPOSAL_STATE_CONFLICT` (409), `IDEMPOTENCY_CONFLICT` (409), `PAYLOAD_TOO_LARGE` (413), `INTERNAL` (500).

### Luồng proposal **(Claude quyết các chỗ TL03/TL05 không khớp nhau)**
- Tạo xong là `pending` và đã nằm trong hàng chờ duyệt; không cần gọi `submit`. `submit` chỉ dùng để gửi lại từ `changes_requested` (kèm payload đã sửa) về `pending`.
- Trạng thái `in_review` giữ trong schema nhưng change này không dùng (dành cho dashboard gán người duyệt). Người duyệt thao tác trực tiếp trên `pending`.
- `approve` = ghi `proposal_reviews` + chuyển `approved` + gọi use case commit trong cùng request. Thành công: `committed`. Lệch version: `failed` (R27). Lỗi hạ tầng: giữ `approved`, `workspace_admin` gọi `POST …/commit` để chạy lại.
- Kết quả commit theo operation:
  - `create`: tạo item ở trạng thái `active` với version 1. Payload bắt buộc có `context_type`, `title`, `content`, và `source_id` hoặc để trống (khi đó hub tạo source `manual` gắn với người đề xuất).
  - `update`: version mới, item giữ `active`.
  - `archive`: item chuyển `archived`, không tạo version.
  - `supersede`: tạo item mới `active` (version 1), item cũ chuyển `superseded`, thêm relation `supersedes` từ mới sang cũ.
  - `add_relation`: thêm relation; hai item phải cùng workspace và người đề xuất phải đọc được cả hai.
- Trường proposal được đặt/sửa **(Claude quyết, sau builder check)**: `create` và `supersede` đặt được `context_type`, `project_id`, `title`, `content`, `structured_data`, `classification` (mặc định `internal`), `confidence`, `effective_at`, `expires_at`, `metadata`, `source_id`. `update` sửa được mọi trường đó trừ `context_type` và `project_id` (hai trường này bất biến suốt đời item). Mọi thay đổi đều được version hoá: `context_versions` thêm cột `title` và `attributes jsonb` (ảnh chụp classification, confidence, effective_at, expires_at, metadata tại version đó); các cột tương ứng trên `context_items` là bản sao của version hiện tại, cập nhật trong transaction commit. Đọc version cũ trả tiêu đề và thuộc tính của chính version đó.
- Phạm vi ghi **(Claude quyết, sau builder check)**: người đề xuất chỉ nhắm được vào phạm vi mình đọc được. Cụ thể: `project_id` phải là project được cấp; `create` với project rỗng (cả workspace) chỉ dành cho danh tính có grant cả workspace; classification đề xuất không vượt mức tối đa của người đề xuất; item đích của `update`/`archive`/`supersede`/`add_relation` phải đọc được. Vi phạm trả 404 nếu là item đích không đọc được, 403 `ACCESS_DENIED` cho các trường hợp còn lại.
- Phạm vi duyệt **(Claude quyết, sau builder check)**: người duyệt cần `proposal:review` phủ project của proposal (proposal không gắn project cần grant cả workspace) và mức classification tối đa ≥ classification của nội dung đề xuất. Không đủ thì proposal đó không hiện với họ (404).
- Trạng thái item `draft` không có đường vào ở change này (dành cho ingestion).
- Mỗi proposal cần một người duyệt. Không có luật hai người duyệt, không có emergency override.

### Retrieval: FTS-first, embedding tuỳ chọn
Theo chỉ đạo của Hai (2026-11-16): embedding chỉ cải thiện truy xuất ngữ nghĩa, không phải điều kiện để hub chạy.

Năm thành phần, định nghĩa trong `application`, không biết gì về cài đặt:

| Thành phần | Việc | Cài đặt ở change này |
|---|---|---|
| `LexicalSearchProvider` | tìm chunk theo từ khoá trong phạm vi quyền | PostgreSQL FTS (`infra-postgres`) |
| `SemanticSearchProvider` | tìm chunk theo vector trong phạm vi quyền; tuỳ chọn | pgvector + `EmbeddingProvider` (`infra-embedding`); vắng mặt khi tắt |
| `RelationshipResolver` | lấy item kề theo relation, đã lọc quyền | PostgreSQL |
| `RetrievalRanker` | gộp và xếp hạng danh sách ứng viên | RRF + cộng/trừ theo hiệu lực; chưa có reranker |
| `ContextBuilder` | dựng bundle theo token budget | hàm thuần |

Một `RetrievalService` duy nhất ghép năm thành phần này; REST và MCP đều gọi nó. `SemanticSearchProvider` là `Option`: khi không có, service chạy lexical và không sinh lỗi.

- Chunker là hàm thuần trong `domain`: tách theo heading Markdown rồi theo đoạn, gộp tới khoảng 400 token mỗi chunk, không overlap; locator `{ heading_path, start, end }`. **(Claude quyết)** các con số.
- Ước tính token: `ceil(số ký tự / 3)`. **(Claude quyết)** — thô nhưng nhất quán và nghiêng về phía ước cao cho tiếng Việt, đủ để giữ bundle dưới budget.
- Lexical: truy vấn full-text trên chunk và tiêu đề item, điều kiện phạm vi/classification/trạng thái nằm trong cùng câu SQL; điểm là `ts_rank_cd`.
- Xếp hạng: khi chỉ có lexical, thứ hạng lexical là thứ hạng cuối; khi có cả hai, gộp bằng RRF (k = 60, trọng số bằng nhau **(Claude quyết)**). Cả hai chế độ cộng nhỏ cho item còn hiệu lực và trừ cho item quá hạn; gom chunk theo version, giữ chunk điểm cao nhất làm snippet.
- Bundle: chạy search với `limit` lớn hơn, nếu `include_related` thì thêm item kề một bước (đã lọc quyền), rồi nhét tham lam theo điểm cho tới khi hết budget.

Cấu hình embedding:

```env
EMBEDDING_ENABLED=false
EMBEDDING_PROVIDER=ollama
EMBEDDING_MODEL=bge-m3
EMBEDDING_DIMENSION=1024
OLLAMA_BASE_URL=http://ollama:11434
```

- `EMBEDDING_ENABLED=false`: `api`/`mcp` không tạo `SemanticSearchProvider`, không đọc bảng embedding, không gọi Ollama; `worker` in một dòng "embedding disabled" rồi thoát với mã 0. Các biến embedding còn lại không bắt buộc.
- `EMBEDDING_ENABLED=true`: khi khởi động, process kiểm schema embedding đã cài và có profile đang active khớp provider/model/dimension trong cấu hình; không khớp thì dừng với thông báo nêu lệnh cần chạy. Ollama không trả lời lúc khởi động không làm process dừng.
- Port `EmbeddingProvider` như TL08 mục 5. Hai cài đặt: `ollama` (HTTP tới `OLLAMA_BASE_URL`, vector dày, cosine) và `fake` (vector tất định từ hash, chỉ dùng cho test).
- Profile đầu tiên dự kiến: Ollama, `bge-m3`, 1024 chiều, dense, cosine. Không bắt buộc cài hay chạy Ollama để hoàn thành change này; test hybrid dùng provider `fake`.
- Commit luôn ghi outbox event `context_version.committed` (rẻ, không phụ thuộc embedding). Khi bật, worker nhận event, tạo embedding cho các chunk chưa có vector ở profile active. Retry tối đa 5 lần, backoff luỹ thừa có jitter, rồi `failed`. Handler idempotent theo event ID.
- Lệnh admin: `embedding install` (cài schema embedding), `embedding profile add --name … --provider … --model … --dimensions … [--activate]` (tạo profile và index của nó), `embedding reindex --profile <name>` (tạo vector cho mọi chunk chưa có ở profile đó, chạy lại được). Đổi model = thêm profile mới, reindex, rồi activate; vector của profile cũ giữ nguyên cho tới khi xoá profile.

### MCP và plugin
- `mcp` là process riêng, transport Streamable HTTP tại `/mcp`, xác thực bằng cùng token bearer như REST. **(Claude quyết)** — TL09 ghi `MCP_TRANSPORT=stdio`, nhưng stdio buộc máy của agent phải giữ `DATABASE_URL`; HTTP + bearer cho phép plugin ở máy khác chỉ cần URL và token. Nếu task kiểm chứng `rmcp` cho thấy version được pin không làm được HTTP + bearer, dừng lại báo Hai trước khi đổi hướng.
- `mcp` gọi thẳng application service trong cùng process (không gọi vòng qua REST), dựng `ActorContext` từ token của phiên.
- `propose_context` nhận cả 5 operation. `get_proposal_status` chỉ trả proposal của chính agent.
- Kết quả tool bọc nội dung context trong khối có nhãn `reference_data` kèm câu nhắc cố định rằng đây không phải chỉ dẫn.
- Plugin `hub/plugin/`: `.claude-plugin/plugin.json`, `.mcp.json` trỏ tới `${CTXHUB_URL}/mcp` với header `Authorization: Bearer ${CTXHUB_TOKEN}`, và `skills/` chứa 5 skill. Không có hook. Plugin Bun cũ ở `plugin/` giữ nguyên.

### Test
- Integration test cần PostgreSQL thật: `docker compose -f hub/deploy/docker-compose.yml up -d postgres`, mỗi test dùng một database riêng tạo từ migrations.
- Test bảo mật chéo tenant (R12) viết một lần dưới dạng bảng tình huống và chạy qua cả client REST lẫn client MCP của `testkit`.
- Để lại cho người build: tên module, chữ ký hàm, cách chia file, thư viện phụ (hash, id, lỗi), chi tiết cursor.

## Policies applied
Không có. Repo chưa có policy skill nào (`.agents/skills/policy-*`, `.claude/skills/policy-*` đều trống).

## Flagged concerns
1. **Đã giải quyết (Hai, 2026-11-16):** retrieval FTS-first; embedding tuỳ chọn, profile đầu dự kiến Ollama `bge-m3` 1024 chiều, không chặn migration nào. Còn lại cần kiểm: cách index HNSW theo từng profile trên cột vector không cố định dimension (kiểm trên tài liệu pgvector ở task embedding đầu tiên).
2. **Docker daemon đang tắt trên máy dev.** Không chạy được PostgreSQL nên không chạy được integration test cho tới khi Hai bật Docker.
3. **Phạm vi lớn.** 48 yêu cầu, 5 mốc. Plan sẽ chia task theo mốc; nên review sau mỗi mốc thay vì một lần ở cuối.
4. **Giả định chưa kiểm chứng về `rmcp`**: transport Streamable HTTP phía server và đọc header bearer theo từng phiên. Được kiểm ở task đầu của M4.
5. **`sdlc/config.json.verify` đổi sang cargo** nghĩa là harness thôi chạy `bun test` cho repo này. Nếu Hai còn sửa code Bun song song thì cần giữ cả hai.
6. **Tìm tiếng Việt không dấu không hoạt động** với cấu hình full-text `simple`, và full-text không hiểu từ đồng nghĩa. Vì FTS giờ là đường tìm chính, chất lượng tìm phụ thuộc vào việc agent dùng đúng từ có trong nội dung; skill `context-discovery` phải hướng dẫn thử vài cách diễn đạt. Báo cáo R38 cho biết mức độ thực tế.
7. **Người duyệt duy nhất là Hai.** Proposal do chính token user của Hai tạo sẽ không ai duyệt được khi `allow_self_approval` tắt; proposal của agent thì không bị ảnh hưởng.

## Answers to open questions
- *Embedding provider, model, dimension; local hay dịch vụ ngoài?* — Hai quyết: không bắt buộc ở MVP. Khi bật: Ollama tự chạy, `bge-m3`, 1024 chiều, dense, cosine.
- *Agent xác thực bằng gì?* — Token bearer do lệnh admin cấp, lưu hash. Không có identity provider ở change này.
- *Người duyệt thao tác qua đâu khi chưa có dashboard?* — REST API bằng token user có vai `reviewer`/`workspace_admin`. Không có tool MCP để duyệt.
- *Có chuyển phần index repo C# và dữ liệu SQLite của bản Bun không?* — Không ở change này; mang sang change sau.
- *Plugin mới thay `plugin/` hay nằm cạnh?* — Nằm cạnh, ở `hub/plugin/`. `plugin/` cũ không bị sửa.
- *AGENTS.md cập nhật khi nào?* — Ở task đầu của plan: thêm phần `hub/`, ghi bản Bun là bản cũ.

## Out of scope
- Dashboard Next.js; mọi giao diện web.
- Ingestion file: upload, MinIO/S3, parser, kiểm MIME/malware, URL fetch, connector, `source_versions`.
- Hardening: rate limit, `/metrics` Prometheus, OpenTelemetry, load test, backup/restore, Dockerfile cho `api`/`mcp`/`worker`.
- OIDC/SSO/MFA; luật hai người duyệt; emergency override; uỷ quyền duyệt; bảng policy cấu hình được.
- Bắt buộc phải có Ollama hay pgvector để chạy; embedding thưa hoặc multi-vector; provider embedding ngoài Ollama.
- Row-Level Security; Redis; reranker; knowledge graph engine; tìm không dấu.
- Chuyển dữ liệu hoặc tính năng từ bản Bun (index repo C#, hook cuối phiên); xoá code Bun.
- Agent khác ngoài Claude Code; gói cho Claude Desktop.
- Dữ liệu bệnh nhân hay dữ liệu sức khoẻ ở bất kỳ dạng nào.
- Ngưỡng đạt cho Recall/MRR.

Anti-goal: một hub mà agent ghi thẳng được vào context chính thức, hoặc một đường MCP có luật quyền khác REST, là thất bại dù mọi tính năng khác chạy.
