# Intent: Context hub dùng chung cho mọi agent, model, user, máy
Author: Hai (owner). Status: accepted (Hai, 2026-10-27). Source: idea.

## Problem
PO và BA không biết gì về code, không có GitLab/GitHub. Mỗi lần ra tính năng mới, BA dựa trên tài liệu cũ hoặc chat với agent để lên đặc tả triển khai. Dev nhận tài liệu lại phải brainstorm với agent; trong quá trình đó nếu phát hiện tính năng đã có rồi, hoặc ảnh hưởng tới luồng khác, hoặc chỉ cần nâng cấp cái có sẵn, thì phải hỏi lại BA, BA update tài liệu, rồi brainstorm lại với agent thêm nhiều vòng nữa.

Một BA quản lý một tính năng. Hôm BA nghỉ hoặc không có mặt thì tính năng đó coi như bị delay.

Hiện trạng kỹ thuật (ghi nhận của agent, không phải lời anh Hai): repo `context_hub` đã có v0.1 chạy local gồm store markdown trong git, CLI, MCP stdio/HTTP, REST; chưa có remote, chưa ai ngoài máy anh Hai dùng được.

## Proposed outcome
Một bộ plugin. BA, dev hay bất cứ ai join vào hệ thống chỉ cần cài plugin cho agent của họ là có được context của dự án.

BA muốn triển khai gì hay gặp lỗi gì thì tự check được trong hub (tính năng đã có chưa, ảnh hưởng luồng nào, chỉ cần nâng cấp hay làm mới), rồi lên task cho dev sửa nhanh hơn, đỡ lặp đi lặp lại. Dev bắt đầu được mà không cần BA có mặt.

Hub được nuôi bằng hai nguồn: tự nhập từ Drive, Lark, Jira; và đồng bộ code từ GitLab.

Một MCP server chạy trên VPS của công ty, lưu knowledge source dùng chung cho BA, PO, dev. BA khi làm tính năng mới hay cần tìm bug chỉ cần hỏi, agent đi tìm nguyên nhân bằng knowledge source. Dev A nghỉ thì dev B làm tiếp mà không cần ai cung cấp thêm gì.

Bộ plugin có một skill `index` để nộp tài liệu lên knowledge source chung: BA nộp đặc tả, dev nộp tóm tắt phiên làm việc, pipeline nộp từ Drive/Lark/Jira/GitLab. Mọi người đọc; ghi chỉ qua cửa này.

Hub là một kho tri thức của toàn bộ dự án. Nó index được source code giống kiểu GitNexus (cấu trúc, luồng gọi, phụ thuộc, ảnh hưởng khi đổi), để BA hoặc PO hỏi "tính năng này có chưa" hay "nguyên nhân bug này" mà không phải tự đọc source. BA và dev đều truy cập qua một MCP server duy nhất, server trả lời từ cả tài liệu lẫn code đã index.

## Affected users and systems
- BA, PO: dùng Claude Desktop. Plugin phải cài được vào Claude Desktop (giả định của agent: MCP remote qua HTTP).
- Dev: dùng Claude Code, Codex và các agent CLI khác.
- Người mới join hệ thống: bất kỳ ai, bất kỳ agent nào.
- Nguồn tài liệu: Google Drive, Lark, Jira.
- Nguồn code: GitLab.
- Repo `context_hub` (v0.1 hiện có).

## Constraints
- Plugin phía người dùng chỉ đọc context, không sửa trực tiếp nội dung hub. Cách duy nhất đưa nội dung vào là nộp qua skill `index` (người dùng) hoặc pipeline tự nhập (Drive/Lark/Jira/GitLab). Hub tự xếp tài liệu được nộp vào kho chung.
- Hub chạy trên VPS của công ty.
- Deadline: chưa có, càng sớm càng tốt.
- Công nghệ: chưa chốt, cần agent tư vấn ở bước spec.
- Giả định của agent, cần xác nhận: MedViet làm y tế, dữ liệu bệnh nhân không được vào hub; hub chỉ chứa đặc tả, quyết định, trạng thái dự án.

## Open questions
- Skill `index` nhận gì: file markdown/PDF/Docx, link Drive/Lark, hay cả tóm tắt do agent tự viết? Có duyệt trước khi vào kho chung không, hay vào thẳng?
- Khi hai người nộp tài liệu mâu thuẫn nhau (hoặc tài liệu cũ hơn code), hub xử lý thế nào: giữ cả hai kèm ngày, hay cái mới ghi đè?
- VPS ở mạng nội bộ hay public? Ai vận hành, backup thế nào?
- "Tự nhập từ Drive/Lark/Jira": nhập toàn bộ hay theo thư mục/project/label được chỉ định? Tần suất bao lâu một lần?
- Index code kiểu GitNexus: dùng GitNexus trực tiếp làm engine, hay tự xây index tương đương? Index theo repo nào trước, re-index khi nào (mỗi push, mỗi ngày)?
- Code đã index có thể lộ secret, config môi trường, dữ liệu mẫu. Lọc gì trước khi cho MCP server trả ra cho BA/PO?
- Ngoài index code, hub có cần sinh thêm tài liệu nghiệp vụ tự động (danh mục tính năng, sơ đồ luồng) để BA đọc trực tiếp, hay chỉ trả lời qua hỏi đáp?
- Xác thực người dùng plugin bằng gì (token chung, tài khoản Lark, tài khoản riêng)?
- Khi tài liệu Drive và code GitLab mâu thuẫn nhau, hub tin bên nào?
