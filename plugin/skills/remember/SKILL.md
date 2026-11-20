---
name: remember
description: Ghi một mục tri thức dùng lâu dài (quyết định, quy ước, sự thật, hướng dẫn) vào Context Hub bằng hub_submit. Dùng khi người dùng nói "ghi lại quyết định này", "nhớ quy ước này", "lưu lại điều này cho các phiên sau", "remember this decision", "remember this convention", khi phiên vừa chốt một quyết định hoặc quy ước, hoặc khi hook dừng lượt nhắc ghi mục tri thức. Cũng dùng để thay thế hoặc cho nghỉ một mục đã có.
---

# Mục tri thức

Mục tri thức là điều còn đúng qua nhiều phiên: phiên sau thấy tiêu đề trong khối Context Hub đầu phiên, thấy dòng đầu khi đọc file được tham chiếu, và thấy nội dung khi prompt nhắc tới. Việc đang làm dở của phiên này thì viết vào ghi chú làm việc (skill note), không ghi thành mục tri thức.

## Chọn loại

- `decision`: quyết định đã chốt, kèm lý do (ví dụ: dùng PostgreSQL cho báo cáo vì ...).
- `convention`: quy ước cả nhóm theo (đặt tên, cấu trúc thư mục, cách viết test).
- `fact`: sự thật về hệ thống mà đọc code không thấy ngay (bảng nào lưu giờ UTC, dịch vụ nào gọi ngoài).
- `guide`: các bước làm một việc lặp lại (chạy cục bộ, thêm một tính năng mới).

## Cách ghi

Gọi tool MCP `hub_submit` với:

```json
{
  "kind": "knowledge",
  "project": "<project trong khối Context Hub>",
  "knowledge": {
    "repo": "<repo, bỏ trống nếu áp dụng cho cả project>",
    "key": "khoa-ngan-gach-ngang",
    "kind": "decision",
    "title": "Tiêu đề một dòng",
    "body": "Nội dung: điều gì, vì sao, áp dụng ở đâu",
    "refs": { "files": ["src/duong/dan.cs"], "features": [], "tickets": [] },
    "agent": "<id của agent đang ghi>"
  }
}
```

1. `project` và `repo` lấy từ dòng đầu khối Context Hub (`# Context Hub: <project>/<repo>`). Phạm vi repo: chỉ đúng với repo đó. Phạm vi project: bỏ `repo` khi điều đó đúng với mọi repo trong project.
2. `key`: ngắn, chữ thường không dấu, số và gạch ngang, tối đa 64 ký tự (ví dụ `dung-utc-cho-thoi-gian`). Bỏ trống thì hub tự sinh từ tiêu đề. Gửi lại cùng `key` trong cùng phạm vi là ghi phiên bản mới của mục đó.
3. `title`: một dòng, tối đa 200 ký tự. `body`: tối đa 2.000 ký tự, viết ngắn, đúng việc.
4. `refs.files`: đường dẫn tương đối trong repo của các file mục này nói tới; nhờ đó gợi ý theo file hiện mục này và có dấu cũ/mới khi file đổi.
5. `agent` (tuỳ chọn): id của agent đang ghi, ví dụ với Claude Code là `claude-code`; chỉ để biết ai ghi, không dùng để lọc.
6. Không trích nguyên văn hội thoại với người dùng: viết lại thành câu khẳng định.
7. Không chép token, mật khẩu, chuỗi kết nối, nội dung `.env` hay chứng chỉ, và không đưa dữ liệu bệnh nhân vào.

## Thay thế và cho nghỉ

- Sửa nội dung một mục: gửi lại cùng `key`, cùng phạm vi, với tiêu đề và nội dung mới. Bản cũ vẫn đọc được trong lịch sử (`hub` mode `get`).
- Thay bằng một mục khác: gửi mục mới với `"supersedes": "<key cũ>"`; mục cũ chuyển sang trạng thái bị thay thế và không còn hiện ở các phiên sau.
- Cho nghỉ một mục không còn đúng: gửi lại cùng `key` với `"status": "retired"` (vẫn phải có `kind`, `title`, `body`).
- Đưa một mục đã nghỉ trở lại: gửi lại cùng `key` với `"status": "active"`.

Hub trả `key_exists` khi `key` bỏ trống mà tiêu đề sinh ra trùng khoá của một mục khác: đặt `key` riêng rồi gửi lại.
