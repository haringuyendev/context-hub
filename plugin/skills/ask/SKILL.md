---
name: ask
description: Trả lời câu hỏi về dự án (tính năng, nghiệp vụ, API, bảng dữ liệu, ai làm gì, sửa chỗ này ảnh hưởng đâu, tiến độ) bằng dữ liệu của Context Hub. Dùng khi người dùng hỏi "tính năng M02F00720 làm gì", "màn hình kê đơn gọi API nào", "sửa X ảnh hưởng gì", "ai đang làm phần Y", "đặc tả nói gì về Z", hoặc nhắc tới hub.
---

# Hỏi Context Hub

Mọi câu trả lời phải dựa trên kết quả tool của MCP server `context-hub`, không dựa vào trí nhớ hay đoán.

## Thứ tự gọi tool

1. `hub_features` (kèm `project`; không biết project thì gọi `hub_projects` trước): tìm mã tính năng khớp câu hỏi. Không tự bịa mã tính năng.
2. `hub_search`: tìm toàn văn trong tài liệu, tính năng, symbol, commit, ghi chú khi câu hỏi không có mã rõ ràng hoặc cần thêm ngữ cảnh.
3. Đào sâu theo loại câu hỏi:
   - `hub_feature`: mọi thứ về một mã tính năng (endpoint, handler, entity, tài liệu, commit).
   - `hub_symbol`: một class/hàm. Nếu `reason: "ambiguous"` thì gọi lại với tên đầy đủ trong `candidates`.
   - `hub_impact`: sửa một class/hàm thì ảnh hưởng đâu.
   - `hub_timeline`: ai làm gì, khi nào (câu hỏi về tiến độ).
4. `hub_get`: đọc nội dung gốc phía sau một `ref` (lấy từ kết quả tool khác) trước khi trích dẫn chi tiết; dài thì dùng `from_line`.

Mỗi câu trả lời của tool tối đa khoảng 4 KB. Kết quả có `more` nghĩa là còn nữa: gọi lại đúng `more` (`cursor`) để lấy phần sau, hoặc thu hẹp câu hỏi. `hub_feature` có `section` để xem chi tiết một mục.

Khi dùng dữ liệu code, nêu index lấy từ commit nào, ngày nào (xem `hub_state`).

## Định dạng trả lời

Trả lời bằng tiếng Việt, đúng ba mục:

**Kết luận**: câu trả lời ngắn gọn cho câu hỏi.

**Nguồn**: mỗi ý một nguồn (repo, file, dòng, commit hoặc tài liệu) lấy từ trường `at` (hoặc `source`) của kết quả tool.

**Gợi ý task cho dev**: việc dev nên làm tiếp nếu có (bắt buộc khi người hỏi là BA hoặc PO).

## Quy tắc

- Người hỏi là BA/PO: dùng ngôn ngữ nghiệp vụ dễ hiểu cho người không đọc code; tên file, tên hàm chỉ ghi trong mục Nguồn. Người hỏi là dev: được nêu trực tiếp tên code.
- Tool trả về rỗng (`items: []` kèm `reason`): nói rõ "hub chưa có thông tin này", không đoán.
- Kết quả có `resolution: by-name` nghĩa là "có thể" liên quan hoặc bị ảnh hưởng, không phải "chắc chắn"; ghi rõ chữ "có thể" trong câu trả lời.
- Không trích token, mật khẩu hay chuỗi kết nối dù thấy trong kết quả.
