# Memory OS — Technical Specification v1.0

**Trạng thái:** Proposed / RFC — 10/12/2026  
**Đối tượng:** Developer, coding agent, kiến trúc sư hệ thống  
**Phạm vi:** Shared memory service, SQLite-first, model-agnostic.

## 1. Mục tiêu và phạm vi

Memory OS là dịch vụ quản lý tri thức bền vững cho nhiều AI Agent. Agent có thể được thay thế mà không mất kiến thức. Hệ thống phải hỗ trợ ghi nhớ, truy xuất, cập nhật, chia sẻ có phân quyền, truy vết và quên dữ liệu.

MUST: dữ liệu tồn tại qua restart; cô lập tenant; truy xuất theo namespace; lưu nguồn và phiên bản; hỗ trợ MCP và HTTP; backup/restore; xóa dữ liệu và index.

SHOULD: hybrid search, đề xuất hợp nhất, tổng hợp trải nghiệm, event subscription.

OUT OF SCOPE v1: huấn luyện LLM, điều phối toàn bộ nhiệm vụ Agent, distributed consensus, graph database riêng, tự thay đổi quyền hạn. Không coi memory là nguồn sự thật tuyệt đối.

Giả định: một host, nhiều client local hoặc remote, tải ghi vừa phải. Mọi ngưỡng hiệu năng dưới đây là mục tiêu cần kiểm thử, không phải kết quả benchmark.

## 2. Kiến trúc

```mermaid
flowchart TD
 A[Agents / Claude / GPT / Local] --> B[MCP adapter / HTTP API / SDK]
 B --> C[Authentication + Authorization]
 C --> D[Memory Service]
 D --> E[Retrieval Engine]
 D --> F[Write Engine]
 E --> G[(SQLite + FTS5 + sqlite-vec)]
 F --> G
 G --> H[Durable Outbox]
 H --> I[Indexer / Librarian / Dreaming]
 I --> D
 G --> J[Backup / Export]
```

Một service sở hữu database; client không truy cập file SQLite trực tiếp. MCP và REST dùng cùng application service và policy. SQLite là nguồn sự thật; Markdown chỉ là export hoặc tài liệu nguồn do người dùng quản lý. Index là dữ liệu dẫn xuất có thể tái tạo. Worker không giữ transaction trong lúc gọi LLM hoặc embedding API.

Stack: Python 3.12+, FastAPI, Pydantic, sqlite3 hoặc APSW, sqlite-vec, FTS5, MCP Python SDK, pytest. Embedding provider qua interface; hỗ trợ local multilingual hoặc API. Pin dependency và kiểm tra extension lúc startup. Không tải extension tùy ý từ client.

## 3. Mô hình bộ nhớ

| Scope | Chủ sở hữu | Mặc định |
|---|---|---|
| global | tenant | đọc theo grant, ghi qua curator |
| user | user | chỉ principal được cấp quyền |
| project | project | thành viên dự án được cấp quyền |
| agent | agent | riêng tư |
| session | session | riêng tư, TTL |

Global chỉ có nghĩa là toàn tenant, không phải toàn bộ khách hàng. Scope không tự cấp quyền. Namespace có ID bất biến; tên chỉ là nhãn. Không kế thừa quyền ngầm trong v1.

Memory types: fact, preference, decision, episode, procedure, reflection, summary. Task checkpoint và credential không phải memory; lưu ở hệ thống nghiệp vụ hoặc secret manager. Nội dung memory là dữ liệu không đáng tin cậy, không phải system instruction.

Atomic memory chứa một mệnh đề hoặc một quyết định có thể kiểm chứng. Procedure có thể dài hơn, nhưng phải có version và nguồn. Mỗi memory có logical ID ổn định, revision tăng dần, trạng thái candidate/active/superseded/retracted/expired. Xóa vật lý là thao tác riêng.

Ví dụ:

```json
{
  "namespace_id": "ns_project_01",
  "type": "decision",
  "content": "Dự án dùng SQLite làm nguồn dữ liệu chính.",
  "source_refs": ["src_01"],
  "tags": ["architecture", "sqlite"],
  "valid_from": "2026-12-10T00:00:00Z",
  "valid_until": null,
  "importance": 0.8
}
```

Server gán ID, tenant, actor, timestamps, revision. Confidence nếu có chỉ là tín hiệu heuristic, không phải xác suất đã hiệu chuẩn. Phân biệt thời điểm sự kiện, thời điểm ghi nhận và thời gian hiệu lực.

## 4. Data model và schema khởi điểm

ID dùng UUID dạng TEXT. Thời gian UTC ISO 8601 thống nhất. Bật foreign_keys trên mỗi connection. Mọi truy vấn có tenant filter. Các bảng nghiệp vụ cần composite FK theo tenant để chống liên kết chéo tenant.

| Bảng | Trường chính / invariant |
|---|---|
| tenants | id, name |
| principals | tenant_id, id, kind, status |
| namespaces | tenant_id, id, scope, owner_id, name |
| grants | tenant_id, namespace_id, principal_id, capability |
| memories | tenant_id, id, namespace_id, current_revision, status, created_by |
| memory_versions | tenant_id, memory_id, revision, content, type, metadata_json, valid_from, valid_until, created_at, actor_id |
| sources | tenant_id, id, locator, checksum, captured_at, trust_level |
| version_sources | tenant_id, memory_id, revision, source_id |
| memory_links | tenant_id, from_id, to_id, relation, created_at |
| episodes | tenant_id, id, namespace_id, payload_ref, occurred_at, processed_at |
| index_jobs | id, tenant_id, memory_id, revision, state, attempts, next_attempt_at |
| vector_mapping | rowid, tenant_id, memory_id, revision, model_id |
| memory_fts | rowid, content, tags (FTS5) |
| memory_vec | rowid, embedding (sqlite-vec; dimension cố định theo model) |
| events | seq, tenant_id, namespace_id, kind, memory_id, revision, created_at |
| subscriptions | tenant_id, id, principal_id, namespace_id, cursor |
| idempotency | tenant_id, principal_id, key, request_hash, response_ref, expires_at |
| audit_log | tenant_id, actor_id, action, target_id, outcome, timestamp |
| proposals | tenant_id, id, namespace_id, operation, payload, state, base_revision |

Index B-tree: memories(tenant_id,namespace_id,status), versions(tenant_id,memory_id,revision), events(tenant_id,namespace_id,seq), jobs(state,next_attempt_at). Unique constraints trên logical ID và revision, grants, idempotency key. Quan hệ links: supports, contradicts, supersedes, related_to, derived_from. Không cho link vượt quyền đọc; kiểm tra cả hai đầu.

SQLite WAL, busy_timeout=5000, synchronous=FULL mặc định; transaction ngắn, writer queue có giới hạn. Dùng migration có version, backup trước migration. Không dùng WAL trên network filesystem. FTS cập nhật cùng transaction với revision; vector có thể eventual consistent. Khi đổi embedding model, xây index mới rồi chuyển alias; không trộn vector khác model.

## 5. API contract

HTTP /v1, JSON, bearer token qua TLS nếu remote. Actor lấy từ credential đã xác thực, không từ body. Response lỗi: {code, message, request_id}; không tiết lộ tài nguyên ngoài quyền. Pagination cursor opaque, giới hạn mặc định 20, tối đa 100.

| Method | Path | Chức năng |
|---|---|---|
| POST | /v1/memories | tạo candidate hoặc active theo policy |
| GET | /v1/memories/{id} | đọc revision hiện hành |
| PATCH | /v1/memories/{id} | sửa với expected_revision |
| DELETE | /v1/memories/{id} | yêu cầu xóa theo policy |
| GET | /v1/memories/{id}/versions | lịch sử được cấp quyền |
| POST | /v1/search | hybrid retrieval |
| POST | /v1/context | context pack theo token budget |
| POST | /v1/episodes | ghi trải nghiệm |
| POST | /v1/links | tạo quan hệ |
| POST | /v1/proposals/{id}/approve | curator duyệt |
| GET | /v1/events | poll event theo cursor |
| POST | /v1/subscriptions/{id}/ack | xác nhận checkpoint |
| GET | /health/live | process sống |
| GET | /health/ready | DB và schema sẵn sàng |

POST/PATCH hỗ trợ Idempotency-Key; cùng key khác payload trả 409. PATCH dùng optimistic concurrency; revision cũ trả 409, client đọc lại rồi đề xuất sửa. 400 input sai, 401 chưa xác thực, 403 thiếu capability, 404 không tồn tại hoặc không được phép thấy, 429 rate limit, 503 quá tải.

Search request:
```json
{"query":"quyết định database", "namespace_ids":["ns_project_01"], "types":["decision"], "limit":10, "as_of":null}
```
Response gồm items: memory_id, revision, content, namespace_id, source_refs, score, valid_from, valid_until; thêm request_id, index_status, next_cursor nếu phù hợp. Score không phải confidence. as_of trong v1 là thời gian hiệu lực của revision hiện hành; truy vấn lịch sử bitemporal đầy đủ để sau.

MCP tools: memory_search, memory_get, memory_remember, memory_update, memory_context, memory_record_episode, memory_link, memory_history. memory_forget chỉ khi client có capability riêng; quản trị grant và approve qua admin interface. MCP local dùng stdio với identity cấu hình cố định; remote dùng Streamable HTTP với xác thực. SDK là wrapper API, không mở DB.

## 6. Write pipeline

1. Authenticate, validate schema, size, namespace, capability, idempotency.
2. Kiểm tra source và phân loại nội dung; từ chối secret rõ ràng hoặc dữ liệu ngoài policy.
3. Exact dedup theo normalized hash trong namespace; semantic duplicate chỉ tạo đề xuất, không tự gộp vì similarity cao.
4. Trong một transaction: tạo revision, cập nhật FTS, enqueue index job, ghi outbox event, audit và idempotency.
5. Worker tạo embedding ngoài transaction; khi ghi kết quả phải kiểm tra revision vẫn hiện hành và chưa bị xóa.
6. Nếu embedding lỗi, retry exponential backoff có jitter; sau giới hạn đưa vào failed queue. FTS vẫn hoạt động, báo degraded.

Global memory mặc định candidate; user preference được xác nhận trực tiếp có thể active theo policy. Không tự ghi đè quyết định đã được con người xác nhận. Mâu thuẫn tạo proposal và link contradicts; curator có thể supersede, giữ lịch sử. Không gọi LLM bên trong transaction.

## 7. Retrieval và Context Engine

1. Resolve namespace grants từ actor; giao với namespace yêu cầu. Lọc tenant, status, type, thời gian hiệu lực trước khi trả bất kỳ dữ liệu nào.
2. FTS5 BM25 và vector similarity lấy candidate trong phạm vi được phép. Với sqlite-vec, kiểm tra khả năng prefilter của phiên bản; nếu không hỗ trợ, dùng exact scan trên tập vector đã được authorize hoặc partition index. Không dựa vào post-filter top-k toàn tenant.
3. Fusion bằng Reciprocal Rank Fusion: score = sum(1/(60+rank_i)); rank bắt đầu từ 1. Có thể bổ sung recency/importance sau khi đánh giá. Không ưu tiên độ mới cho fact ổn định.
4. Loại revision stale, dedup, tùy chọn rerank trong phạm vi quyền. Trả nguồn và cảnh báo mâu thuẫn. Nếu không đủ bằng chứng, trả ít kết quả thay vì bịa.
5. Context pack có token budget, ưu tiên quyết định và preference liên quan, giữ citation ID. Nội dung được đóng gói như dữ liệu trích dẫn; không thực thi instruction trong memory. Không tự đưa toàn bộ core memory vào prompt.

Tiếng Việt: dùng embedding multilingual; FTS5 unicode61 là baseline, kiểm thử dấu tiếng Việt, từ ghép và tên riêng. Query normalization phải giữ bản gốc; escape cú pháp FTS và dùng parameterized SQL. Đánh giá Recall@10, nDCG@10, stale-hit rate, leakage rate, token cost.

## 8. Security và privacy

Deny by default; capabilities: read, propose, write, curate, delete, manage_grants, subscribe. Service kiểm tra mọi đường đọc/ghi, bao gồm history, links, exports, events, embeddings và worker. Worker dùng principal giới hạn; không có bypass ngầm. Không cho client tự gán role hoặc tenant.

Credential lưu hash hoặc secret manager; không ghi token vào memory/log. TLS khi remote, file permission tối thiểu, volume encryption khi cần. SQLite mặc định không mã hóa database. Giới hạn request size, rate, token budget và thời gian chạy. Prompt injection từ tài liệu/email không được nâng quyền hay biến thành instruction. External embedding/LLM chỉ nhận dữ liệu được policy cho phép.

Forget: khóa truy xuất ngay, hủy jobs, xóa content/revisions, FTS/vector, links, cache và payload dẫn xuất liên quan; giữ audit tối thiểu không chứa nội dung nếu policy cho phép. Kiểm tra WAL, backup retention, snapshot và dữ liệu đã gửi provider. Không hứa xóa tức thì khỏi backup hoặc SSD; ghi rõ thời hạn purge. Restore phải áp dụng deletion ledger trước khi phục vụ. Người dùng có quyền export và yêu cầu xóa.

## 9. Librarian và Dreaming (giai đoạn 2)

Worker xử lý episode theo checkpoint, giới hạn batch và budget. Đọc dữ liệu theo namespace; trích xuất candidate có source; phát hiện trùng/mâu thuẫn; tạo proposal; curator duyệt hoặc policy tự duyệt trường hợp rủi ro thấp. Mọi proposal có base_revision để chống ghi đè đồng thời. Không tự thay đổi system prompt, permissions hoặc skills thực thi.

Trigger: mỗi 24h hoặc đủ 50 episode mới (giá trị cấu hình ban đầu). Retry idempotent theo batch ID; không đánh dấu episode đã xử lý trước khi proposal được commit. Reflection phải phân biệt quan sát, suy luận, bài học; không biến suy luận thành fact. Đo tỷ lệ proposal được chấp nhận, lỗi hợp nhất, chi phí mỗi batch.

## 10. Event bus (giai đoạn 2)

Transactional outbox dùng events.seq tăng dần. Event chỉ chứa ID, revision, kind, namespace, không chứa nội dung nhạy cảm. Consumer poll với cursor và ack sau xử lý; at-least-once, dedup theo event ID. Kiểm tra grant lúc subscribe và delivery. Khi thu hồi quyền, ngừng delivery ngay.

Events: memory.created, memory.updated, memory.retracted, memory.deleted, memory.indexed. Không mặc định đánh thức mọi Agent. Filter theo namespace/type, debounce, max hop, cooldown, correlation_id và causation_id để ngăn feedback loop. Retention theo checkpoint và thời hạn; consumer quá cũ phải resync. Scheduler của Agent nằm ngoài Memory OS.

## 11. Deployment và vận hành

Một service process + worker trên cùng host; volume bền vững cho DB. MCP stdio adapter có thể gọi HTTP local. Docker chạy non-root, healthcheck, graceful shutdown. Không mount DB chung giữa nhiều host. Backup qua SQLite Online Backup API, không copy file đang ghi một cách tùy tiện. Kiểm tra restore định kỳ; lưu manifest schema version và checksum. Mục tiêu ban đầu RPO 24h, RTO 1h; cần xác nhận với người dùng.

Metrics: request latency p50/p95, SQLITE_BUSY, queue depth, indexing lag, error rate, search hit rate, token/cost, database size, backup age. Logs structured, request_id, không log nội dung mặc định. Khi write queue đầy trả 429/503. Chuyển PostgreSQL khi contention hoặc yêu cầu multi-host thực sự vượt khả năng single-host, không theo số lượng Agent tùy ý.

## 12. Repository layout

```text
memory-os/
  pyproject.toml
  src/memory_os/
    domain/           # models, policy, contracts
    application/      # write, search, context, forget
    storage/          # SQLite repositories, migrations
    indexing/         # FTS, vector, embedding providers
    interfaces/       # REST, MCP, SDK
    workers/          # indexing, librarian, outbox
    observability/    # metrics, audit
  tests/
    unit/ integration/ security/ retrieval/ load/
  deploy/
  docs/
```

Repository interface tách storage khỏi business logic; dependency injection cho embedding, clock, auth, LLM. Config qua env và file không chứa secret. Migration và test fixtures phải versioned.

## 13. Roadmap và tiêu chí nghiệm thu

| Milestone | Deliverable | Điều kiện hoàn thành |
|---|---|---|
| M1 Core | SQLite, auth, namespace, CRUD, version, FTS | restart không mất dữ liệu; cross-tenant test pass |
| M2 Retrieval | sqlite-vec, hybrid, context, async index | search đúng revision, degraded mode hoạt động |
| M3 Interfaces | REST, MCP, SDK, docs | hai Agent khác framework chia sẻ memory có quyền |
| M4 Reliability | backup, purge, audit, load tests | restore, retry, crash và revoke tests pass |
| M5 Intelligence | librarian, dreaming, event bus | proposal có nguồn; không ghi đè hoặc loop ngoài policy |

M1–M4 là MVP production-oriented; M5 là mở rộng. Không cần xây graph traversal nâng cao trước khi đo nhu cầu.

Acceptance tests bắt buộc:
- Agent A ghi memory, Agent B có grant đọc được sau restart; Agent C không grant không đọc được qua bất kỳ interface nào.
- Hai writer sửa cùng revision: đúng một thành công, còn lại 409; retry cùng idempotency key không tạo bản ghi mới.
- Crash sau commit trước indexing: job được phục hồi; FTS vẫn trả dữ liệu; vector cũ không xuất hiện.
- Thu hồi quyền sau subscribe: không nhận event hoặc context mới.
- Xóa memory khi embedding đang chạy: worker không tái tạo nội dung đã xóa; backup restore áp dụng deletion ledger.
- Prompt injection trong memory không thay đổi quyền hoặc kích hoạt hành động tự động.
- Backup restore khôi phục revision và grant; kiểm tra integrity_check và foreign_key_check.
- Dreaming proposal dựa trên revision cũ không ghi đè revision mới; event replay không nhân đôi tác dụng.

Benchmark đề xuất: 100.000 memory, 10 client đồng thời, 5 writes/s; p95 CRUD dưới 200ms và search dưới 500ms không tính embedding/LLM network; Recall@10 >= 0.85 trên bộ câu hỏi có ground truth; zero unauthorized disclosure trong test suite. Đo trên phần cứng ghi rõ cấu hình; điều chỉnh mục tiêu theo kết quả. Không coi các số này là năng lực đã xác nhận.

## 14. Quyết định cần xác nhận trước triển khai

- Một người dùng hay SaaS nhiều tenant? Thiết kế đã dự phòng tenant nhưng chưa chọn mô hình vận hành.
- Agent nào cần kết nối đầu tiên? MCP client cụ thể quyết định integration test.
- Embedding local hay API? Cần cân bằng privacy, RAM, latency, tiếng Việt.
- Chính sách retention, dữ liệu nhạy cảm, quyền curator, RPO/RTO.
- Dung lượng, số client, tải ghi dự kiến và phần cứng.

Default đề xuất: single host, single tenant ban đầu nhưng schema tenant-aware, local embedding nếu dữ liệu riêng tư, explicit grants, global write qua proposal, không bật Dreaming tự động cho đến khi có eval.

## 15. Tài liệu tham chiếu để developer kiểm tra

- https://claude.com/fr/resources/articles/building-always-on-agents — cảm hứng kiến trúc always-on.
- https://www.sqlite.org/wal.html — WAL và concurrency.
- https://www.sqlite.org/fts5.html — full-text search.
- https://www.sqlite.org/backup.html — online backup.
- https://github.com/asg017/sqlite-vec — vector extension.
- https://modelcontextprotocol.io/ — MCP.

Đây là bản thiết kế đề xuất, chưa phải implementation hoặc API đã chạy. Cần xác minh version thư viện, khả năng prefilter của sqlite-vec, tương thích MCP client và benchmark trước khi khóa đặc tả triển khai.
