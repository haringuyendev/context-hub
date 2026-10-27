# Spec: Context hub dùng chung cho mọi agent, model, user, máy
From: intent.md (2026-10-27). Status: accepted (Hai, 2026-10-27).

Cách đọc: mục nào ghi **(anh Hai)** là anh Hai nói trong phỏng vấn. Mục nào ghi **(gina quyết)** là lựa chọn của agent, anh Hai có thể gạt đi. Không ghi gì là suy ra trực tiếp từ hai nguồn trên.

## Requirements

### Người dùng và quyền
- **R1** Mỗi người một tài khoản riêng, do admin (anh Hai) cấp. Mọi câu hỏi và mọi gói nộp đều gắn với tài khoản. (anh Hai)
- **R2** Ba vai: `ba` đọc và chỉ được nộp gói `document`; `dev` đọc và nộp mọi loại gói; `admin` thêm quản lý tài khoản, dự án, xoá gói nộp. (gina quyết; "BA chỉ đọc" của anh Hai được hiểu là không sửa nội dung hub; BA vẫn phải nộp được đặc tả theo R7)
- **R3** Không ai sửa trực tiếp nội dung trong hub. Cách duy nhất đưa nội dung vào là nộp một gói qua skill `index` hoặc hook. Gói đã nộp là bất biến; sửa sai bằng cách nộp gói mới hoặc admin xoá gói. (anh Hai: "chỉ đọc", "index qua skill")

### Nạp dữ liệu
- **R4** Hub không tự đi lấy gì từ GitLab, Lark, Drive, Jira. Nguồn duy nhất là người dùng nộp lên. (anh Hai)
- **R5** Server chỉ lưu index, không lưu source code nguyên bản. (anh Hai)
- **R6** Engine index là của mình, viết mới, chỉ làm những gì team dùng; không dùng GitNexus. (anh Hai: "gitnexus lâu quá và nhiều tính năng teams không dùng tới")
- **R7** Ba loại gói nộp:
  - `code-index`: index của một repo tại một commit, kèm bản tóm tắt bằng lời do agent của dev viết lúc nộp (chức năng nào, làm tới đâu, còn gì dở, theo đặc tả nào).
  - `document`: một tài liệu (markdown, PDF, DOCX, TXT) BA hoặc dev thả vào chat rồi nộp; thường là đặc tả tải từ Lark/Drive, hoặc mô tả bug.
  - `session-note`: tóm tắt một phiên làm việc của dev (làm gì, học được gì, còn gì, blocker), do hook sinh khi agent kết thúc phiên.
- **R8** Mỗi gói ghi: người nộp, thời điểm, dự án, loại; với code thêm repo, nhánh, commit hash, phiên bản engine. Những trường này hiện ra trong mọi câu trả lời dùng tới gói đó. (anh Hai: "index sai" là lý do trả lại sản phẩm)
- **R9** Nộp index là tự động qua hook: hook git `post-commit` trong repo của dev, và hook `Stop` của Claude Code để nộp `session-note`. Chạy skill `index` bằng tay là đường dự phòng và là cách BA nộp tài liệu. (anh Hai)
- **R10** Gói nộp bị từ chối nếu chứa secret (khóa API, mật khẩu, chuỗi kết nối) hoặc nội dung từ file bị loại trừ (`.env`, chứng chỉ, dữ liệu mẫu bệnh nhân). Kiểm tra ở cả phía máy người nộp (trước khi gửi) và phía server (trước khi nhận). (gina quyết, xuất phát từ giả định MedViet làm y tế)
- **R11** Index một lần toàn bộ `his-server` (690 file C#) phải xong dưới 60 giây trên máy dev, index lại sau một commit dưới 10 giây, gói nộp dưới 20MB. (gina quyết, đối chiếu với GitNexus hiện tốn 396MB và nhiều phút)

### Trả lời câu hỏi
- **R12** Server trả về dữ liệu kèm nguồn, không trả về câu trả lời đã viết sẵn. Mỗi mẩu dữ liệu có một `source` trỏ được: id gói, đường dẫn file, dòng, commit. Agent phía người dùng ghép thành câu trả lời và bắt buộc dẫn các `source` này. (anh Hai: nguồn là phần quan trọng nhất)
- **R13** Nếu hub không có dữ liệu cho câu hỏi, server trả về rỗng rõ ràng và agent phải nói "hub chưa có thông tin này" thay vì suy đoán. Hướng dẫn này nằm trong `instructions` của MCP server và trong mô tả từng tool, nên áp dụng cho mọi agent kết nối. (anh Hai: trả lời sai là lý do trả lại)
- **R14** Câu trả lời cho BA kết thúc bằng mục "Gợi ý task cho dev": việc cần làm, ở chức năng nào, ảnh hưởng chức năng nào khác, ticket cũ liên quan nếu có trong hub. (anh Hai: gợi ý task là phần quan trọng nhất)
- **R15** Các câu hỏi phải trả lời được ở bản đầu, lấy ví dụ anh Hai duyệt làm chuẩn:
  - "Tính năng X có chưa?" → tìm theo tên nghiệp vụ và mã chức năng trong tài liệu, danh mục chức năng và tóm tắt code; trả về gói, file, đoạn.
  - "Bug Y có thể do đâu?" → từ mã chức năng hoặc tên màn hình ra endpoint, command/query, service, entity, migration liên quan; kèm thân phương thức xử lý và commit gần nhất chạm vào.
  - "Sửa chỗ Z ảnh hưởng gì?" → ai gọi phương thức/service/entity đó, thuộc chức năng nào.
  - "Dev A đang làm tới đâu?" → chuỗi gói nộp của A theo thời gian, kèm tóm tắt từng gói và mã chức năng chạm tới.
  - "Dự án có những gì?" → danh sách dự án, repo, nhánh, gói mới nhất; danh mục chức năng theo phân hệ.
- **R16** Trả lời bằng ngôn ngữ nghiệp vụ, tiếng Việt, khi người hỏi là BA/PO. Tên file và hàm vẫn hiện trong phần nguồn.

### Cài đặt và vận hành
- **R17** Một MCP server duy nhất chạy trên VPS công ty, phục vụ cả BA và dev. (anh Hai)
- **R18** Người dùng chỉ cần cài một bộ plugin là agent có context. Bản đầu hỗ trợ Claude Desktop (BA, PO) và Claude Code (dev). (anh Hai: "claude trước thôi")
- **R19** Thử nghiệm đầu tiên trên repo `his-server` trong thư mục Backend của MedViet. (anh Hai)
- **R20** Dữ liệu trên server sao lưu được bằng cách chép một thư mục. (gina quyết)

## Design

### Tổng thể

```
 máy dev (Claude Code)                        VPS công ty                          máy BA (Claude Desktop)
 ┌────────────────────────┐                  ┌──────────────────────────┐          ┌────────────────────────┐
 │ his-server/            │  gói nộp (HTTPS) │ hub server (Bun + Hono)  │   MCP    │ plugin: cầu nối stdio  │
 │ hook post-commit ──────┼─────────────────►│  /api/submit             │◄─────────┤ giữ token của BA       │
 │ hook Stop (note)       │                  │  /mcp (Streamable HTTP)  │          │ hướng dẫn trả lời      │
 │ skill: index, ask      │◄── MCP ──────────┤  SQLite + thư mục data/  │          └────────────────────────┘
 │ engine: ctxhub-index   │                  └──────────────────────────┘
 └────────────────────────┘
```

Hai nửa: **plugin** chạy trên máy người dùng (index, nộp, hỏi), **hub server** trên VPS (nhận, lưu, trả lời có nguồn). Engine index chạy trên máy dev, output là một file JSON nhỏ; server không bao giờ thấy source.

### Engine index `ctxhub-index` (gina quyết, dựa trên quy ước thực tế của his-server)

**Nguyên tắc.** Không xây đồ thị gọi tổng quát. Xây index quanh thứ mà BA, dev, Jira và commit đều dùng chung: **mã chức năng** (`M02F00720`, `IAMF40030`…) và **phân hệ** (`M02`, `IAM`, `SAM`…). his-server đã đặt tên mọi thứ theo mã này: `Controllers/<PH>/<Mã>Controller.cs`, `Features/Command/<PH>/<Mã>Commands.cs`, `Features/Query/<PH>/<Mã>Queries.cs`, `Service/<PH>/`, entity `M02_Admission`, migration `20260724_M02F40010_LaborChart.sql`, báo cáo `R04R90001.repx`, test `HIS.Tests/<PH>/`, commit `fix(M02F30000): …`, nhánh `fix/PROJ-2498-…`. Engine khai thác đúng quy ước đó.

**Đầu vào.** Thư mục repo + cấu hình `ctxhub.json` trong repo (mẫu `conventions: "his-server"`; regex mã chức năng, thư mục loại trừ, nhánh chính). Engine chỉ đọc file `.cs`, `.sql`, `.md`, tên file `.repx`, và `git log`.

**Đầu ra: một file `index.json`** (cộng `summary.md` do agent viết), gồm các bảng:

| Bảng | Nội dung | Lấy từ đâu |
|------|----------|-----------|
| `features` | mã, phân hệ, tên nghiệp vụ, danh sách file thuộc về | mã trong tên file; tên nghiệp vụ từ `docs/wiki/02-function-and-code-reference-catalog.md` và comment đầu controller |
| `endpoints` | verb, route, controller, phương thức, command/query được `Send` | attribute `[Route]`, `[HttpGet("…")]`, lời gọi `_mediator.Send(new X.Y(…))` |
| `handlers` | command/query, handler, file:dòng, thân phương thức `Handle` | class trong `*Commands.cs` / `*Queries.cs` |
| `services` | interface, class, phụ thuộc constructor, phương thức public | `Service/<PH>/*.cs` |
| `entities` | tên bảng, thuộc tính, kiểu, quan hệ | `HIS.Core/EntityFramework/Entity/**` |
| `migrations` | ngày, mã chức năng, tên, câu lệnh DDL chính | tên file và nội dung `Migrations/*.sql` |
| `reports` | mã báo cáo, tên file | `REPORT/*.repx` (chỉ tên) |
| `tests` | file test, chức năng liên quan | `HIS.Tests/<PH>/*.cs` |
| `symbols` | class, phương thức, file:dòng, chữ ký, thân (xem mức giữ source) | tree-sitter C# |
| `calls` | phương thức A gọi phương thức B (phân giải theo tên trong cùng repo) | tree-sitter C#, phân giải theo tên lớp/interface; không phân giải kiểu đầy đủ |
| `commits` | 200 commit gần nhất chạm repo: hash, ngày, tác giả, message, mã chức năng và khoá Jira (`PROJ-1234`) trích từ message và nhánh, file đổi | `git log` |
| `docs` | file markdown trong `docs/`, cắt đoạn theo tiêu đề | đọc trực tiếp |

**Phân tích C#.** Dùng `tree-sitter-c-sharp` qua WebAssembly (`web-tree-sitter`) trong Bun: không cần cài .NET SDK trên máy BA hay VPS, parse 690 file dưới 10 giây. Chỉ trích class, interface, method, constructor, attribute, và lời gọi phương thức theo tên; không làm phân giải kiểu như Roslyn. Đủ cho "ai gọi X" ở mức tên; sai số chấp nhận và ghi rõ trong kết quả (`resolution: by-name`).

**Index tăng dần.** Engine lưu cache theo hash nội dung file trong `.ctxhub/cache/`; sau một commit chỉ parse file đổi, ghép lại `index.json` đầy đủ rồi nén gzip. Gói nộp luôn là index đầy đủ (để server không phải ghép), ước tính 3 đến 8MB nén cho his-server.

**Mức giữ source.** `symbol`: giữ thân phương thức của handler, service và controller (cần cho "bug do đâu"); không giữ nguyên file. Loại trừ theo `ctxhub.json`: `.env*`, `*.pem`, `*.key`, `appsettings.*.json`, `Deploy/Data/`, `bin/`, `obj/`. Quét secret bằng regex thông dụng trước khi đóng gói.

**Vì sao không dùng HIS.MCP có sẵn.** `HIS.MCP` (C#, Roslyn-free, đọc file tại chỗ) chỉ chạy trên máy có source, không tạo index mang đi được; nhưng các quy ước nó mã hoá (`ProjectStructureTools`) là tài liệu tham khảo cho engine.

### Thành phần phía server (gina quyết, trừ chỗ ghi khác)

**Nền tảng.** Dùng lại khung v0.1 trong repo này: Bun + TypeScript + Hono + MCP SDK (Streamable HTTP). Phần lưu trữ markdown-trong-git của v0.1 bị thay thế; `src/store.ts`, `sync.ts`, `templates.ts` và thư mục `hub/` gỡ bỏ ở change này. Nội dung trong `hub/` hiện chỉ là dữ liệu thử của chính dự án này, xoá thẳng, không di trú.

**Lưu trữ.** Thư mục `data/` trên VPS:
- `data/hub.sqlite` (`bun:sqlite`): tài khoản, dự án, gói nộp, và toàn bộ nội dung `index.json` của gói mới nhất mỗi repo-nhánh đổ vào các bảng cùng tên ở trên, cộng bảng `chunks` cho tài liệu và tóm tắt, FTS5 trên `chunks`, `features`, `symbols`, `commits`.
- `data/submissions/<id>/`: gói gốc (index.json.gz, summary.md, file tài liệu).
Sao lưu = chép `data/` (R20).

**Nhận gói.** `/api/submit` (multipart, giới hạn 50MB): kiểm token và vai; kiểm phiên bản engine; quét secret lần hai; lưu gói; nếu là `code-index` thì thay dữ liệu repo-nhánh đó trong SQLite bằng một transaction; lập chỉ mục `summary.md` và `docs` thành `chunks`. Trả id gói.

**Tài liệu.** PDF, DOCX chuyển sang văn bản bằng thư viện (chọn ở plan); markdown, txt giữ nguyên. Cắt đoạn theo tiêu đề hoặc 800 từ. Mỗi đoạn mang `source` = gói + tên file + số đoạn. Engine nhận diện mã chức năng xuất hiện trong đoạn và gắn vào `features`, nên đặc tả BA và code cùng mã sẽ tìm ra nhau. Không dùng embedding ở bản đầu.

**Xác thực.** Token `ch_<32 ký tự ngẫu nhiên>`, băm SHA-256 trong SQLite, header `Authorization: Bearer`. Admin cấp bằng CLI trên server: `hub-admin user add <tên> --role ba|dev|admin`, in token một lần; thu hồi bằng `hub-admin user revoke`. HTTPS qua reverse proxy (Caddy) trên VPS.

**Tool MCP (đọc, mọi vai):**

| Tool | Trả lời câu hỏi | Trả về |
|------|-----------------|--------|
| `hub_projects` | dự án có gì | dự án, repo, nhánh có index, gói mới nhất mỗi nhánh (commit, thời điểm, người nộp) |
| `hub_features(project, module?, query?)` | hệ thống có những chức năng gì | danh mục mã chức năng, tên nghiệp vụ, phân hệ, số endpoint/handler/entity |
| `hub_search(query, project?, kinds?)` | tính năng X có chưa | đoạn tài liệu, tóm tắt, chức năng, symbol, commit khớp; mỗi cái kèm `source` |
| `hub_feature(project, code, branch?)` | mọi thứ về M02F00720 | endpoint, handler, service, entity, migration, test, report, docs, 20 commit gần nhất, kèm `source` |
| `hub_symbol(project, name, branch?)` | hàm này ai gọi, gọi ai, làm gì | định nghĩa, thân, callers, callees, chức năng chứa nó |
| `hub_impact(project, target, branch?)` | sửa Z ảnh hưởng gì | callers nhiều cấp, endpoint và chức năng đi qua; ghi rõ `resolution: by-name` |
| `hub_timeline(project, author?, feature?, since?)` | dev A làm tới đâu | gói nộp và commit theo thời gian, mỗi gói có tóm tắt và mã chức năng chạm tới |
| `hub_get(source)` | cho xem nguồn | nội dung đầy đủ của một `source` |

**Tool MCP (ghi):**
- `hub_submit_document(project, filename, content, note?)` cho mọi vai kể cả `ba`: `content` là văn bản hoặc base64 của file BA thả vào chat; Claude Desktop đọc file đính kèm rồi gọi tool này, nên BA nộp được đặc tả mà không cần skill hay lệnh gì trên máy. Giới hạn 10MB.
- `hub_submit(kind, project, metadata, payload_path)` cho vai `dev` và `admin`: gói `code-index` và `session-note`; payload đi qua `/api/submit`, tool trả id gói.

**Thứ tự gói trên cùng repo-nhánh.** Server không có git, nên engine gửi kèm 50 hash tổ tiên gần nhất của commit được index. Khi nhận gói mới cho một repo-nhánh: nếu commit đang lưu nằm trong danh sách tổ tiên của gói mới thì gói mới thay thế; nếu commit của gói mới nằm trong tổ tiên đã lưu thì gói là "lùi", server lưu metadata nhưng không thay dữ liệu và trả 409 `stale`; nếu không bên nào là tổ tiên của bên kia (hai dev cùng nhánh chưa push) thì gói mới thay thế và được đánh dấu `divergent`, `hub_projects` hiện cờ này.

**Phiên bản engine.** Server và plugin dùng semver chung; server chấp nhận gói có cùng major, cảnh báo trong phản hồi khi minor của plugin thấp hơn server. Plugin phân phối từ chính repo này trên GitLab bằng `claude plugin add <git url>`; cập nhật bằng `claude plugin update`. Hook in cảnh báo cập nhật vào `.git/ctxhub.log` khi server báo.

**`instructions` của MCP server** (gửi mọi client lúc kết nối): dẫn nguồn cho mọi khẳng định; không có thì nói chưa có; kết thúc bằng gợi ý task khi người hỏi là BA; nêu rõ index từ commit nào, ngày nào; gọi `hub_features` trước khi đoán mã chức năng.

**Nhật ký.** Mọi lời gọi tool ghi tài khoản, tool, tham số, thời điểm, số kết quả, để admin biết ai hỏi gì và đánh giá chất lượng sau một tuần dùng thử.

### Thành phần phía người dùng: plugin `medviet-context-hub` (gina quyết)

Plugin Claude Code (thư mục `plugin/` trong repo này), cài bằng `claude plugin add`:
- `.mcp.json`: MCP server trỏ tới `https://<vps>/mcp`, token từ biến môi trường `CTXHUB_TOKEN`.
- Lệnh `ctxhub-index` (Bun, kèm plugin): engine ở trên; `ctxhub-index run` tạo `index.json.gz`; `ctxhub-index submit` gửi lên.
- Skill `index`: (1) chạy engine; (2) agent viết `summary.md` theo mẫu cố định (mã chức năng chạm tới, làm gì, làm tới đâu, còn gì, theo đặc tả nào, ticket); (3) quét secret; (4) nộp. Với tài liệu: nhận đường dẫn file, quét secret, nộp.
- Skill `ask`: cách trả lời có nguồn và gợi ý task (R12 đến R16), cho dev dùng trong Claude Code.
- Lệnh `setup`: tạo `ctxhub.json` (nếu chưa có) và hook git `post-commit` vào repo hiện tại. Hook chạy `ctxhub-index run && submit` tách tiến trình, không chặn commit, ghi log vào `.git/ctxhub.log`; tóm tắt của gói từ hook là message commit và mã chức năng trích ra, không có lời agent.
- Hook Claude Code `Stop`: chỉ kích hoạt khi có commit mới trong repo đã `setup` kể từ note gần nhất; khi đó hook trả `decision: block` kèm hướng dẫn, nên chính agent đang chạy viết `session-note` theo mẫu và gọi `hub_submit` rồi mới dừng. Tốn thêm một lượt của phiên, không tốn token riêng, không cần đăng nhập thêm. Không cần dev duyệt; nội dung không trích hội thoại; vẫn qua quét secret.

Cho BA trên Claude Desktop: Claude Desktop không cho gắn header vào MCP remote qua giao diện, nên plugin cung cấp **Desktop Extension** (`.mcpb`) đóng gói cầu nối stdio nhỏ (dùng `mcp-remote`) với ô nhập token lúc cài. Hướng dẫn trả lời nằm trong `instructions` của server (R13) nên không cần skill riêng phía Desktop.

### Luồng chính

**Dev commit xong.** Hook post-commit → `ctxhub-index run` (chỉ parse file đổi) → quét secret → gzip → POST `/api/submit` → server kiểm, lưu, thay dữ liệu repo-nhánh trong SQLite → trả id. Thất bại thì ghi log, không chặn commit.

**BA hỏi "màn hình chỉ định thuốc có cảnh báo tương tác chưa?"** Claude Desktop → cầu nối → `/mcp` với token BA → agent `hub_search("chỉ định thuốc tương tác")` → thấy `M02F00720` và `M02F01000` → `hub_feature` từng mã → ghép: kết luận, nguồn (file, dòng, commit, đặc tả), mục "Gợi ý task cho dev".

**Dev B thay dev A.** `hub_timeline(project, author=A)` → chuỗi gói, note và commit của A → `hub_get` gói mới nhất → `hub_feature` các mã A đang chạm → tiếp tục.

### Các quyết định về lưu giữ và nhánh (gina quyết)
- **Nhánh.** Hook nộp mọi nhánh. Server giữ dữ liệu index cho mỗi repo-nhánh; tool nhận `branch` tuỳ chọn, mặc định nhánh chính trong `ctxhub.json`. Nhánh không có gói mới trong 30 ngày bị xoá dữ liệu index (metadata gói vẫn giữ).
- **Lưu giữ.** Metadata và `summary.md` mọi gói giữ vĩnh viễn. File `index.json.gz` chỉ giữ cho 20 gói gần nhất mỗi repo-nhánh; gói cũ hơn đánh dấu `payload: pruned`. Tài liệu và session-note giữ toàn bộ. Đây là ngoại lệ duy nhất của R3.

### Xử lý lỗi
- Token sai hoặc thu hồi: 401, agent báo người dùng liên hệ admin.
- Vai `ba` gọi `hub_submit`: 403 kèm lý do.
- Gói lệch phiên bản engine, chứa secret, hoặc file hỏng: 422 kèm lý do; không lưu gì.
- Engine gặp file C# không parse được: bỏ qua file đó, ghi vào `index.json.warnings`; server hiện cảnh báo trong `hub_projects`.
- Tool không tìm thấy: trả về cấu trúc rỗng có trường `reason`, để agent phân biệt "không có" với "lỗi".

### Để cho người xây quyết
- Cấu trúc bảng SQLite chi tiết, thư viện trích văn bản PDF/DOCX, cách tổ chức mã nguồn engine và plugin, cấu hình Caddy, cách đóng gói `.mcpb`.

## Policies applied
Repo chưa có policy skill nào (`.agents/skills/policy-*` và `.claude/skills/policy-*` trống). Không áp dụng gì.

## Flagged concerns
- **Độ chính xác của `calls` phân giải theo tên.** Không có Roslyn nên "ai gọi X" có thể thừa (trùng tên) hoặc thiếu (gọi qua interface, generic, dynamic). Kết quả `hub_impact` ghi rõ `resolution: by-name`; agent phải nói "có thể" chứ không "chắc chắn". Nếu sau thử nghiệm thấy thiếu nhiều, phương án B là một tool .NET nhỏ dùng Roslyn chạy trên máy dev (dev đã có .NET SDK). Người quyết: anh Hai.
- **Danh mục tên nghiệp vụ phụ thuộc file wiki.** Tên chức năng bằng tiếng Việt lấy từ `docs/wiki/02-function-and-code-reference-catalog.md`; mã chức năng không có trong file đó sẽ chỉ có mã, không có tên. Team phải giữ file này cập nhật, hoặc BA nộp tài liệu có mã. Người quyết: anh Hai.
- **Mức giữ source `symbol`.** BA và PO nhìn thấy thân phương thức handler, service, controller qua tool. Nếu không mong muốn thì chọn `none`, đổi lại "bug do đâu" chỉ tới mức tên phương thức và luồng gọi. Người quyết: anh Hai.
- **Giả định chưa xác nhận: dữ liệu bệnh nhân không được vào hub.** R10 loại trừ `Deploy/Data/` và file seed theo tên; không nhận diện được dữ liệu bệnh nhân trong nội dung. Người quyết: anh Hai.
- **Hệ điều hành của dev.** Bản đầu chạy và kiểm thử trên macOS (máy anh Hai). his-server là .NET nên dev khác có thể dùng Windows; hook post-commit, cách đọc `CTXHUB_TOKEN`, cài Bun trên Windows mang sang change sau. Người quyết: anh Hai.

## Answers to open questions
- *Skill `index` nhận gì, có duyệt trước không?* Markdown, PDF, DOCX, TXT và gói index code; vào thẳng, không duyệt. Admin xoá gói sai bằng CLI. (gina quyết)
- *Hai người nộp tài liệu mâu thuẫn?* Giữ cả hai, mỗi gói có ngày và người nộp; tìm kiếm xếp gói mới hơn lên trước; agent nêu cả hai nếu lệch nhau. (gina quyết)
- *VPS nội bộ hay public, ai vận hành, backup?* VPS public có tên miền (anh Hai), nên TLS bằng Caddy + Let's Encrypt, không cần cài chứng chỉ lên máy BA. Anh Hai vận hành, backup là chép `data/`. Claude Desktop của BA là gói cá nhân (anh Hai), nên cài `.mcpb` không bị admin tổ chức khoá.
- *Thứ tự triển khai?* Toàn bộ phải chạy được trên máy local của anh Hai trước (server trên localhost, plugin trỏ vào localhost, index his-server thật), rồi mới đưa lên VPS. (anh Hai: "cần chạy dưới local ok trước đã")
- *Index Drive/Lark/Jira phạm vi và tần suất?* Không áp dụng: hub không tự nhập (R4).
- *Dùng GitNexus hay tự xây?* Tự xây, xoay quanh mã chức năng (R6). Index `his-server` trước. Re-index mỗi commit qua hook.
- *Lọc gì trước khi trả cho BA?* Loại trừ trong `ctxhub.json`; quét secret hai phía; mức giữ source `symbol`.
- *Có sinh tài liệu nghiệp vụ tự động không?* Danh mục chức năng (`hub_features`) sinh tự động từ quy ước đặt tên và wiki; sơ đồ luồng thì không.
- *Xác thực bằng gì?* Token riêng từng người, admin cấp (R1).
- *Tài liệu mâu thuẫn code thì tin bên nào?* Agent trình cả hai nguồn kèm ngày và commit, người đọc quyết.

## Out of scope
- Tự nhập từ GitLab, Lark, Drive, Jira; mọi tích hợp API với các hệ này.
- Hỗ trợ Codex, Gemini, Cursor và agent khác (MCP chuẩn nên không chặn họ).
- Lưu source code trên server.
- Phân giải kiểu đầy đủ kiểu Roslyn; đồ thị gọi tổng quát; luồng thực thi tự động kiểu GitNexus.
- Repo ngoài his-server (engine có cấu hình quy ước, nhưng chỉ kiểm chứng trên his-server).
- Tìm kiếm theo embedding.
- Giao diện web để duyệt hub.
- Đăng nhập OAuth, SSO Lark.
- Chỉnh sửa nội dung hub bằng tay dưới bất kỳ hình thức nào.
- Anti-goal: một hệ thống trả lời trôi chảy nhưng không chỉ ra được nguồn. Thà trả lời "chưa có" còn hơn.
