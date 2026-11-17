# Chuẩn dữ liệu của Context Hub

Hub lưu dữ liệu theo một chuẩn duy nhất, không phụ thuộc agent nào: Claude Code, Codex, Antigravity hay một công cụ khác đều ghi và đọc cùng các trường dưới đây. Tên trường viết bằng tiếng Anh, giải thích bằng tiếng Việt. Tài liệu này là nguồn cho người viết adapter; `tests/data-format.test.ts` đối chiếu nó với `src/format.ts` và với bộ kiểm tra đầu vào của server, nên không thể lệch với những gì server chấp nhận.

## Phiên bản định dạng

phiên bản định dạng: 1

Hub báo phiên bản qua `GET /api/format` (cần token như các route `/api` khác), trả `{ "format_version": "1", "kinds": [...] }`. Hằng số nằm ở `FORMAT_VERSION` trong `src/format.ts`.

- Thêm trường tùy chọn, hoặc thêm loại dữ liệu mới: không đổi số phiên bản.
- Đổi tên, bỏ một trường, đổi kiểu, hoặc biến trường tùy chọn thành bắt buộc: tăng số phiên bản. Adapter so số này với số nó được viết cho.
- Server nhận trường lạ nhưng bỏ qua, không lưu.

## Quy tắc chung

- Không trường nào mang tên sự kiện hay tên tool của một agent (không có `hook_event_name`, `tool_name`, `SessionStart`...). Adapter đổi sự kiện của agent mình thành các trường dưới đây trước khi gửi. `session_id` là khái niệm chung (mã một phiên làm việc), không thuộc agent nào.
- `agent` (có ở ghi chú công việc và mục tri thức) chỉ để biết ai đã viết: chữ thường, số, gạch ngang, bắt đầu bằng chữ hoặc số, tối đa 40 ký tự (ví dụ `claude-code`, `codex`, `antigravity`). Không dùng để lọc quyền hay nội dung; dữ liệu cũ không có trường này vẫn đọc được và hiện là "không rõ".
- Định danh repo: một repo có git remote được nhận diện bằng `origin` đã chuẩn hóa (`host/đường-dẫn`, bỏ user, mật khẩu, token và đuôi `.git`); repo không có remote được nhận diện bằng `local_path` (đường dẫn tuyệt đối trên máy ghi danh). Đúng một trong hai. Ghi chú, index và trạng thái gắn với cặp (`project`, `repo`), không gắn với `origin` hay `local_path`.
- Bảng dưới đây chỉ liệt kê trường cấp cao nhất; khóa lồng nhau được mô tả ở cột cuối của trường cha. "Bắt buộc: không" là server chấp nhận payload thiếu trường đó.
- Lỗi trả về dạng `{ "error": <mã>, "reason": "missing_field:<tên>" | "invalid_field:<tên>" | ... }`.

## Index code (`index`)

Gửi: tool MCP `hub_submit` với `kind: "code-index"` (`index_gz_base64` là `index.json.gz` mã hóa base64, kèm `summary`); REST `POST /api/submit` (multipart: `kind=code-index`, `project`, `summary`, `index`). Vai dev hoặc admin. Công cụ `ctxhub-index` tạo file này.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `engine_version` | string | có | không rỗng |
| `repo` | string | có | không rỗng |
| `branch` | string | có | rỗng chỉ khi index của một thư mục không có git (khi đó `commit` cũng rỗng và không có `commits`) |
| `commit` | string | có | như `branch` |
| `ancestors` | string[] | có | commit tổ tiên (engine ghi tối đa 50; server không kiểm số lượng), có thể rỗng |
| `indexed_at` | string | không | thời điểm index, ISO 8601; server không đọc |
| `conventions` | string | không | quy ước của repo (`his-server`, `generic`, `folder`); server không đọc |
| `files` | string[] | không | file đã commit, không bị loại trừ; thiếu thì coi là rỗng |
| `features` | object[] | không | mỗi phần tử bắt buộc `code` (string) |
| `endpoints` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `handlers` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `services` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `entities` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `migrations` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `reports` | object[] | không | |
| `tests` | object[] | không | |
| `symbols` | object[] | không | mỗi phần tử bắt buộc `id`, `kind`, `name` (string) và `loc` |
| `calls` | object[] | không | mỗi phần tử bắt buộc `from`, `to` (string) |
| `commits` | object[] | không | mỗi phần tử bắt buộc `hash` (string) |
| `docs` | object[] | không | mỗi phần tử bắt buộc `text` (string) và `loc` |
| `warnings` | object[] | không | |

`loc` là `{ "file": string, "line": number, "end_line"?: number }`. Hình dạng đầy đủ của từng phần tử trong các danh sách nằm ở `engine/types.ts` (`IndexJson` và các kiểu nó dùng); tài liệu này không chép lại.

## Ghi chú công việc (`work-note`)

Gửi: tool MCP `hub_note`; REST `POST /api/note`. Vai dev hoặc admin. Qua MCP `session_id` bỏ trống thì hub tự đặt và `auto` luôn là `false`.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `project` | string | có | slug của project đã có |
| `repo` | string | có | tên repo trong project |
| `branch` | string | có | nhánh đang làm |
| `commit` | string | có | commit hiện tại |
| `session_id` | string | có | mã phiên làm việc |
| `auto` | boolean | có | `true` là ghi chú tự động chỉ có danh sách file, không có `sections` |
| `dirty` | boolean | có | còn thay đổi chưa commit |
| `refs` | object | không | `files`, `symbols`, `features`, `tickets`: mỗi khóa là string[], thiếu thì rỗng; giá trị chứa bí mật bị bỏ |
| `sections` | object | không | bắt buộc khi `auto` là `false`; sáu khóa string `doing`, `done`, `decisions`, `abandoned`, `pointers`, `next`; tổng độ dài sáu mục tối đa 2000 ký tự; dòng chứa bí mật bị che |
| `agent` | string | không | xem "Quy tắc chung" |

## Mục tri thức (`knowledge`)

Quyết định, quy ước, sự thật hay hướng dẫn lâu dài, không gắn với phiên. Gửi: tool MCP `hub_submit` với `kind: "knowledge"` và đối tượng `knowledge` chứa các trường dưới đây (trừ `project`, lấy từ tham số `project` của tool). Chưa có route REST. Vai dev hoặc admin. Ghi lại cùng `key` trong cùng phạm vi tạo phiên bản mới; phiên bản cũ vẫn đọc được.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `project` | string | có | slug của project đã có |
| `kind` | string | có | một trong `decision`, `convention`, `fact`, `guide` |
| `title` | string | có | không rỗng, tối đa 200 ký tự |
| `body` | string | có | không rỗng, tối đa 2000 ký tự; dòng chứa bí mật bị che |
| `repo` | string | không | tên repo đã ghi danh; bỏ trống là mục của cả project |
| `key` | string | không | chữ thường, số, gạch ngang, tối đa 64 ký tự; bỏ trống thì sinh từ tiêu đề |
| `refs` | object | không | `files`, `features`, `tickets`: mỗi khóa là string[], tối đa 50 phần tử, mỗi phần tử tối đa 300 ký tự |
| `supersedes` | string | không | `key` của một mục đã có, cùng phạm vi, mà mục này thay thế; cùng dạng với `key`, khác `key` của chính mục này |
| `status` | string | không | `active` hoặc `retired` |
| `agent` | string | không | xem "Quy tắc chung" |

## Ghi danh repo (`repo`)

Gửi: REST `POST /api/repos` (tool MCP chưa có). Vai dev hoặc admin. Ghi danh lại cùng project thì cập nhật cấu hình.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `project` | string | có | không rỗng; project chưa có thì được tạo |
| `repo` | string | có | không rỗng |
| `conventions` | string | có | `his-server`, `generic` hoặc `folder`; `folder` không có `origin` |
| `default_branch` | string | có | không rỗng |
| `exclude` | string[] | có | mẫu đường dẫn loại trừ, có thể rỗng |
| `origin` | string | không | git remote; đúng một trong `origin` và `local_path` |
| `local_path` | string | không | đường dẫn tuyệt đối, chỉ cho repo không có remote |
| `feature_regex` | string | không | rỗng thì dùng mặc định của engine |
| `move` | boolean | không | `true` gắn lại repo cùng (`project`, `repo`) sang định danh mới, ghi chú và index đi theo |

## Tài liệu (`document`)

Tài liệu đặc tả `.md`, `.txt`, `.docx`, `.pdf`. Gửi: tool MCP `hub_submit_document` (chưa có route REST). Mọi vai đều được dùng.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `project` | string | có | slug của project đã có |
| `filename` | string | có | phần mở rộng quyết định cách đọc |
| `content` | string | có | văn bản, hoặc base64 khi `encoding` là `base64`; tối đa 10 MB |
| `encoding` | string | không | `text` (mặc định) hoặc `base64` |
| `note` | string | không | ghi chú ngắn về tài liệu |

## Nơi gửi

| Loại | Tool MCP | Route REST |
|---|---|---|
| `index` | `hub_submit` (`code-index`) | `POST /api/submit` |
| `work-note` | `hub_note` | `POST /api/note` |
| `knowledge` | `hub_submit` (`knowledge`) | chưa có |
| `repo` | chưa có | `POST /api/repos` |
| `document` | `hub_submit_document` | chưa có |
