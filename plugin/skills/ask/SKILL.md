---
name: ask
description: Trả lời câu hỏi về dự án (tính năng, nghiệp vụ, API, bảng dữ liệu, ai làm gì, sửa chỗ này ảnh hưởng đâu, tiến độ) bằng dữ liệu của Context Hub. Dùng khi người dùng hỏi "tính năng M02F00720 làm gì", "màn hình kê đơn gọi API nào", "sửa X ảnh hưởng gì", "ai đang làm phần Y", "đặc tả nói gì về Z", hoặc nhắc tới hub.
---

# Hỏi Context Hub

Mọi câu trả lời phải dựa trên kết quả tool của MCP server `context-hub`, không dựa vào trí nhớ hay đoán.

## Cách gọi

Chỉ cần một tool đọc: `hub`, chọn `mode`. Câu về một tính năng → mode feature; "sửa X ảnh hưởng gì / X dùng ở đâu" → mode overview; gọi một lần trước khi tự nối nhiều mode hay grep. Bảng của tính năng là "có thể". Gọi `hub` trước khi tự tìm; truyền `head` (commit đang làm) để biết index còn tươi không (`staleness`).

- `feature` (`q` = mã hoặc tên tính năng): endpoint, hàm được gọi, luồng, bảng (có thể), file.
- `overview` (`q` = symbol, đường dẫn file hoặc file:dòng): nơi gọi, symbol liền kề, route/luồng/repo khác bị ảnh hưởng, rủi ro, thay đổi gần đây, ghi chú.
- `find` (`q`): tính năng, luồng, tài liệu, commit, ghi chú, symbol khớp câu hỏi. Không tự bịa mã tính năng.
- `symbol` (`q`): một class/hàm. Nếu `reason: "ambiguous"` thì gọi lại với tên đầy đủ trong `candidates`.
- `impact` (`q`, `head`): sửa một class/hàm thì ảnh hưởng đâu.
- `changes` (`q`): ai làm gì, khi nào (câu hỏi về tiến độ); `q` là mã tính năng nếu muốn thu hẹp.
- `recall`: việc cũ của các phiên làm việc (dev/admin).
- `get` (`ref`): đọc nội dung gốc phía sau một `ref` lấy từ kết quả khác, trước khi trích dẫn chi tiết.

Mỗi câu trả lời tối đa vài KB. Kết quả có `more` nghĩa là còn nữa: gọi lại đúng `more` (`cursor`) để lấy phần sau, hoặc thu hẹp câu hỏi. Khi dùng dữ liệu code, nêu index lấy từ commit nào, ngày nào.

## Output lớn và phiên dài

- Lệnh hay đọc file ra output lớn (build, test, log, file dữ liệu): chạy bằng `hub_exec` (một lệnh) hoặc `hub_batch` (nhiều lệnh), chỉ đoạn liên quan trả về ngữ cảnh.
- `sửa X ảnh hưởng gì`: gọi `hub` mode `overview` trước; chỉ viết script `hub_exec` khi overview chưa đủ. Tra cứu nhiều bước khác (lần từ endpoint → handler → nơi gọi): viết MỘT script `hub_exec` (`language: "javascript"`) nối các lệnh `hub.*` (`hub.find`, `hub.symbol`, `hub.impact`, `hub.search`, `hub.read`, `hub.fetch`), chỉ `console.log` phần tóm tắt cần; kết quả trung gian không vào ngữ cảnh. Kết quả dùng lại thì `await hub.save(tên, giá trị)`. Lượt sau xem `hub_resume`, mục "Đã lưu", trước, có thì `await hub.load(tên)` thay vì tra lại (`hub.list()` liệt kê). Trong script hub chỉ đọc, không ghi lên hub. Mỗi lệnh `hub.find`, `hub.symbol`, `hub.impact` chờ tối đa 5 s và trả một trang khoảng 4 KB; cần nhiều hơn thì thu hẹp `q` rồi gọi lại với `q` hẹp hơn.
- Tra lại output đã lưu và code của repo: `hub_find_output` (kho + code), không chạy lại lệnh.
- Sau khi ngữ cảnh bị nén: `hub_resume` để lấy lại việc đang làm.

Ví dụ (sửa `OrderService` ảnh hưởng gì):

```javascript
const s = await hub.symbol("OrderService");
const imp = await hub.impact("OrderService");
console.log(JSON.stringify(imp).slice(0, 1500));
const empty = !imp || (Array.isArray(imp.items) && imp.items.length === 0);
if (!empty && !imp.candidates) await hub.save("impact-orderservice", { s, imp });
else console.log("hub chưa có thông tin này hoặc tên chưa rõ, không lưu");
```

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
