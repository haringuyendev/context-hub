# Intent: Context Hub hợp nhất (trí nhớ, tiết kiệm token, index code trong một công cụ)
Author: Hai (chủ repo). Status: accepted (Hai, 2026-11-18). Source: idea.

## Problem
Lời anh Hai (2026-11-18):
- context-mode và deja "giúp giảm token sử dụng cho agents vì nó giúp agents chỉ lấy các thông tin cần thiết/đủ thôi, tránh lan man, tốn token. Nhưng vấn đề là khi cần sử dụng lại phần trước đó mà agents đã làm thì agents lại phải đi quét lại."
- "Nếu không có context hub thì có thể tùy vào độ reasoning của các model mà codex cùng claude code có thể trả lời 2 kiểu khác nhau nếu để chúng tự tìm kiếm và trả lời."
- Hiện phải cài nhiều công cụ rời (Context Hub, context-mode, deja, gitnexus) trên mỗi máy; mỗi công cụ giữ một phần trí nhớ riêng.

Số đo ngày 2026-11-17 và 2026-11-18 trên máy anh Hai (mỗi câu chạy một lần):
- Claude Code (Sonnet 5.5) ở `~/MedViet`, 5 câu hỏi giống nhau, mỗi lần chỉ bật một công cụ: không công cụ 290 giây / $0,40; Context Hub 140 giây / $0,49; context-mode 257 giây / $0,40; deja 323 giây / $0,40. Không công cụ nào giảm được chi phí.
- Codex thật với Context Hub, câu "API kê đơn ở his-server": 729 nghìn token đầu vào cộng dồn và 40 lần gọi hub, so với 431 nghìn khi Codex tự grep. Bật hub làm câu hỏi về code tốn hơn.
- Với câu hỏi API, Claude Code không gọi hub lần nào dù hub có sẵn dữ liệu; nó tự grep.

## Proposed outcome
- Một agent đã tìm ra điều gì về code hay nghiệp vụ thì agent khác, hôm khác, model khác dùng lại được mà không quét lại. Lời anh Hai: "codex cũng trả lời với thông tin tương tự và hiểu được là chỗ đó đang là như thế nào."
- Hub "chỉ cung cấp thông tin đã có, codex sẽ từ đó biết check ở những chỗ nào": hub đưa thông tin đã có kèm nơi nó được tìm ra; agent kiểm lại đúng chỗ, không quét lại toàn bộ.
- Hub nhớ cả diễn biến phiên làm việc (đã thử gì, vì sao bỏ, chuyển sang cách nào), không chỉ kết quả cuối (anh Hai: "CÓ!").
- Hub có khả năng giảm token như context-mode và deja: agent chỉ nhận thông tin cần và đủ.
- Index code của hub được làm lại sau khi tham khảo cách gitnexus làm (anh Hai: "check giúp anh bên gitnexus đang làm kiểu gì rồi mình có thể tham khảo triển khai cho context hub").
- Anh Hai "không cần phải cài context mode hay deja nữa, khi chuyển sang máy khác anh chỉ cần đem context hub qua là xong": mang cả công cụ lẫn toàn bộ trí nhớ (diễn biến phiên, ghi chú, tri thức, index code).
- Cách làm: "không phải copy mà mình sẽ check repo gốc rồi hiểu nghiệp vụ rồi sau đó làm 1 bản tối ưu hóa hơn."

Giả định của Claude (chưa phải lời anh Hai):
- "Thành công" đo được bằng bộ câu hỏi benchmark đã dùng: với cùng câu hỏi, có hub phải rẻ hơn và nhanh hơn không có hub, và hai agent khác nhau cho câu trả lời khớp nhau về nội dung.
- Sau khi xong, gitnexus cũng không cần cài nữa (anh Hai mới nói rõ điều này cho context-mode và deja).
- Mỗi mục hub lưu mang theo nguồn (file, commit, thời điểm) để agent biết kiểm ở đâu.

## Affected users and systems
- Người dùng: anh Hai, trên một hoặc nhiều máy. Về sau: dev và BA của MedViet (chưa làm lần này).
- Agent: Claude Code, Codex CLI, Antigravity (`agy`).
- Hệ thống: Context Hub hiện tại (server Bun + Hono + SQLite, `engine/`, `plugin/`, gói `codex/`, `antigravity/`); 23 repo của MedViet đã ghi danh trên máy anh Hai; dữ liệu đang nằm trong deja, context-mode và gitnexus trên máy đó.
- Công cụ được nghiên cứu, không sửa: context-mode, deja, gitnexus.

## Constraints
- Không chép mã của context-mode, deja, gitnexus: đọc repo gốc để hiểu việc chúng giải quyết, rồi viết lại. Giấy phép của từng công cụ phải được xem trước khi nghiên cứu mã.
- Lần này hub vẫn chạy trên máy anh Hai. Máy chủ dùng chung là việc sau (anh Hai: "tạm thời hiện tại chưa làm"), nhưng thiết kế không được chặn đường đó: nhiều agent trên nhiều máy, dev và BA cùng đọc và ghi, "không bị lệch context hay conflict lẫn nhau".
- Luật hiện có của repo vẫn giữ: token chỉ lưu dạng hash; log ghi kích thước, không ghi nội dung; che dòng có mật khẩu, API key, chuỗi kết nối; không lấy gì từ `.env`, chứng chỉ, dữ liệu bệnh nhân mẫu. Diễn biến phiên chứa gần như mọi thứ người dùng gõ và agent đọc, nên các luật này áp dụng cho nó trước khi lưu.
- Hook không được làm chậm hay chặn phiên của agent (ngưỡng hiện có: p95 dưới 300 ms, hook thoát im lặng khi lỗi).
- Context Hub hướng tới mã nguồn mở và có giấy phép riêng (anh Hai, 2026-11-18: "context-hub anh cũng hướng tới Opensource và cấp giấy phép"). Hệ quả: mã viết ra phải là của mình, không lẫn mã từ công cụ có giấy phép hạn chế; repo không được chứa dữ liệu riêng của MedViet hay của anh Hai.
- gitnexus hiện được anh Hai dùng cho cá nhân, chưa đưa vào thương mại (anh Hai, 2026-11-18).
- Chưa có deadline.

## Open questions
- Repo gốc và giấy phép (tra ngày 2026-11-18 qua metadata công khai, chưa đọc mã):
  - deja đang cài trên máy anh Hai là bản 0.16.7 của `github.com/vshulcz/deja-vu` (Go, MIT; bản mới nhất v0.24.2). Repo anh Hai gửi, `github.com/acoyfellow/deja` (TypeScript, MIT), là một dự án khác trùng tên. Anh Hai đã chốt (2026-11-18): nghiên cứu bản đang cài trên máy, tức `vshulcz/deja-vu`.
  - context-mode: `github.com/mksglu/context-mode`, giấy phép Elastic-2.0 (xem được mã, có điều kiện sử dụng).
  - gitnexus: `github.com/abhigyanpatwari/GitNexus`, giấy phép PolyForm-Noncommercial-1.0.0 (chỉ cho dùng phi thương mại). Anh Hai đã trả lời: đang dùng cho cá nhân.
- Context Hub sẽ dùng giấy phép nào khi mở mã nguồn, và trong repo hiện có gì phải gỡ trước khi công khai (quy ước riêng của `his-server` trong `engine/`, tên và ví dụ lấy từ MedViet trong test và tài liệu)?
  - Với hai giấy phép sau, "không chép mã" là ràng buộc bắt buộc, không chỉ là mong muốn.
- Ba công cụ kia làm chính xác những gì, phần nào đáng mang sang, phần nào bỏ? Cần một lượt nghiên cứu từng công cụ trước khi viết spec.
- "Diễn biến phiên" lưu ở mức nào: nguyên văn, hay bản rút gọn có cấu trúc (đã thử, vì sao bỏ, kết quả)? Nguyên văn thì đầy đủ nhưng nặng và nhạy cảm hơn.
- Thông tin agent tự tìm ra được ghi vào hub tự động hay agent phải chủ động ghi? Ai chịu trách nhiệm khi nó sai?
- Làm sao để agent chọn hub trước khi tự grep? Số đo cho thấy hiện nó không chọn.
- Index code: hiện chỉ repo C# theo quy ước `his-server` có cấu trúc; các repo TypeScript và backend khác thì sao?
- Mang trí nhớ sang máy khác bằng cách nào: một file xuất/nhập, hay đồng bộ? Có nhập lại lịch sử đang nằm trong deja không?
- Quan hệ với bản Rust + PostgreSQL (nhánh `change/context-hub-rust`, chưa merge) và với change `2026-11-16-agent-memory-hub` (còn Task 15 chờ thử thật): đóng trước, hay gộp?
- Phạm vi quá lớn cho một change: chia thành mấy change, theo thứ tự nào?
