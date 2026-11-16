# 01 — Product Requirements

## 1. Product vision

Xây dựng một Context Hub độc lập với Agent Framework, cung cấp một nguồn ngữ cảnh dùng chung, có quản trị cho nhiều Agent và nhiều ứng dụng. Agent mới có thể sử dụng tri thức hiện hữu ngay khi được cấp quyền, không cần khởi tạo một long-term memory riêng.

## 2. Personas

- **Organization Admin:** quản lý tổ chức, workspace, thành viên, policy.
- **Project Owner:** quản lý context trong phạm vi project, chỉ định reviewer.
- **Human Reviewer:** xem xét, yêu cầu chỉnh sửa, approve/reject proposal.
- **Agent:** đọc context theo quyền; tạo proposal; kiểm tra trạng thái proposal.
- **Developer / Operator:** tích hợp API/MCP, theo dõi ingestion và vận hành.

## 3. Functional requirements

### FR-01 — Multi-tenancy
- Có Organization → Workspace → Project.
- Mỗi context item thuộc một workspace và có thể gắn project.
- Mọi truy vấn phải giới hạn tenant ở backend; không tin tenant ID do Agent tự khai báo nếu identity không có quyền.

### FR-02 — Context lifecycle
- Hỗ trợ loại: `knowledge`, `memory`, `decision`, `entity`, `fact`.
- Trạng thái item: `draft`, `active`, `superseded`, `archived`.
- Mỗi lần chỉnh sửa tạo version bất biến.
- Có effective date, expiry date (optional), confidence và classification.

### FR-03 — Source & provenance
- Hỗ trợ file upload, URL connector và nội dung nhập trực tiếp.
- Lưu checksum, source type, owner, version, ingestion status.
- Context được trích xuất phải giữ source reference và vị trí trích dẫn (page/section/offset nếu có).

### FR-04 — Retrieval
- Tìm kiếm theo keyword, semantic, loại context, project, thời gian, trạng thái và classification.
- Hybrid retrieval kết hợp PostgreSQL full-text search và pgvector.
- Có thể trả về related context qua relationships.
- Kết quả phải trả provenance và lý do phù hợp ở mức giải thích được.

### FR-05 — Context Bundle
- Agent có thể yêu cầu bundle theo mục tiêu/task.
- Bundle có token budget, deduplication, priority, freshness và source citations.
- Không trả dữ liệu vượt quyền hoặc classification.

### FR-06 — Proposal & approval
- Agent chỉ được `propose` tạo mới/cập nhật/archived context.
- Human reviewer có thể approve, reject hoặc request changes.
- Chỉ proposal được approve mới được commit thành version chính thức.
- Commit phải atomic và idempotent.

### FR-07 — Decisions
- Lưu quyết định, bối cảnh, lựa chọn, lý do, người quyết định, ngày hiệu lực, trạng thái.
- Quyết định mới có thể supersede quyết định cũ nhưng không xóa lịch sử.

### FR-08 — Relationships
- Liên kết context item với item khác bằng typed edges.
- Ví dụ: `supports`, `contradicts`, `supersedes`, `derived_from`, `belongs_to`, `mentions`.
- Kiểm soát quyền khi traversing; không để relation làm lộ item ngoài phạm vi.

### FR-09 — Audit
- Ghi lại actor, action, resource, timestamp, request ID và outcome.
- Audit log append-only; không cho Agent sửa/xóa.

### FR-10 — Integration
- REST API là contract chính.
- MCP server cung cấp tools cho Agent.
- Skills là tài liệu hướng dẫn Agent; không phải nơi lưu trữ canonical data.

## 4. Non-functional requirements

- Tenant isolation ở mọi query.
- TLS khi truyền; mã hóa disk/object storage ở hạ tầng.
- API pagination, rate limit và request size limit.
- Idempotency cho mutation và job processing.
- Structured logs, metrics, tracing.
- Backup/restore có kiểm thử.
- Có thể scale API, MCP và worker độc lập.
- Không yêu cầu một Agent framework cụ thể.

## 5. MVP user journeys

### Journey A — Agent tìm hiểu project
1. Agent gọi `search_context`.
2. Hub xác thực identity, tenant, scope và policy.
3. Hub truy xuất hybrid, lọc quyền, trả citations.
4. Agent gọi `get_context_bundle` để lấy context gọn cho task.

### Journey B — Agent đề xuất cập nhật
1. Agent gọi `propose_context`.
2. Hub tạo proposal `pending`.
3. Reviewer xem diff, nguồn và tác động.
4. Reviewer approve.
5. Hub commit version mới, cập nhật index/outbox và audit.

### Journey C — Nạp tài liệu
1. User đăng ký source/upload file.
2. Worker kiểm tra file, checksum, parse, chunk.
3. Worker tạo embeddings và index.
4. Context items/chunks được tạo ở trạng thái phù hợp.
5. Reviewer duyệt trước khi chuyển sang `active` nếu policy yêu cầu.

## 6. Out of scope

- Agent orchestration/runtime.
- Thực thi tool nghiệp vụ thay Agent.
- Tự động đưa ra quyết định thay người dùng.
- Lưu trữ credentials hoặc secrets dạng plaintext.
- Dùng Context Hub làm hồ sơ bệnh án hoặc kho dữ liệu bệnh nhân trong MVP.
