# Chuẩn dữ liệu của Context Hub

Hub lưu dữ liệu theo một chuẩn duy nhất, không phụ thuộc agent nào: Claude Code, Codex, Antigravity hay một công cụ khác đều ghi và đọc cùng các trường dưới đây. Tên trường viết bằng tiếng Anh, giải thích bằng tiếng Việt. Tài liệu này là nguồn cho người viết adapter; `tests/data-format.test.ts` đối chiếu nó với `src/format.ts` và với bộ kiểm tra đầu vào của server, nên không thể lệch với những gì server chấp nhận.

## Phiên bản định dạng

phiên bản định dạng: 1

Hub báo phiên bản qua `GET /api/format` (cần token như các route `/api` khác), trả `{ "format_version": "1", "kinds": [...] }`; `kinds` chỉ liệt kê các loại dữ liệu hub nhận (các mục `##` dưới đây, đến "Nơi gửi"), không có dạng dữ liệu hub trả về. Hằng số nằm ở `FORMAT_VERSION` trong `src/format.ts`.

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
| `indexed_at` | string | không | thời điểm index, ISO 8601; server lưu vào thông tin kèm lần nộp |
| `conventions` | string | không | quy ước của repo (`his-server`, `generic`, `folder`); server lưu vào thông tin kèm lần nộp |
| `files` | string[] | không | file đã commit, không bị loại trừ; thiếu thì coi là rỗng |
| `features` | object[] | không | mỗi phần tử bắt buộc `code` (string) |
| `endpoints` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `handlers` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `services` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `entities` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `migrations` | object[] | không | mỗi phần tử bắt buộc `loc` |
| `reports` | object[] | không | mỗi phần tử có thể có `code`, `file` (string) |
| `tests` | object[] | không | mỗi phần tử có thể có `file`, `module`, `feature` (string) |
| `symbols` | object[] | không | mỗi phần tử bắt buộc `id`, `kind`, `name` (string) và `loc` |
| `calls` | object[] | không | mỗi phần tử bắt buộc `from`, `to` (string) |
| `commits` | object[] | không | mỗi phần tử bắt buộc `hash` (string) |
| `docs` | object[] | không | mỗi phần tử bắt buộc `text` (string) và `loc` |
| `warnings` | object[] | không | mỗi phần tử có thể có `file`, `reason` (string) |

`loc` là `{ "file": string, "line": number, "end_line"?: number }`. Hình dạng đầy đủ của từng phần tử trong các danh sách nằm ở `hub/crates/core/src/format.rs` (`IndexJson` và các kiểu nó dùng); tài liệu này không chép lại.

Trường tùy chọn `graph` (đồ thị mã, thêm từ engine có `graph`; index cũ không có trường này và vẫn đọc được, server bỏ qua nó). Đồ thị chỉ lưu con trỏ (file, dòng) và tên, không lưu nội dung mã. Các phần tử:

- `graph.files`: `{ path, language: "csharp" | "typescript", hash }`; `hash` là 16 ký tự hex đầu của sha256 nội dung file.
- `graph.symbols`: `{ id, kind, name, qualified, file, line, end_line, summary?, module }`.
- `graph.edges`: `{ src, dst, kind, confidence: "high" | "low", reason }`; `kind` là `calls`, `imports`, `extends`, `implements`, `injects`, `handles_route` hoặc `uses_entity`; `src`, `dst` là `id` của symbol.
- `graph.routes`: `{ verb, path, handler, framework }`; `graph.entities`: `{ id, name, table?, file, line }`.
- `graph.flows`: `{ id, label, entry, terminal, kind: "data" | "http" | "queue" | "leaf", steps }` (`steps` là danh sách `id` symbol).
- `graph.unresolved`: `{ symbol, cause: "unknown-receiver" | "dynamic" | "external", count }`; `graph.contracts`: `{ role: "provider" | "consumer", verb, path, symbol }`.

Trường tùy chọn `discovery_graph` phục vụ tra cứu diện rộng (`fast_search`): `{ version: 1, producer: "ctxhub-louvain" | "graphify-v1", hub_threshold, nodes[], edges[], communities[] }` (cộng đồng Louvain trên đồ thị mã + tài liệu Markdown, hoặc chuẩn hóa từ Graphify `graph.json` v1 qua `--graph-json`, `POST /api/submit-discovery`, hoặc `hub_submit` `kind: "discovery-graph"`). Toàn bộ chuỗi được quét và che secret trước khi lưu.

File C#/TypeScript lỗi cú pháp không có trong `graph.symbols` (C#) hoặc chỉ có phần đọc được (TypeScript) và được ghi vào `warnings` với `reason: "parse_error"`. Engine index lại theo phần: chỉ parse lại file đổi hoặc xóa, file TypeScript import nó và file C# cùng project; quá nửa số file bị ảnh hưởng (repo từ 50 file) thì dựng lại toàn bộ. Kết quả luôn bằng một lần dựng đầy đủ.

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

## Ghi chú phiên dạng văn bản (`session-note`)

Ghi chú tự do cuối phiên, không có cấu trúc sáu mục. Gửi: tool MCP `hub_submit` với `kind: "session-note"` (chưa có route REST). Vai dev hoặc admin. Văn bản chứa bí mật bị từ chối (`secret_found`), không được che như ghi chú công việc. Loại này không có `agent`.

| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |
|---|---|---|---|
| `project` | string | có | slug của project đã có |
| `repo` | string | có | không rỗng |
| `branch` | string | có | không rỗng |
| `commit` | string | có | không rỗng |
| `text` | string | có | nội dung ghi chú, không rỗng |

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
| `feature_regex` | string | không | khóa cũ, bị bỏ qua: tính năng lấy từ đồ thị code |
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
| `session-note` | `hub_submit` (`session-note`) | chưa có |
| `knowledge` | `hub_submit` (`knowledge`) | chưa có |
| `repo` | chưa có | `POST /api/repos` |
| `document` | `hub_submit_document` | chưa có |

## Dữ liệu hub trả về

Phần này mô tả những gì adapter nhận lại. Cột "Có mặt": `luôn có` là khóa luôn nằm trong đối tượng; `tùy chọn` là khóa có thể vắng. Server có thể thêm khóa mới (không đổi số phiên bản); client bỏ qua khóa nó không biết. Mọi route và tool đọc trả cùng một dạng: `/api/state` và `hub_state`, `/api/file` và `hub_file`. Khi hub không có dữ liệu, tool trả `{ "items": [], "reason": "..." }` còn REST trả 404 với `reason` đó.

Mỗi câu trả lời của tool đọc tối đa khoảng 4 KB. Danh sách dài được cắt gọn và kèm khóa `more`: đúng lời gọi kế tiếp (`tool`, `args` có `cursor`); gọi lại đúng như vậy để lấy phần sau. Khóa `truncated` cho biết một phần bị cắt. Mỗi mục trong danh sách mang `ref` (chuỗi ngắn đứng cho `source`; đưa cho `hub_get` để đọc nội dung gốc) và `at` (vị trí để dẫn nguồn); `hub_get` vẫn nhận nguyên đối tượng `source` (cách cũ). `hub_feature` nhận `section` để xem chi tiết từng mục; `hub_get` nhận `from_line` để đọc từ một dòng, và `range` (ở cấp ngoài cùng của kết quả, không nằm trong `meta`) cho biết phần đã đọc.

`agent` xuất hiện ở `note-view` và `knowledge-version`. Dữ liệu cũ, hoặc nộp mà không đặt `agent`, không có khóa `agent` trong kết quả; client hiển thị là "không rõ".

### Trạng thái repo (`state`)

`GET /api/state?project&repo&branch`, tool `hub_state`.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `project` | string | luôn có | |
| `repo` | string | luôn có | |
| `branch` | string | luôn có | |
| `index` | object hoặc null | luôn có | `{ commit, submitted_at }` của index đang dùng; null khi repo chưa có index |
| `notes` | note-view[] | luôn có | ghi chú làm dở gần nhất, tối đa ba |
| `knowledge` | knowledge-line[] | tùy chọn | mục tri thức đang hiệu lực của repo và project, tối đa năm, chỉ tiêu đề |
| `unwritten` | object[] | luôn có | phiên chỉ có ghi chú tự động: `{ session_id, created_at, files: string[], source }` |

### Ghi chú (`note-view`)

Phần tử của `state.notes`, `file.notes` và `recall-item.note`.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `id` | number | luôn có | |
| `session_id` | string | luôn có | |
| `created_at` | string | luôn có | ISO 8601 |
| `branch` | string | luôn có | |
| `commit` | string | luôn có | commit lúc ghi |
| `auto` | boolean | luôn có | |
| `dirty` | boolean | luôn có | |
| `refs` | object | luôn có | `{ files, symbols, features, tickets }`, mỗi khóa là string[] |
| `sections` | object | tùy chọn | sáu mục như `work-note`; vắng ở ghi chú tự động |
| `later_files` | string[] | luôn có | file của ghi chú đã đổi ở các commit sau |
| `stale` | object | luôn có | `{ commits, index_commit }` (số commit của index hiện tại đã sửa file của ghi chú sau khi ghi) hoặc `{ unknown: true }` |
| `source` | source | luôn có | |
| `agent` | string | tùy chọn | agent đã ghi |

### Nguồn (`source`)

Nơi một câu trả lời đến từ; tool `hub_get` nhận nguyên đối tượng này hoặc chuỗi `ref` ngắn đứng cho nó.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `submission_id` | number | luôn có | |
| `file` | string | luôn có | file trong lần nộp; với mục tri thức là `key` |
| `kind` | string | luôn có | `code`, `doc`, `note`, `commit` hoặc `knowledge` |
| `repo` | string | tùy chọn | |
| `branch` | string | tùy chọn | |
| `commit` | string | tùy chọn | |
| `line` | number | tùy chọn | |
| `end_line` | number | tùy chọn | |

### Nội dung sau một nguồn (`source-text`)

Kết quả của `hub_get`.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `text` | string | luôn có | |
| `meta` | object | luôn có | các khóa của `source` cộng `current` (boolean, lần nộp còn là bản hiện hành) và `row` (object, chỉ với report hoặc test) |
| `range` | object | luôn có | `from_line`, `to_line` (dòng đầu và cuối của phần trả về, tính từ 1) và `total_lines` (số dòng của cả nguồn) |
| `more` | object | tùy chọn | còn dòng sau `to_line`: lời gọi `hub_get` kế tiếp (`tool`, `args` có `cursor`) |
| `truncated` | boolean | tùy chọn | `true` khi một dòng dài hơn trần bị cắt theo ký tự |
| `status` | string | tùy chọn | chỉ mục tri thức: `active`, `superseded` hoặc `retired` |
| `superseded_by` | string | tùy chọn | chỉ mục tri thức đã bị thay thế: `key` của mục thay nó |
| `versions` | knowledge-version[] | tùy chọn | chỉ mục tri thức, từ cũ đến mới |

### Phiên bản mục tri thức (`knowledge-version`)

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `version` | number | luôn có | |
| `updated_at` | string | luôn có | ISO 8601 |
| `title` | string | luôn có | |
| `body` | string | luôn có | |
| `agent` | string | tùy chọn | agent đã ghi phiên bản này |

### Dòng mục tri thức (`knowledge-line`)

Phần tử của `state.knowledge`: tên mục và nơi đọc, không có nội dung.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `key` | string | luôn có | |
| `kind` | string | luôn có | `decision`, `convention`, `fact` hoặc `guide` |
| `title` | string | luôn có | |
| `updated_at` | string | luôn có | |
| `source` | source | luôn có | |
| `repo` | string | tùy chọn | vắng ở mục của cả project |

### Hub biết gì về một file (`file`)

`GET /api/file?project&repo&path`, tool `hub_file`.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `path` | string | luôn có | |
| `notes` | note-view[] | luôn có | ghi chú nhắc tới file |
| `knowledge` | file-knowledge-line[] | tùy chọn | mục tri thức đang hiệu lực có `refs.files` chứa file |
| `commits` | object[] | luôn có | `{ hash, date, author, message, source }` |
| `features` | string[] | luôn có | mã tính năng của file |
| `symbols` | object[] | luôn có | `{ name, kind, line }` |

### Dòng mục tri thức theo file (`file-knowledge-line`)

Như `knowledge-line`, thêm hai trường:

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `key` | string | luôn có | |
| `kind` | string | luôn có | |
| `title` | string | luôn có | |
| `updated_at` | string | luôn có | |
| `source` | source | luôn có | |
| `first_line` | string | luôn có | dòng đầu của nội dung |
| `repo` | string | tùy chọn | vắng ở mục của cả project |
| `stale` | object | tùy chọn | như `note-view.stale`: file đã đổi sau khi mục được ghi |

### Mục nhớ lại (`recall-item`)

`POST /api/recall` trả `{ "items": recall-item[] }`.

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `key` | string | luôn có | định danh để khỏi nhắc lại (`exclude` của request) |
| `kind` | string | luôn có | loại kết quả như `search-hit.kind` |
| `title` | string | luôn có | |
| `snippet` | string | luôn có | |
| `source` | source | luôn có | |
| `note` | note-view | tùy chọn | khi mục là một ghi chú |
| `body` | string | tùy chọn | chỉ mục tri thức |
| `item_kind` | string | tùy chọn | chỉ mục tri thức: `decision`, `convention`, `fact`, `guide` |
| `refs` | object | tùy chọn | chỉ mục tri thức: `{ files: string[] }` |
| `stale` | object | tùy chọn | chỉ mục tri thức có file tham chiếu |
| `updated_at` | string | tùy chọn | chỉ mục tri thức |

### Kết quả tìm kiếm (`search-hit`)

Phần tử của kết quả `hub_search` (mảng, hoặc `items` của một trang khi kết quả dài hơn 4096 byte).

| Trường | Kiểu | Có mặt | Ghi chú |
|---|---|---|---|
| `kind` | string | luôn có | `doc`, `feature`, `symbol`, `commit`, `note`, `file` hoặc `knowledge` |
| `title` | string | luôn có | |
| `snippet` | string | luôn có | |
| `score` | number | luôn có | càng cao càng khớp |
| `ref` | string | luôn có | chuỗi ngắn đứng cho nguồn của kết quả; đưa cho `hub_get` để đọc nội dung gốc |
| `at` | string | luôn có | vị trí để dẫn nguồn, ví dụ `repo@commit:file:dòng` |
| `status` | string | tùy chọn | chỉ mục tri thức: `active`, `superseded` hoặc `retired` |
