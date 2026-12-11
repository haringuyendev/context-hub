# Plan M3 Interfaces

> **For agentic workers:** REQUIRED SUB-SKILL: Use ai-native-sdlc:build (recommended) or ai-native-sdlc:run to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Tick each step's checkbox in this file as it completes; log each session in progress.md.

**Trạng thái** — Hai duyệt ngày 2026-12-11. Code đã kiểm chứng ở `9ee0cec`. Nghiệm thu J1–J3 với hai phiên Claude Code đạt trên macOS ngày 2026-12-11 (`acceptance-m3.md`).

**Mục tiêu** — Dùng Memory OS qua REST và MCP. Claude Code tự nạp ngữ cảnh vào đầu phiên và mỗi prompt, rồi nhắc lưu episode khi kết thúc phiên có sửa file.

## Global Constraints

- REST và MCP cùng gọi `MemoryService`. Actor lấy từ bearer token. Kiểm tra quyền trên từng request, kể cả sau khi thu hồi grant giữa phiên.
- Server chỉ bind loopback. Hook và stdio bridge dùng client HTTP, không mở SQLite. Dữ liệu hook đưa vào phiên phải giữ phần bọc trích dẫn của M2.
- M3 mở các tính năng M1/M2 qua giao diện. Tool `memory_forget` chỉ được đăng ký khi M4 triển khai xóa và principal có capability delete. Đọc event và subscription thuộc M5.

## Review Focus

- Cùng một principal nhận chính sách và mã lỗi nhất quán qua REST, HTTP MCP và stdio. Client không có grant không đọc được nội dung, cạnh hoặc metadata.
- Hook dùng thời hạn ngắn kể cả khi server tắt. Nhiều hook đồng thời không chạy nhiều writer cho một DB.
- Hai repo trùng tên có namespace nhất quán theo đường dẫn gốc. Hai phiên Claude Code dùng token riêng. Cấu hình cài đặt giữ các mục không thuộc Memory OS.

## Tasks

### Task 1: Hoàn thiện REST cho tính năng M2

- [x] **Step 1: Chốt contract** cho browse, summary, entity, traverse, context và graph writes. Dùng kiểu dữ liệu service, cursor mờ và envelope lỗi M1. Định nghĩa rõ cách duyệt candidate và proposal từ admin.
- [x] **Step 2: Cài đặt** route và request validation trong `mos-server`, gọi `MemoryService`. Cập nhật contract và các request kiểm tra.
- [x] **Step 3: Kiểm tra** J4 và J7 qua HTTP, gồm đường đọc sau revoke và đường ghi yêu cầu đúng capability.

### Task 2: MCP Streamable HTTP và stdio

- [x] **Step 1: Chốt contract** tên tool và schema tham số theo spec. Kiểm tài liệu protocol hiện hành và hỗ trợ client Claude Code.
- [x] **Step 2: Cài đặt** `/mcp` local và `mos bridge` stdio. Dùng chung service. Tách token client khỏi nội dung tool và giữ stdout của bridge cho MCP.
- [x] **Step 3: Kiểm tra** initialize, tools/list, tool calls, phản hồi lỗi và cô lập hai token. Client không grant dùng được giao thức nhưng nhận 404 hoặc kết quả rỗng từ đường đọc.

### Task 3: Lõi hook, adapter Claude Code và installer

- [x] **Step 1: Test** ánh xạ repo, xử lý config, deadline khi server chưa chạy và không ghi token vào log. Dùng MOS_HOME tạm, cũng kiểm repo trùng tên.
- [x] **Step 2: Cài đặt** lõi hook và adapter Claude Code. SessionStart lấy context với ngân sách 2.000 token. UserPromptSubmit tìm tối đa 5 mục. Stop nhắc ghi episode khi phát hiện phiên có sửa file. `mos install mcp` in cấu hình chuẩn, `mos install claude` thiết lập adapter và principal.
- [x] **Step 3: Kiểm tra** cài lại không nhân đôi cấu hình hoặc làm mất mục của người dùng, khởi động server khi cần, deadline và thu hồi grant ở request tiếp theo.

### Task 4: Nghiệm thu giao diện

- [x] **Step 1: Chạy** J1–J3 với hai phiên Claude Code có token khác nhau. Agent B đọc quyết định của A sau restart. Kiểm cả context đầu phiên, prompt và lời nhắc cuối phiên.
- [x] **Step 2: Chạy** J7, S4, S5 và S12 với client thử nghiệm, ghi lại kết quả và thời gian hook. Dữ liệu dùng namespace và MOS_HOME tạm.
- [x] **Step 3: Chạy** release build, toàn bộ workspace test và Clippy. Review toàn mốc và cập nhật progress.

## Proof

| Yêu cầu | Bằng chứng |
| --- | --- |
| R20, J4 | HTTP request và kết quả browse, summary, entity, traverse, context |
| R21, R23, J7 | MCP HTTP, stdio và client không grant |
| R22, J1–J3 | Hai phiên Claude Code theo token riêng |
| S4, S5, S12 | Kiểm tra revoke, trích dẫn dữ liệu và hook khi server tắt |
