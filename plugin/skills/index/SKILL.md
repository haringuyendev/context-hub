---
name: index
description: Index repo hiện tại và nộp lên Context Hub, hoặc nộp một tài liệu đặc tả vào hub. Dùng khi dev nói "index repo", "nộp index", "cập nhật hub", "submit lên hub", khi hook post-commit báo lỗi trong .git/ctxhub.log, hoặc khi ai đó muốn đưa file đặc tả (.md, .txt, .docx, .pdf) lên hub.
---

# Index và nộp lên Context Hub

Thường không cần gọi tay: hook post-commit (do `ctxhub index setup` cài) đã chạy `run` rồi `submit` ở nền sau mỗi commit, log ở `.git/ctxhub.log`. Dùng skill này khi cần nộp ngay, nộp kèm tóm tắt viết tay, hoặc sửa lỗi lần nộp trước.

Lệnh `ctxhub` là binary Rust, có sẵn ở `${CLAUDE_PLUGIN_ROOT}/bin/ctxhub` (và `~/.local/bin/ctxhub` sau `ctxhub install plugin`). Không có lệnh này thì dừng và báo người dùng cài theo README của context_hub (`cd hub && cargo build --release`, rồi `hub/target/release/ctxhub install plugin`).

## Nộp index code: 4 bước

1. **Chạy engine** ở gốc repo:
   ```bash
   ctxhub index run
   ```
   Kết quả: `index.json.gz` và `index.meta.json` trong `~/.ctxhub/projects/<hash>/`, `submit` tự tìm thấy. Thêm `--full` nếu nghi cache sai.

2. **Viết tóm tắt** theo mẫu `templates/summary.md` của plugin (6 mục: Mã chức năng, Làm gì, Làm tới đâu, Còn gì, Theo đặc tả, Ticket), bằng ngôn ngữ nghiệp vụ, dựa trên `git log` của nhánh. Lưu vào một file tạm ngoài git, ví dụ `/tmp/ctxhub-summary.md`. Chỉ dựa trên commit/diff và việc đã làm; không trích nguyên văn hội thoại; không chép token, mật khẩu hay dữ liệu bệnh nhân. `submit` từ chối (thoát 2, in `quy-tắc:dòng`) nếu tóm tắt còn secret.

3. **Quét secret là việc của engine**: `run` tự che secret trong index; nếu còn secret thì thoát mã 2 và in `file:dòng quy-tắc`. Khi đó sửa code (bỏ secret khỏi repo hoặc thêm vào `exclude` trong `ctxhub.json`), không tự sửa file index.

4. **Nộp**:
   ```bash
   ctxhub index submit --summary /tmp/ctxhub-summary.md
   ```
   Không có `--summary` thì tóm tắt là tiêu đề commit HEAD kèm mã chức năng. Kết quả:
   - `submitted #<id> (replaced|divergent)`: xong.
   - `stale, bỏ qua`: hub đã có index mới hơn, không cần làm gì.
   - `submit thất bại: <mã> <lý do>` hoặc lỗi kết nối: báo nguyên văn cho người dùng. Thiếu token thì chạy `ctxhub index setup --token <token>` hoặc đặt `CTXHUB_TOKEN`; thiếu địa chỉ server thì đặt `CTXHUB_URL` hoặc `server_url` trong `ctxhub.json`.

## Nộp tài liệu đặc tả

Gọi tool MCP `hub_submit_document` của server `context-hub`:
- `project`: lấy từ `ctxhub.json` (hoặc hỏi `hub`).
- `filename`: tên file, phần mở rộng quyết định cách đọc (.md, .txt, .docx, .pdf).
- `content`: nội dung văn bản; với .docx/.pdf thì đọc file thành base64 và đặt `encoding: "base64"`.
- `note`: một câu mô tả tài liệu.

Tối đa 10MB. Server từ chối (422 `secret_found`) nếu tài liệu chứa secret: báo người dùng, không tự xóa nội dung.
