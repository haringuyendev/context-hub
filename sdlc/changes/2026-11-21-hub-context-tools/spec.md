# Spec: Bộ tool, hook, skill kiểu context-mode trong Context Hub

Nguồn: intent.md (accepted, Hai, 2026-11-21). Quyết định của anh Hai ghi trong intent mục Decisions; tìm kiếm gộp do anh chốt ngày 2026-11-21 ("Gộp như vậy nhé").

## Requirements

- **R1** Chỉ làm cho Claude Code. Codex và Antigravity giữ nguyên hành vi.
- **R2** Tool chạy script `hub_exec` thay `hub_run`: agent gửi một đoạn code (shell, JavaScript hoặc TypeScript chạy bằng bun) kèm `intent` (điều cần tìm), tùy chọn `cwd` (trong thư mục dự án) và thời gian chờ. Toàn bộ output được cất vào kho cục bộ; agent nhận tối đa 4.096 byte: cái script in ra nếu nhỏ, không thì phần khớp `intent`, dòng lỗi, đầu và cuối.
- **R3** `hub_run` bị gỡ khỏi danh sách tool. Lời gọi thay thế mà hook PreToolUse đưa cho agent giờ là `hub_exec` (language `shell`, code = lệnh gốc, `cwd` của hook).
- **R4** Tool gộp lệnh `hub_batch`: chạy lần lượt nhiều lệnh shell (mỗi lệnh có nhãn), cất output từng lệnh vào kho, rồi chạy một danh sách câu tìm trên chính các output đó; trả một câu trả lời tối đa 4.096 byte gồm trạng thái từng lệnh (mã thoát, kích thước) và kết quả tìm.
- **R5** (anh Hai 2026-11-21: "Tách hai tool") `hub_index` đưa một file trong dự án hoặc một đoạn văn bản vào kho output cục bộ (dùng chung kho với `hub_exec`), kèm nhãn; trả số đoạn đã cất. `hub_fetch` tải một URL `http(s)` vào cùng kho. URL không được trỏ tới địa chỉ nội bộ/loopback/link-local (kể cả sau chuyển hướng), trừ tên miền anh khai báo trong danh sách cho phép ở cấu hình hub (`fetch_allow`, anh Hai: "Chặn, có danh sách cho phép").
- **R6** Tìm kiếm gộp `hub_find_output` (giữ tên): một câu tìm trả về hai phần trong cùng một câu trả lời tối đa 4.096 byte:
  - các đoạn trong kho output cục bộ khớp câu tìm (toàn văn + mảnh tên như hiện có), được **xếp hạng thêm** nhờ index code: đoạn nhắc tới file/symbol/tính năng có trong index, hoặc tới file/symbol mà câu tìm nhắc tới, được ưu tiên;
  - các mục index code khớp câu tìm (file, symbol, tính năng, kèm nguồn repo/file/dòng/commit như mọi câu trả lời của hub).
  Đường dẫn dạng `file:dòng` và tên trong stack trace ở output được nối với file thật trong index khi có. Hub tắt hoặc repo chưa index thì vẫn trả phần kho output, kèm lý do thiếu phần code.
- **R7** Tool tra lại `hub_resume`: không tham số → khối trạng thái phiên tối đa 2.048 byte (việc đang làm, file đã sửa, lệnh gần nhất và kết quả, lỗi đang mở), mỗi dòng dài thay bằng con trỏ `seq`; có `seq` → trả nguyên dòng đó (tối đa 2.048 byte, dài hơn thì có lật trang). Dựa trên sổ phiên đã có của hub; không thay gói chuyển giao `<hub-data>` hiện có.
- **R8** Tool `hub_stats`: cho biết trong phiên này và 7 ngày qua bao nhiêu byte output đã giữ ngoài ngữ cảnh (gốc so với agent nhận), theo tool; số lấy từ kho cục bộ, cộng số của server nếu tới được. **Sửa 2026-11-21 (review F4):** server hiện chưa có chế độ đọc usage theo người dùng qua tool `hub`, nên dòng server ghi "không có"; khi server có chế độ đó thì mới hiện số (không cộng gộp).
- **R9** Tool `hub_doctor`: kiểm tra cài đặt, mỗi mục in ĐẠT hoặc lệnh sửa: cấu hình và token, hub tới được, kho mở được và có FTS5, hook đã đăng ký, context-mode có đang bật (đứng ngoài), quyền tool trong settings.
- **R10** Tool `hub_purge`: xóa dữ liệu kho cục bộ theo phiên, theo nhãn/nguồn, hoặc toàn bộ; bắt buộc tham số xác nhận; trả số mục đã xóa.
- **R11** Skill `doctor` và `stats` của plugin (tiếng Việt, tự kích hoạt khi người dùng hỏi "kiểm tra cài đặt hub", "hub tiết kiệm được bao nhiêu"); skill `ask` cập nhật để biết dùng `hub_find_output` gộp và `hub_exec`.
- **R12** Quyền: `hub_exec`, `hub_batch`, `hub_fetch`, `hub_purge` **không** được cho phép sẵn; Claude Code hỏi như mọi tool chạy lệnh. `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor` (chỉ đọc) và `hub_index` (chỉ file/văn bản trong dự án) được `init` cho phép sẵn và mang `readOnlyHint`. Lệnh shell khớp luật `Bash(...)` deny trong settings bị `hub_exec`/`hub_batch` từ chối (best effort, như luật hiện có). **Làm rõ 2026-11-21 (review F5):** `hub_index` được cho phép sẵn nhưng không mang `readOnlyHint` vì nó ghi vào kho cục bộ; bốn tool chỉ đọc mới mang `readOnlyHint`.
- **R13** Mọi nội dung vào kho đi qua bộ che secret; không đọc/cất các file secret (`.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*`); output thô không lên server; server chỉ nhận kích thước (bảng `usage`, mở rộng danh sách tên tool).
- **R14** Hook vẫn dưới 300 ms p95; hook lỗi thì cho qua.
- **R15** Viết lại từ hành vi, không chép mã context-mode (Elastic License 2.0).
- **R16** Bộ đo `bench/` công bằng hơn: chạy xen kẽ các cấu hình theo từng lượt, có một lượt làm nóng không tính cho mỗi cấu hình, và bộ câu có ít nhất 3 câu bắt buộc output lớn (chạy test có lỗi, tìm một dòng trong log lớn, tải một trang web). Đo trên máy anh Hai: cấu hình chỉ hub (đã tắt context-mode) không tốn hơn hub + context-mode, tính theo trung vị tổng, báo kèm min–max. (anh Hai 2026-11-21: "Báo cáo, không chặn merge") Kết quả đo là báo cáo, không phải điều kiện merge; change xong khi bộ đo đã sửa có test và có báo cáo đo trên máy anh, 5 lượt mỗi ô cộng một lượt làm nóng.

- **R17** (anh Hai 2026-11-21: "Làm luôn phần hub có luôn chỗ cho agents viết scripts luôn trong đợt này!") Script JavaScript/TypeScript chạy bằng `hub_exec` có sẵn đối tượng `hub` để làm trọn một chuỗi tra cứu trong một bước: `hub.find(q)`, `hub.symbol(name)`, `hub.impact(name)` (gọi tool `hub` của server như agent gọi), `hub.search(q, {id?})` (kho output cục bộ, như `hub_find_output`), `hub.read(path, {offset?, limit?})` (file trong dự án, từ chối file secret), `hub.fetch(url)` (cùng lớp chặn địa chỉ nội bộ và `fetch_allow` như `hub_fetch`). Kết quả trung gian không vào ngữ cảnh; agent chỉ nhận cái script in ra (≤ 4.096 byte, phần dư cất vào kho như mọi output của `hub_exec`).
- **R18** Script lưu và lấy lại kết quả có tên để dùng ở lượt sau: `hub.save(name, value)`, `hub.load(name)`, `hub.list()`. Giá trị là JSON tối đa 1 MB, theo từng dự án, giữ 7 ngày như kho output, qua bộ che secret khi lưu; `hub_resume` liệt kê các tên đã lưu (tên + kích thước + thời điểm).
- **R19** Lỗi trong một lệnh `hub.*` (hub tắt, quá giờ, file bị từ chối) ném lỗi có thông báo tiếng Việt trong script, không làm treo; mỗi lệnh gọi server chờ tối đa 5 s.

## Design

- **Đặt ở đâu**: mọi tool mới là tool cục bộ trong cầu nối MCP (`plugin/bin/mcp-bridge.ts`, `plugin/core/local-tools.ts`), giống `hub_run`/`hub_find_output` hiện có; chạy được khi hub tắt (trừ phần index code của R6 và phần server của R8).
- **`hub_exec` thay danh sách trắng**: vì Claude Code hỏi quyền cho `hub_exec`, không cần danh sách trắng lệnh của 0.3.0 (`runnable`); bỏ cổng đó. Giữ: `cwd` phải trong thư mục dự án, từ chối file secret, luật Bash deny, trần 50 MB, giết cả nhóm tiến trình khi hết giờ (quyết định của Claude). Script được ghi ra file tạm rồi chạy (`/bin/sh` hoặc `bun`), không qua `-c` chuỗi.
- **Ngôn ngữ**: shell, javascript, typescript (bun). Không hỗ trợ python (máy dev không bắt buộc có) (quyết định của Claude).
- **Tìm kiếm gộp**: cầu nối gọi tool `hub` mode `find`/`symbol` trên server (qua `/mcp` như các tool chuyển tiếp) song song với tìm kho cục bộ; trộn và xếp hạng tại cầu nối. Thời gian chờ phần server có giới hạn (để builder chọn, ≤ 1,5 s); quá giờ thì trả phần kho kèm lý do.
- **Xếp hạng**: điểm toàn văn của kho, cộng điểm khi đoạn chứa tên file/symbol mà phần index trả về hoặc mà câu tìm nhắc tới. Công thức cụ thể để builder chọn, có test thể hiện thứ tự.
- **`hub_resume`**: đọc sổ phiên cục bộ của plugin (`plugin/core/journal.ts`/`session-log.ts`) cho repo hiện tại; `seq` là số thứ tự bản ghi trong sổ đó.
- **Hook**: PreToolUse giữ quy tắc chặn của 0.3.0 (build/test, tải web, Read/cat file dữ liệu lớn), chỉ đổi lời gọi thay thế sang `hub_exec`. PostToolUse giữ thay output MCP bên thứ ba > 4 KB. Không thêm hook mới.
- **Bộ đo**: sửa `bench/run.ts` thứ tự chạy và lượt làm nóng; câu hỏi bắt buộc output lớn nằm ngoài repo (không đưa dữ liệu MedViet vào repo), repo chỉ có câu mẫu trên fixture.
- **Phiên** (quyết định của Claude): cầu nối không biết session id của Claude Code; hook ghi id phiên hiện tại vào kho (bảng nhỏ `current_session` theo repo), cầu nối đọc id đó; không có thì dùng sổ phiên sửa gần nhất của repo.
- **Ghi sổ phiên cho tool mới** (quyết định của Claude): `hub_exec`/`hub_batch` được ghi vào sổ phiên như lệnh (nhãn, mã thoát, id output trong kho; không ghi nội dung script). "Lỗi đang mở" = lệnh mới nhất mã thoát khác 0 chưa có lần chạy thành công sau đó. `seq` đã trôi khỏi sổ thì trả "đã trôi khỏi sổ". Đây là sửa trong hook hiện có, không thêm hook mới.
- **Số đo cục bộ** (quyết định của Claude): bảng `usage_local(session, tool, served, source, at)` trong kho, giữ 30 ngày, `hub_purge` không xóa. `hub_stats` hiện số cục bộ; số server hiện riêng một dòng (tổng của người dùng), không cộng gộp. `USAGE_TOOLS` trong `src/api.ts` thêm tên tool mới.
- **Script của `hub_exec`** (quyết định của Claude): file tạm trong thư mục cấu hình, chạy với `cwd` là dự án; thời gian chờ mặc định 120 s, tối đa 600 s. Luật Bash deny/ask chỉ áp cho shell; với JS/TS chỉ còn bước che secret trên output (best effort, ghi trong skill). Luật ask với shell: từ chối và bảo chạy bằng Bash.
- **Tìm kiếm gộp** (quyết định của Claude): lấy tối đa 100 ứng viên từ kho + kết quả server, xếp hạng tại cầu nối, cursor theo vị trí; ngân sách khoảng 2.400 byte phần kho, 1.600 byte phần code; có `id` thì bỏ phần code; câu tìm giống tên định danh hoặc `file:dòng` thì gọi `symbol`, còn lại gọi `find`; chờ server tối đa 1,2 s.
- **Kho** (quyết định của Claude): thêm cột `kind` (exec, batch, file, url, text, mcp) cho bảng outputs, nâng cấp DB cũ tại chỗ; index lại cùng nhãn + kind thì thay mục cũ; giữ hạn 7 ngày / 500 MB và ghi trong mô tả tool. `hub_purge` cần `confirm: true` và đúng một trong `session`, `label`, `all`.
- **URL** (quyết định của Claude): tối đa 5 lần chuyển hướng, kiểm từng bước; chỉ nhận text/*, JSON, XML; tối đa 5 MB, 15 s; HTML bỏ thẻ bằng regex đơn giản; PDF và nhị phân từ chối. Lỗ hổng DNS rebinding được chấp nhận và ghi lại.
- **Bộ đo** (quyết định của Claude): cấu hình hub trong `bench/` cho phép `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch` (chạy không người trực); mẫu "tải trang web" trong repo dùng `hub_exec` với fixture cục bộ. `init` cho phép sẵn năm tool: bốn tool chỉ đọc và `hub_index`. Kiểm `decidePre` còn dùng `runnable` không trước khi gỡ.
- **Để builder chọn**: tên trường chi tiết của từng tool, định dạng khối trạng thái, cách trình bày kết quả gộp.

- **Script gọi hub** (quyết định của Claude): `hub` được nạp vào script qua một file preload của plugin (`bun --preload`), đọc địa chỉ và token từ thư mục cấu hình như cầu nối; gọi thẳng `/mcp` (tool `hub`) và mở kho cục bộ. Chỉ có hàm đọc, tra cứu và `save/load/list`; hàm ghi lên hub (ghi chú, tri thức) để change sau trừ khi anh Hai yêu cầu. `hub_exec` vẫn không cho phép sẵn (script chạy mã tùy ý).

## Out of scope

- `ctx_upgrade` (hub cài qua marketplace).
- Codex, Antigravity, Claude Desktop.
- Đưa output thô lên server; kho tài liệu trên server cho URL.
- Quy tắc chặn lệnh nguy hiểm kiểu "Protect".
- Gỡ context-mode khỏi máy anh Hai: sau khi đo R16 đạt, theo quyết định của anh.

## Answers to open questions

- Phạm vi: bỏ `ctx_upgrade`, gộp `ctx_search` vào `hub_find_output` (anh Hai). → R6.
- `hub_run`: bị thay bằng `hub_exec` (anh Hai). → R2, R3.
- Resume: làm thêm tra từng dòng (anh Hai). → R7.
- Kho cho file/URL: dùng chung kho output cục bộ (anh Hai). → R5.
- Tìm kiếm gộp hay hai tool: gộp (anh Hai, 2026-11-21). → R6.

## Policies applied

Repo chưa có policy skill. Áp dụng AGENTS.md: dữ liệu runtime và test dùng thư mục tạm; log chỉ ghi kích thước; không python/timeout/curl/wget trong mã và test; `plugin/` không import ngoài `plugin/`; không đặt tên helper `declare`.

## Flagged concerns

- `hub_exec` chạy code tùy ý: an toàn dựa vào việc Claude Code hỏi quyền. Ở chế độ bypass, nó chạy như Bash. Đây là cùng mức rủi ro với `ctx_execute` (anh Hai chấp nhận 2026-11-20).
- R16 phụ thuộc bộ nhớ đệm prompt và dao động giữa các lượt; số lượt mỗi ô để plan chọn (ít nhất 3, khuyến nghị 5).
- Tìm kiếm gộp gọi server trong đường đi của tool: hub chậm có thể làm `hub_find_output` chậm theo; có thời gian chờ giới hạn.
