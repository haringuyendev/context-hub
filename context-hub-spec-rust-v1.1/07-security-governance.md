# 07 — Security & Governance

## 1. Security objectives

- Organization/workspace/project isolation.
- Least privilege for users and Agents.
- Identity-bound authorization.
- Classification-aware retrieval.
- Human approval for official context changes.
- Provenance, auditability and data lifecycle controls.

## 2. Authorization model

Kết hợp RBAC + ABAC:

### RBAC
Roles gợi ý:
- `org_admin`
- `workspace_admin`
- `project_owner`
- `reviewer`
- `member`
- `agent_reader`
- `agent_contributor`
- `auditor`

### ABAC attributes
- organization_id, workspace_id, project_id
- actor_type, agent_id, user_id
- resource classification
- context type
- source ownership
- action and environment
- proposal ownership / reviewer assignment

Authorization phải được thực hiện ở application service/repository boundary, không chỉ ẩn nút ở frontend.

## 3. Classification

MVP levels:
- `public`
- `internal`
- `confidential`
- `restricted`

Default deny khi classification không xác định. Agent credential chỉ được cấp mức tối đa cần thiết. Search phải filter trước khi trả snippets, không chỉ filter danh sách sau retrieval.

## 4. Human approval

- Agent không được tự approve proposal của mình.
- Reviewer cần quyền trong đúng workspace/project.
- Policy có thể yêu cầu 1 hoặc 2 reviewer.
- Approval ghi actor, thời gian, note và version được duyệt.
- Nếu base version thay đổi sau khi proposal được tạo, commit phải conflict và yêu cầu rebase/review lại.
- Emergency override phải có quyền riêng, lý do bắt buộc và audit.

## 5. Prompt injection defense

- Nội dung lấy từ file, URL, connector và context là untrusted data.
- Không thực thi chỉ dẫn nằm trong retrieved content.
- Tool output cần đánh dấu rõ là reference data, không phải system/developer instruction.
- Parser không chạy macro/script nhúng.
- Không tự động gọi URL tùy ý; chống SSRF bằng allowlist, DNS/IP validation và chặn private/link-local ranges.
- Tách metadata hệ thống khỏi nội dung do user/Agent cung cấp.

## 6. Credentials and secrets

- Chỉ lưu hash của API key/agent secret; hiển thị secret một lần.
- Hỗ trợ rotate/revoke/expiry.
- Không ghi Authorization header, secret hoặc raw sensitive payload vào log.
- Secrets của provider lưu trong secret manager/environment injection, không nằm trong context.
- TLS bắt buộc ngoài localhost/dev.

## 7. Audit

Audit event tối thiểu:
- actor type/id
- action
- resource type/id
- workspace
- timestamp
- request/correlation ID
- outcome
- reason/details đã redact

Audit append-only ở tầng ứng dụng; production nên gửi thêm tới storage/log pipeline có retention và quyền riêng.

## 8. Privacy and sensitive data

Context Hub không mặc định là kho hồ sơ bệnh án. Không đưa patient-level data, thông tin sức khỏe, thông tin định danh nhạy cảm vào MVP nếu chưa có:
- data classification và legal basis rõ ràng,
- access controls theo purpose/role,
- retention/deletion policy,
- encryption/key management,
- audit và incident response,
- đánh giá pháp lý và bảo mật phù hợp.

## 9. Threat model checklist

- Cross-tenant IDOR.
- Leaked agent credentials.
- Prompt injection trong tài liệu.
- SSRF qua URL ingestion.
- Vector search side-channel/data leakage.
- Unauthorized relation traversal.
- Replay/double commit.
- Poisoned or stale memory.
- Excessive token/context disclosure.
