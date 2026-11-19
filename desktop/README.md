# Context Hub cho Claude Desktop

Extension `.mcpb` giúp BA/PO hỏi Context Hub ngay trong Claude Desktop (gói cá nhân). Claude Desktop không cho gắn header `Authorization` cho MCP server từ giao diện, nên extension chạy `mcp-remote` làm cầu nối giữa Claude Desktop và `/mcp` của server, kèm token của bạn.

## Cài đặt

1. Nhờ người build chạy `sh desktop/build.sh` (cần Node.js và mạng) để tạo file `medviet-context-hub.mcpb`.
2. Mở file `.mcpb` bằng cách nhấp đúp, hoặc kéo thả vào Claude Desktop → Settings → Extensions.
3. Khi được hỏi, nhập:
   - **Địa chỉ server**: nếu server chạy trên VPS, dùng `https://<tên miền>`. Địa chỉ `http://` chỉ dùng được với localhost (ví dụ `http://localhost:7777`); `mcp-remote` từ chối `http://` tới máy khác và sẽ báo lỗi kết nối. Không thêm `/mcp` ở cuối.
   - **Token cá nhân**: token bắt đầu bằng `ch_` do admin cấp cho bạn. Token được lưu an toàn trong máy, không chia sẻ cho người khác.
4. Bật extension.

## Kiểm tra

Mở một cuộc trò chuyện mới và hỏi một câu về dự án, ví dụ "tính năng M02F00720 làm gì?". Claude sẽ gọi tool `hub` và trả lời kèm nguồn. Nếu không thấy, xem phần "Gặp lỗi".

## Cách thủ công (macOS, nếu không cài được extension)

1. Cài `mcp-remote` vào một thư mục cố định (cần Node.js):

   ```sh
   mkdir -p ~/ctxhub-desktop && cd ~/ctxhub-desktop
   npm install mcp-remote@0.15.2
   ```

   Khi đó file cầu nối nằm ở `~/ctxhub-desktop/node_modules/mcp-remote/dist/proxy.js`. Trong JSON phải ghi đường dẫn tuyệt đối (thay `tenban` bằng tên người dùng macOS của bạn).

2. Mở `~/Library/Application Support/Claude/claude_desktop_config.json` (hoặc Claude Desktop → Settings → Developer → Edit Config) và thêm, thay địa chỉ và token cho đúng:

   ```json
   {
     "mcpServers": {
       "medviet-context-hub": {
         "command": "node",
         "args": [
           "/Users/tenban/ctxhub-desktop/node_modules/mcp-remote/dist/proxy.js",
           "https://ten-mien-cua-ban/mcp",
           "--header",
           "Authorization:${AUTH_HEADER}"
         ],
         "env": {
           "AUTH_HEADER": "Bearer ch_token_cua_ban"
         }
       }
     }
   }
   ```

   Token nằm trong `env` để không hiện ra trong danh sách tiến trình (`ps`). Không có dấu cách sau `Authorization:`.

3. Khởi động lại Claude Desktop.

## Gặp lỗi

- Extension báo lỗi kết nối: kiểm tra server đang chạy, địa chỉ đúng, và dùng `https://` nếu không phải localhost.
- Lỗi 401 / unauthorized: token sai hoặc đã bị thu hồi; hỏi admin cấp token mới.
