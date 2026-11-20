# Spec: Hộp cách ly output trong Context Hub (thay context-mode)

Nguồn: intent.md (accepted, Hai, 2026-11-20). Hướng do anh Hai chốt ngày 2026-11-20 ("oke, chốt!").

## Requirements

- **R1** Chỉ làm cho Claude Code. Codex và Antigravity giữ nguyên hành vi hiện tại.
- **R2** Lớp chặn trước (hook `PreToolUse`): các lệnh sau không được chạy thẳng mà bị từ chối kèm đúng lời gọi tool cách ly thay thế (tên tool và tham số điền sẵn, gồm lệnh gốc và chỗ để agent ghi điều cần tìm):
  - `WebFetch`;
  - Bash có `curl`, `wget`, hoặc gọi HTTP viết thẳng trong lệnh (ví dụ `fetch(`/`requests.` trong `bun -e`/`node -e`);
  - Bash chạy lệnh build hoặc test (`bun test`, `npm test`, `npm run build`, `dotnet build|test`, `tsc`, `cargo build|test`, `go test` và tương đương);
  - `Read` cả file khi file lớn hơn 16.384 byte, trừ file mã nguồn (Read có `offset`/`limit` được chạy bình thường);
  - Bash in nguyên một file (`cat`, `tail`, `head` không giới hạn dòng, `less`, `more`) khi file lớn hơn 16.384 byte.
- **R3** Lớp thay sau khi chạy (hook `PostToolUse`): output của `Bash`, `Read`, `Grep` và tool MCP lớn hơn 4.096 byte được cất vào kho và thay bằng một con trỏ ngắn (kích thước gốc, vài dòng đầu/dòng lỗi, cách tra lại). Không thay output của tool Context Hub (đã tự giới hạn) và của chính tool cách ly. **Sửa 2026-11-20 (review F3):** thử thật Task 1 cho thấy Claude Code chỉ cho `PostToolUse` thay output tool MCP (`updatedMCPToolOutput`), bỏ qua với Bash (docs/hook-contract.md hàng 11). Phạm vi chốt: chỉ thay output tool MCP bên thứ ba; Bash/Read/Grep không chèn con trỏ, tiết kiệm đến từ lớp chặn trước.
- **R4** Tool cách ly chạy lệnh hoặc đọc file, cất toàn bộ output vào kho, trả cho agent tối đa 4.096 byte: phần khớp với điều agent cần tìm nếu có, không thì phần đầu, phần cuối và các dòng lỗi.
- **R5** Tool tra lại: tìm trong kho theo từ khóa (toàn văn) và theo đường dẫn/tên, trả tối đa 4.096 byte, có lật trang như các tool hub khác.
- **R6** Kho output và chỉ mục chỉ nằm trên máy dev, dưới thư mục dữ liệu cục bộ của plugin; output thô không bao giờ gửi lên server. Kho tự dọn: xóa theo phiên khi phiên kết thúc lâu hơn 7 ngày, và tổng kích thước kho không vượt 500 MB (bỏ cũ nhất trước).
- **R7** Server chỉ nhận số đo: kích thước output gốc và kích thước agent nhận, ghi vào bảng `usage` hiện có (không ghi nội dung). Kết luận ngắn đi qua sổ phiên như hiện nay (đã che secret).
- **R8** Mọi nội dung vào kho đi qua bộ che secret trước khi lưu; không đọc hay cất `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*` (cùng danh sách của sổ phiên).
- **R9** Công tắc:
  - biến môi trường `CTXHUB_SANDBOX=0` tắt cả hai lớp (hook cho mọi lệnh đi qua như cũ);
  - `ctxhub.json` của repo có `"sandbox": false` thì tắt cho repo đó;
  - lệnh Bash bắt đầu bằng tiền tố `CTXHUB_RAW=1 ` được chạy thẳng, không chặn, không thay output.
- **R10** Tool cách ly là tool riêng, không gộp vào `hub`; `hub` vẫn `readOnlyHint: true`.
- **R11** Hook vẫn nhanh: p95 của `PreToolUse` và `PostToolUse` dưới 300 ms (đo như `tests/plugin-latency.test.ts`); hook lỗi thì cho lệnh đi qua và thoát 0, không làm hỏng phiên.
- **R12** Viết lại từ đầu, không chép mã context-mode (giấy phép Elastic License 2.0); chỉ dùng hiểu biết về hành vi đã ghi ở spec này.
- **R13** Luật trong AGENTS.md "hook không chặn hay sửa lệnh của agent" được sửa thành luật mới mô tả đúng R2, R3, R9, R11.
- **R14** Đo bằng `bench/` trên máy anh Hai, cùng 5 câu của ngày 2026-11-20: cấu hình chỉ hub (bản mới, đã tắt context-mode) không tốn hơn cấu hình hub + context-mode của đợt đo cuối 2026-11-20 ($0,85 cho Claude).

## Design

- **Tool chạy ở máy dev, trong cầu nối MCP của plugin.** Kho nằm trên máy dev (R6), nên tool cách ly và tool tra lại do `plugin/bin/mcp-bridge.ts` tự phục vụ tại chỗ, đứng cạnh các tool được chuyển tiếp tới server. Không qua server, không cần hub đang chạy để dùng hộp cách ly. Tên tool (quyết định của Claude): `hub_run` (chạy lệnh shell hoặc đọc file: `{ command? , path?, intent? }`) và `hub_find_output` (tra kho: `{ q, cursor? }`). `hub_run` không mang `readOnlyHint` (R10).
- **Kho** (quyết định của Claude): SQLite có FTS5 dưới thư mục dữ liệu của plugin (`~/.config/ctxhub/sandbox/` hoặc thư mục cấu hình hiện có của plugin), một bảng đoạn văn bản (mỗi đoạn tối đa 4.096 byte, cắt theo dòng) gắn với phiên, lệnh, thời điểm, kích thước. Hai cách tìm: từ ngữ và mảnh tên/đường dẫn.
- **Lớp chặn trước**: dùng cơ chế từ chối của `PreToolUse` của Claude Code (lý do từ chối chứa lời gọi thay thế). Lệnh khớp R2 nhưng đã có tiền tố `CTXHUB_RAW=1` hoặc đang tắt theo R9 thì cho qua.
- **Lớp thay sau khi chạy**: dùng khả năng của `PostToolUse` mà Claude Code cung cấp để thay hoặc thu gọn output (xem Flagged concerns). Nếu Claude Code không cho thay output của một loại tool, thì với loại đó chỉ chèn ngữ cảnh bổ sung là con trỏ, và ghi rõ giới hạn đó trong báo cáo đo.
- **Không chồng chéo với context-mode khi cả hai cùng bật**: khi phát hiện context-mode đang chạy (plugin context-mode có trong phiên), hộp cách ly của hub tự đứng ngoài (quyết định của Claude, tránh hai hook cùng chặn).
- **Bảo mật**: tool chạy lệnh chạy dưới quyền người dùng, trong thư mục dự án, như Bash bình thường; quyền hỏi của Claude Code vẫn áp dụng cho `hub_run`. "Cách ly" ở đây nghĩa là output ở ngoài ngữ cảnh, không phải hộp an ninh.
- **Kiểm trước khi làm (task đầu, quyết định của Claude)**: thử trên Claude Code 2.1.329 ba điều: (a) lý do từ chối của `PreToolUse` có tới model không; (b) `PostToolUse` thay được output của tool nào (dự kiến chỉ MCP qua `updatedMCPToolOutput`); (c) `Read` có `offset`/`limit` có thỏa điều kiện "đã đọc trước khi `Edit`" không. Kết quả ghi vào `docs/hook-contract.md`.
- **Nếu (b) chỉ được cho MCP** (quyết định của Claude): lớp thay sau khi chạy chỉ áp cho tool MCP của bên thứ ba; với Bash/Read/Grep không chèn con trỏ (chèn thêm chỉ làm tốn hơn). Tiết kiệm cho tool có sẵn đến từ lớp chặn trước.
- **Lời gọi thay thế** trong lý do từ chối dùng đúng tên đầy đủ `mcp__plugin_medviet-context-hub_context-hub__hub_run` kèm tham số điền sẵn.
- **Cầu nối MCP** (quyết định của Claude): `plugin/bin/mcp-bridge.ts` đọc JSON-RPC, tự trả `tools/call` của `hub_run`, `hub_find_output`, gộp hai tool vào `tools/list` của server, và vẫn liệt kê hai tool này khi hub tắt; mọi thứ khác chuyển tiếp như cũ.
- **Nơi lưu**: `<thư mục cấu hình plugin>/sandbox/store.db` (`CTXHUB_CONFIG_DIR` hoặc `~/.config/ctxhub`); test dùng thư mục tạm qua `CTXHUB_CONFIG_DIR`. AGENTS.md ghi thêm luật dữ liệu cục bộ này.
- **Hook**: thêm `PreToolUse` (matcher `Bash|Read|WebFetch`) vào `plugin/hooks/hooks.json`, đi qua cùng `hook.ts` (chung hạn giờ và đường lỗi thì cho qua); logic ở `plugin/core/sandbox.ts`. Hook chặn không mở SQLite, chỉ `stat` file. `hub_run` được ghi vào sổ phiên như Bash/Read (chỉ lệnh/đường dẫn, không ghi output) và `hub_run` đọc file cũng có gợi ý file như Read.
- **Phát hiện context-mode**: đọc `enabledPlugins` trong settings người dùng/dự án, có khóa bắt đầu `context-mode@` thì hộp cách ly hub đứng ngoài; không chắc thì coi như không chạy; `CTXHUB_SANDBOX=force` ép bật.
- **Khớp lệnh (R2)**: tách lệnh theo `&&`, `;`, `|`; chỉ chặn khi động từ nằm trong danh sách và không có giới hạn output (`head -n`, `| head`, `| grep`, `| wc`, `> file`); nghi ngờ thì cho qua. Có bộ test cả chặn đúng lẫn chặn nhầm.
- **Read luôn cho qua**: ảnh (png, jpg, gif, webp), pdf, ipynb, file nhị phân (có byte NUL trong 512 byte đầu).
- **Dọn kho**: khi phiên kết thúc và lười khi gọi `hub_run`; kiểm trần 500 MB lúc ghi.
- **Số đo (R7)**: cầu nối gửi kích thước lên server qua đường POST sẵn có khi hub chạy; hub tắt thì bỏ, không xếp hàng.
- **Đo R14**: đạt khi trung vị tổng 5 câu của Claude chỉ hub ≤ $0,85, báo kèm min–max; thêm một câu có output test dài để lớp chặn được dùng tới.
- **Quyền `hub_run`** (anh Hai, 2026-11-20: "Cho phép sẵn"): cài plugin thì thêm `mcp__plugin_medviet-context-hub_context-hub__hub_run` vào danh sách cho phép của Claude Code (và bộ đo `bench/`), để không hỏi mỗi lần và `claude -p` dùng được. **Bổ sung (review F2, anh Hai 2026-11-20: "Cầu nối tự kiểm luật Bash"):** lệnh khớp luật `Bash(...)` trong `permissions.deny` hoặc `permissions.ask` của settings (người dùng, dự án, local) thì hook không chuyển sang `hub_run` (để Claude Code tự hỏi/chặn như cũ), và `hub_run` từ chối chạy lệnh đó. **Siết thêm (re-review F2, anh Hai 2026-11-20: "Chỉ chạy loại lệnh hook chuyển"):** `hub_run` với `command` chỉ chạy khi quy tắc chặn xếp lệnh vào loại build/test, tải web hoặc in file và lệnh phân tích được rõ ràng; từ chối (bảo agent chạy bằng Bash) khi: không thuộc loại nào, có `$(`, backtick, `bash -c`/`sh -c`/`env`/`command`/`eval`/`exec`, nhóm `(…)`/`{…}`, dấu `&` đơn hoặc `|&`, tiền tố gán biến (`X=1 cmd`, kể cả `CTXHUB_RAW=1`), hoặc khớp luật deny/ask. Luật dự án đọc theo thư mục cầu nối khởi động (thư mục dự án Claude Code), không theo `cwd` agent đưa; `cwd` phải nằm trong thư mục dự án đó. **Chốt cuối (anh Hai 2026-11-20, "Oke chốt!", sau khi thấy context-mode cũng không cho phép sẵn `ctx_execute`):** bỏ cho phép sẵn `hub_run` — Claude Code hỏi quyền như mọi tool (chế độ bypass vẫn chạy thẳng); danh sách trắng giữ làm lớp phụ; `hub_find_output` vẫn cho phép sẵn; bộ đo cho phép `hub_run` riêng. Rủi ro còn lại (đã biết): build tool chạy code trong dự án.
- **Read file mã nguồn** (anh Hai, 2026-11-20: "Cho đọc file mã nguồn"): Read cả file mã nguồn (đuôi code như .cs, .ts, .tsx, .js, .jsx, .py, .go, .rs, .java, .kt, .swift, .sql, .css, .scss, .html, .vue, .svelte) không bị chặn ở bất kỳ kích thước nào; R2 chỉ chặn log, JSON, dữ liệu và file sinh ra.
- **Để lại cho người làm**: ngưỡng chính xác của từng loại lệnh trong R2 (danh sách lệnh build/test cụ thể), cách chọn "phần khớp" ở R4, định dạng con trỏ ở R3.

## Out of scope

- Codex, Antigravity, Claude Desktop.
- Đưa output thô lên server hoặc chia sẻ giữa máy.
- Phần "nhật ký và khôi phục sau nén" của context-mode: hub đã có sổ phiên và gói chuyển giao.
- Quy tắc chặn lệnh nguy hiểm (kiểu "Protect" của context-mode).
- Gỡ context-mode khỏi máy anh Hai: làm sau khi đo R14 đạt, theo quyết định của anh.

## Answers to open questions

- Kho output ở đâu: máy dev cho output gốc và chỉ mục; server chỉ số đo và kết luận ngắn (anh Hai, 2026-11-20). → R6, R7.
- Chặn những lệnh nào: theo danh sách và ngưỡng ở R2, hai lớp như context-mode (anh Hai, 2026-11-20). → R2, R3.
- Công tắc: có, ba mức (biến môi trường, theo repo, tiền tố từng lệnh) (anh Hai, 2026-11-20). → R9.
- Codex/Antigravity: ngoài phạm vi (anh Hai, 2026-11-20).

## Policies applied

Repo chưa có policy skill (`.agents/skills/policy-*` không có). Áp dụng AGENTS.md: dữ liệu runtime và test dùng thư mục tạm; token chỉ lưu dạng hash; log ghi kích thước, không ghi nội dung; không dùng `python`, `timeout`, `curl`, `wget` trong mã và test; không đặt tên helper `declare`; `plugin/` không import gì ngoài `plugin/`. Luật "hook không chặn hay sửa lệnh" được thay theo R13.

## Flagged concerns

- **Claude Code có cho hook `PostToolUse` thay output của Bash/Read không**: chưa kiểm. Hook có thể chỉ thay được output của tool MCP, còn với Bash/Read chỉ chèn thêm ngữ cảnh. Nếu vậy R3 chỉ đạt một phần cho Bash/Read và phần tiết kiệm chủ yếu đến từ lớp chặn trước. Người làm phải kiểm trên Claude Code 2.1.329 trước khi viết lớp này và báo lại.
- **Chặn rộng có thể làm agent khó chịu**: lệnh build/test bị chặn mọi lần; nếu agent thường cần thấy output đầy đủ, nó phải dùng `CTXHUB_RAW=1`. Đo R14 sẽ cho thấy.
- **Đo R14 dựa trên số của một đợt (3 lượt mỗi ô)**, dao động lớn; kết luận cần đọc kèm khoảng min–max.
