# Context Hub cho Claude Desktop

Extension `.mcpb` giúp BA/PO hỏi Context Hub ngay trong Claude Desktop (gói cá nhân). Claude Desktop không cho gắn header `Authorization` cho MCP server từ giao diện, nên extension chạy `mcp-remote` làm cầu nối giữa Claude Desktop và `/mcp` của server, kèm token của bạn.

## Cài đặt

1. Nhờ người build chạy `sh desktop/build.sh` (cần Node.js và mạng) để tạo file `medviet-context-hub.mcpb`.
2. Mở file `.mcpb` bằng cách nhấp đúp, hoặc kéo thả vào Claude Desktop → Settings → Extensions.
3. Khi được hỏi, nhập:
   - **Địa chỉ server**: địa chỉ Context Hub, ví dụ `http://localhost:7777` (không thêm `/mcp`).
   - **Token cá nhân**: token bắt đầu bằng `ch_` do admin cấp cho bạn. Token được lưu an toàn trong máy, không chia sẻ cho người khác.
4. Bật extension.

## Kiểm tra

Mở một cuộc trò chuyện mới và hỏi: "dự án có những gì?". Claude sẽ gọi tool `hub_projects` và trả danh sách dự án. Nếu không thấy, xem phần "Gặp lỗi".

## Cách thủ công (nếu không cài được extension)

Cần đã chạy `npm install mcp-remote@0.15.2`, rồi thêm vào `claude_desktop_config.json` (Settings → Developer → Edit Config), thay đường dẫn, địa chỉ và token cho đúng:

```json
{
  "mcpServers": {
    "medviet-context-hub": {
      "command": "node",
      "args": [
        "/duong/dan/toi/node_modules/mcp-remote/dist/proxy.js",
        "http://localhost:7777/mcp",
        "--header",
        "Authorization: Bearer ch_token_cua_ban"
      ]
    }
  }
}
```

Khởi động lại Claude Desktop sau khi sửa.

## Gặp lỗi

- Extension báo lỗi kết nối: kiểm tra server đang chạy và địa chỉ đúng.
- Lỗi 401 / unauthorized: token sai hoặc đã bị thu hồi; hỏi admin cấp token mới.
