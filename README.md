# Context Hub

Context Hub là kho ngữ cảnh dự án dùng chung cho BA, PO và dev. Dev chạy `ctxhub-index` trên máy mình để index repo C# (tính năng, endpoint, handler, entity, lịch sử commit) thành `index.json.gz`, rồi nộp lên server. BA hỏi bằng Claude: Claude gọi các tool MCP của hub và trả lời bằng ngôn ngữ nghiệp vụ, có nguồn, nên BA không cần đọc code hay hỏi dev.

```
 Máy dev                         Server hub                          Máy BA / PO
┌───────────────────┐  submit  ┌─────────────────────────┐   MCP    ┌──────────────────┐
│ repo C#           │ ───────▶ │ Bun + Hono + SQLite     │ ◀─────── │ Claude           │
│ ctxhub-index      │ index    │ POST /api/submit        │  /mcp    │ (hỏi bằng tiếng  │
│ (che secret)      │ .json.gz │ /mcp  (10 tool, token)  │ bearer   │  Việt, có nguồn) │
└───────────────────┘          │ $CTXHUB_DATA/hub.sqlite │          └──────────────────┘
                               └─────────────────────────┘
```

## Chạy thử trên máy

```bash
bun install

# 1. tạo project và user (token chỉ hiện một lần, hãy lưu lại)
bun run admin project add his "HIS" --default-branch main
bun run admin user add hai --role admin
bun run admin user add an --role ba

# 2. chạy server (mặc định cổng 7777, dữ liệu ở ./data)
bun run serve

# 3. index một repo C# (kết quả: <repo>/.ctxhub/index.json.gz)
bun run index -- run --repo <path-to-repo>
```

Nộp index lên server: gửi `index.json.gz` qua `POST /api/submit` (multipart: `kind=code-index`, `project`, `summary`, file `index`; header `Authorization: Bearer <token>`; cần vai dev hoặc admin) hoặc qua tool MCP `hub_submit`:

```bash
curl -X POST http://localhost:7777/api/submit \
  -H "Authorization: Bearer <token>" \
  -F kind=code-index -F project=his \
  -F "summary=index lần đầu" \
  -F index=@<repo>/.ctxhub/index.json.gz
```

Server trả `{"id":…,"status":…}`; status `stale` (HTTP 409) nghĩa là index cũ hơn bản đã có.

Lệnh khác của `bun run admin`: `user revoke <tên>`, `user list`. Tùy chọn của `ctxhub-index run`: `--full` (bỏ cache), `--out <path>`, `--repo <path>`.

- `bun run admin submission list <project>`: liệt kê các gói nộp (mới nhất trước) để tìm id.
- `bun run admin submission delete <id>`: xoá gói nộp cùng chunk và file payload; nếu đó là index hiện hành của repo-branch thì xoá luôn dữ liệu index và `repo_state`, lần nộp kế tiếp được coi là lần đầu.

Docker: `docker compose up --build` chạy server với `./data` gắn vào `/data`.

## Cài plugin cho dev

Plugin Claude Code `medviet-context-hub` (thư mục `plugin/`) làm ba việc: sau mỗi commit tự index và nộp lên hub, cuối phiên có commit mới thì nhắc agent viết ghi chú cho BA, và cung cấp MCP server `context-hub` cùng hai skill `index`, `ask`.

```bash
# 1. trong checkout context_hub: cài lệnh ctxhub-index toàn cục
bun install && bun link

# 2. trong repo cần index (chạy lại nhiều lần cũng được)
ctxhub-index setup --project his --server http://<hub>:7777 --token <token>

# 3. cài plugin vào Claude Code
claude plugin marketplace add <đường-dẫn-checkout-context_hub>
claude plugin install medviet-context-hub@context-hub
```

`setup` làm:
- tạo `ctxhub.json` nếu chưa có (`project`, `repo`, `conventions`, `default_branch` lấy từ `origin/HEAD`, `server_url` nếu có `--server`). File này để ngoài git; team có thể commit để dùng chung.
- cài `post-commit` tại `git rev-parse --git-path hooks/post-commit` với đường dẫn tuyệt đối tới `bun` và `engine/cli.ts`. Đã có hook thì không ghi đè, chỉ in dòng cần thêm vào.
- thêm `.ctxhub/` vào `.git/info/exclude`.
- `--token`: lưu token vào `~/.config/ctxhub/token` (quyền 0600), không bao giờ ghi vào repo.

Lệnh nộp `ctxhub-index submit [--summary <file>] [--repo <path>]`: index lại nếu `.ctxhub/index.json.gz` chưa có hoặc cũ hơn HEAD, rồi gửi lên `/api/submit`. Token lấy từ `CTXHUB_TOKEN`, không có thì từ `~/.config/ctxhub/token`; địa chỉ server lấy từ `CTXHUB_URL`, không có thì từ `server_url` trong `ctxhub.json`. Tóm tắt mặc định là tiêu đề commit HEAD kèm mã chức năng. Thoát 0 khi nộp xong hoặc `stale, bỏ qua` (409), 1 khi thiếu token/địa chỉ, lỗi mạng hoặc server từ chối, 2 khi còn secret.

MCP server của plugin đọc hai biến môi trường, cần đặt trước khi mở Claude Code:

```bash
export CTXHUB_URL=http://<hub>:7777
export CTXHUB_TOKEN=<token>
```

Hook của plugin:
- `post-commit` (git): chạy nền `ctxhub-index run` rồi `submit`, không làm chậm commit; log ở `.git/ctxhub.log`.
- `Stop` (Claude Code, `plugin/hooks/stop.ts`): chỉ chạy ở repo có `ctxhub.json`. Lần đầu ghi HEAD vào `.ctxhub/last-note`; các lần sau, nếu có commit mới hơn `last-note` thì yêu cầu agent viết ghi chú theo `plugin/templates/summary.md`, nộp bằng `hub_submit` (`kind: "session-note"`) rồi ghi HEAD vào `last-note`.

Biến môi trường khác: `CTXHUB_WORKDIR` (thư mục thay cho `<repo>/.ctxhub`), `CTXHUB_CONFIG_DIR` (thay cho `~/.config/ctxhub`, dùng cho test).

## Cài cho BA (Claude Desktop)

BA/PO dùng Claude Desktop cài extension `.mcpb` (cầu nối `mcp-remote`, nhập địa chỉ server và token lúc cài). Build bằng `sh desktop/build.sh`; hướng dẫn cài và kiểm tra: [desktop/README.md](desktop/README.md).

## Tool MCP

Endpoint `/mcp` (Streamable HTTP), xác thực bằng `Authorization: Bearer <token>`.

| Tool | Mục đích |
|------|----------|
| `hub_projects` | Liệt kê project, repo/nhánh đã có index, commit, thời điểm nộp |
| `hub_features` | Danh sách tính năng (mã, module, tên) kèm số endpoint, handler, entity, tài liệu |
| `hub_search` | Tìm toàn văn: tài liệu, tính năng, symbol, commit, ghi chú |
| `hub_feature` | Mọi thứ hub biết về một mã tính năng, mỗi mục có nguồn |
| `hub_symbol` | Một class/hàm: vị trí, nơi gọi, nó gọi gì, tính năng liên quan |
| `hub_impact` | Ảnh hưởng khi sửa một class/hàm (ghép theo tên, nên chỉ là "có thể") |
| `hub_timeline` | Lịch sử các lần nộp và commit, lọc theo người, tính năng, ngày |
| `hub_get` | Đọc nội dung gốc phía sau một nguồn lấy từ kết quả tool khác |
| `hub_submit_document` | Nộp tài liệu đặc tả (.md, .txt, .docx, .pdf, tối đa 10MB) |
| `hub_submit` | Nộp index code (`kind: "code-index"`) hoặc ghi chú cuối phiên (`kind: "session-note"`); chỉ dev/admin |

## Vai trò

| Vai | Được làm |
|-----|----------|
| `ba` | Hỏi (mọi tool đọc), nộp tài liệu đặc tả. Câu trả lời dùng ngôn ngữ nghiệp vụ, tên file/hàm chỉ ở phần nguồn |
| `dev` | Như `ba`, thêm nộp index code (`hub_submit`, `POST /api/submit`) |
| `admin` | Như `dev`; quản lý user và project bằng `bun run admin` trên máy server |

## Dữ liệu và sao lưu

Mọi dữ liệu nằm dưới `$CTXHUB_DATA` (mặc định `./data`): `hub.sqlite` và các file đã nộp. Sao lưu bằng cách dừng server rồi copy cả thư mục. Biến môi trường: xem `.env.example`.

## Bảo mật

- Engine che secret (khóa, token, mật khẩu) khỏi nội dung trước khi ghi `index.json.gz`.
- Server quét lại mọi thứ được nộp (index, tóm tắt, tài liệu) và từ chối bằng 422 `secret_found` nếu còn secret.
- Token của user chỉ lưu dạng hash; thu hồi bằng `bun run admin user revoke`.
- Hub không gọi hệ thống ngoài (GitLab, Lark, Drive, Jira): chỉ nhận dữ liệu được nộp.
