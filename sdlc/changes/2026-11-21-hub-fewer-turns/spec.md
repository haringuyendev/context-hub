# Spec: Chế độ gộp sẵn của tool `hub` để bớt lượt

Nguồn: intent.md (accepted, Hai, 2026-11-21). Anh Hai chốt 2026-11-21: "Làm cách 1" (chế độ gộp sẵn trong tool `hub`, không làm script mẫu trong skill); không làm hook nhắc, làm như context-mode (mô tả tool + instructions) rồi đo.

## Requirements

- **R1** Tool `hub` (server, `src/hub-tool.ts`) có thêm hai chế độ gộp sẵn, chỉ đọc:
  - `feature` (q = mã tính năng như `M02F00720` hoặc tên tính năng): trong một lần gọi trả về endpoint (phương thức + đường dẫn + handler, có nguồn), các hàm mà handler gọi tới (một tầng hoặc theo luồng), bảng/entity được dùng, file chính; kèm nguồn repo/file/dòng/commit như mọi câu trả lời code của hub.
  - `overview` (q = tên hàm/symbol, đường dẫn file hoặc `file:dòng`): trong một lần gọi trả về symbol đã giải (file, dòng), nơi gọi trực tiếp, hàm được gọi, endpoint/tính năng bị ảnh hưởng (theo `impact`), các thay đổi gần đây của file (theo `changes`), ghi chú/tri thức liên quan nếu có.
- **R2** Mỗi chế độ gộp sẵn trả lời tối đa 4.096 byte như các chế độ khác. Khi vượt, giữ ưu tiên theo thứ tự đã nêu ở R1 (phần đầu danh sách quan trọng hơn), phần còn lại gói trong `more` để gọi tiếp đúng chế độ đó; không bao giờ cắt giữa một mục.
- **R3** Tên trùng (nhiều symbol cùng tên) trả về danh sách ứng viên như `symbol` hiện có, để agent gọi lại với tên đầy đủ; repo chưa index đồ thị trả lý do rõ như các chế độ hiện có.
- **R4** Mô tả tool `hub` và `instructions` server gửi lúc mở phiên (`src/mcp.ts` `instructionsFor`) nêu rõ: câu hỏi về một tính năng → `hub` mode `feature`; câu "sửa X ảnh hưởng gì / X được dùng ở đâu" → mode `overview`; gọi một lần trước khi tự nối nhiều chế độ hoặc `grep`. Viết ngắn, tiếng Việt, đặt trước danh sách chế độ cũ.
- **R5** Skill `ask` của plugin nêu cùng quy tắc ở R4 (một hai dòng), không thêm script mẫu.
- **R6** Không thêm hook mới; không đổi quyền: tool `hub` vẫn chỉ đọc, đã được cho phép sẵn.
- **R7** Không làm chậm server đáng kể: mỗi lần gọi chế độ gộp sẵn trên hub có dữ liệu cỡ his-server trả lời dưới 1 giây (đo trong test hiệu năng sẵn có hoặc test mới trên dữ liệu tổng hợp).
- **R8** Đo lại bằng bộ 8 câu (`~/.ctxhub/bench/2026-11-21-tools`) với cùng cách đo (5 lượt + làm nóng, xen kẽ hub/real có context-mode, ghi model). Báo cáo số lượt và token đọc lại theo từng câu, mục tiêu chính là `anh-huong` (mốc: 25 lượt, 390k token đọc lại, $0,77 với claude-fable-5-2). Kết quả chỉ báo cáo, không chặn merge (như change trước).
- **R9** Chỉ làm cho Claude Code ở phần plugin (skill); phần server dùng chung cho mọi agent nên Codex/Antigravity được hưởng tự nhiên, không cần đổi gói của chúng.

## Design

- **Ghép từ truy vấn sẵn có** (quyết định của Claude): `feature` dựng trên truy vấn của `hub_feature` (endpoint, handler, bảng) và `findFlows`; `overview` dựng trên `symbol`, `graphImpact` và lịch sử thay đổi (`changes`) đã có, cộng tìm ghi chú/tri thức theo file. Không thêm bảng hay index mới.
- **Một hàm cắt chung** (quyết định của Claude): mỗi chế độ dựng danh sách mục đã xếp ưu tiên rồi dùng cơ chế cắt theo mục + `more` sẵn có của `hub` (`MODE_BYTES`), mới thêm `feature` và `overview` = 4.096.
- **Bảng của tính năng** (quyết định của Claude): lấy từ `getFeature().entities` (khớp tên bảng trong thân symbol của tính năng), gắn `resolution: "by-name"` — nghĩa là "có thể", skill/instructions nhắc ghi "có thể". Không dùng cạnh `uses_entity` của đồ thị.
- **Phân giải tính năng** (quyết định của Claude): `q` khớp đúng mã → dùng mã; không thì `listFeatures`: một kết quả tự chọn, nhiều kết quả trả `candidates` (code, name) với `reason: "ambiguous"`, không tự chọn thay agent.
- **Hàm được gọi của tính năng** (quyết định của Claude): callees một tầng của method `Handle` của handler (hoặc method controller khi không có handler) qua `getSymbol` tên đầy đủ, cộng các flow khi có `g_flow`; thiếu đồ thị thì `graph: "absent"`; tối đa 10 mục mỗi phần. "File chính" = 5 file đầu theo thứ tự `files_json`.
- **Ba nhánh của `overview`** (quyết định của Claude): symbol → `getSymbol` + impact; đường dẫn → `fileHistory` (ghi chú, tri thức, commit, tính năng) + impact của tối đa 3 symbol hàng đầu trong file; `file:dòng` → tách `:\d+# Spec: Chế độ gộp sẵn của tool `hub` để bớt lượt

Nguồn: intent.md (accepted, Hai, 2026-11-21). Anh Hai chốt 2026-11-21: "Làm cách 1" (chế độ gộp sẵn trong tool `hub`, không làm script mẫu trong skill); không làm hook nhắc, làm như context-mode (mô tả tool + instructions) rồi đo.

## Requirements

- **R1** Tool `hub` (server, `src/hub-tool.ts`) có thêm hai chế độ gộp sẵn, chỉ đọc:
  - `feature` (q = mã tính năng như `M02F00720` hoặc tên tính năng): trong một lần gọi trả về endpoint (phương thức + đường dẫn + handler, có nguồn), các hàm mà handler gọi tới (một tầng hoặc theo luồng), bảng/entity được dùng, file chính; kèm nguồn repo/file/dòng/commit như mọi câu trả lời code của hub.
  - `overview` (q = tên hàm/symbol, đường dẫn file hoặc `file:dòng`): trong một lần gọi trả về symbol đã giải (file, dòng), nơi gọi trực tiếp, hàm được gọi, endpoint/tính năng bị ảnh hưởng (theo `impact`), các thay đổi gần đây của file (theo `changes`), ghi chú/tri thức liên quan nếu có.
- **R2** Mỗi chế độ gộp sẵn trả lời tối đa 4.096 byte như các chế độ khác. Khi vượt, giữ ưu tiên theo thứ tự đã nêu ở R1 (phần đầu danh sách quan trọng hơn), phần còn lại gói trong `more` để gọi tiếp đúng chế độ đó; không bao giờ cắt giữa một mục.
- **R3** Tên trùng (nhiều symbol cùng tên) trả về danh sách ứng viên như `symbol` hiện có, để agent gọi lại với tên đầy đủ; repo chưa index đồ thị trả lý do rõ như các chế độ hiện có.
- **R4** Mô tả tool `hub` và `instructions` server gửi lúc mở phiên (`src/mcp.ts` `instructionsFor`) nêu rõ: câu hỏi về một tính năng → `hub` mode `feature`; câu "sửa X ảnh hưởng gì / X được dùng ở đâu" → mode `overview`; gọi một lần trước khi tự nối nhiều chế độ hoặc `grep`. Viết ngắn, tiếng Việt, đặt trước danh sách chế độ cũ.
- **R5** Skill `ask` của plugin nêu cùng quy tắc ở R4 (một hai dòng), không thêm script mẫu.
- **R6** Không thêm hook mới; không đổi quyền: tool `hub` vẫn chỉ đọc, đã được cho phép sẵn.
- **R7** Không làm chậm server đáng kể: mỗi lần gọi chế độ gộp sẵn trên hub có dữ liệu cỡ his-server trả lời dưới 1 giây (đo trong test hiệu năng sẵn có hoặc test mới trên dữ liệu tổng hợp).
- **R8** Đo lại bằng bộ 8 câu (`~/.ctxhub/bench/2026-11-21-tools`) với cùng cách đo (5 lượt + làm nóng, xen kẽ hub/real có context-mode, ghi model). Báo cáo số lượt và token đọc lại theo từng câu, mục tiêu chính là `anh-huong` (mốc: 25 lượt, 390k token đọc lại, $0,77 với claude-fable-5-2). Kết quả chỉ báo cáo, không chặn merge (như change trước).
- **R9** Chỉ làm cho Claude Code ở phần plugin (skill); phần server dùng chung cho mọi agent nên Codex/Antigravity được hưởng tự nhiên, không cần đổi gói của chúng.

## Design

- **Ghép từ truy vấn sẵn có** (quyết định của Claude): `feature` dựng trên truy vấn của `hub_feature` (endpoint, handler, bảng) và `findFlows`; `overview` dựng trên `symbol`, `graphImpact` và lịch sử thay đổi (`changes`) đã có, cộng tìm ghi chú/tri thức theo file. Không thêm bảng hay index mới.
- **Một hàm cắt chung** (quyết định của Claude): mỗi chế độ dựng danh sách mục đã xếp ưu tiên rồi dùng cơ chế cắt theo mục + `more` sẵn có của `hub` (`MODE_BYTES`), mới thêm `feature` và `overview` = 4.096.
, tìm symbol bao dòng đó rồi theo nhánh symbol; trùng tên → `candidates` như `symbol`.
- **Thay đổi gần đây** (quyết định của Claude): commit theo file từ `fileHistory` (tối đa 5), không gọi `timeline` (quét cả project).
- **Impact nhúng** (quyết định của Claude): giữ `risk`, `counts`, `flows`, `routes`, `cross_repo`, `epistemic`, `staleness` và chỉ tầng 1 (tối đa 10 symbol); phần còn lại vào `more`.
- **Cắt trả lời** (quyết định của Claude): lấy dữ liệu thô từ hàm truy vấn (không qua `impactReply`/`findFlows` đã phân trang), dựng một danh sách `lists` theo thứ tự ưu tiên rồi gọi `pageObject` một lần với 4.096 byte; cursor khóa `hub:feature`/`hub:overview`.
- **Phạm vi và staleness** (quyết định của Claude): dùng `projectOf`, scope và `staleness` như `find`/`symbol` (hub nhiều dự án vẫn trả 422 `missing_field:project` như hiện tại).
- **Hiệu năng (R7)** (quyết định của Claude): test mới trên dữ liệu tổng hợp (`tests/hub-synthetic.ts`) — p95 mỗi chế độ dưới 1 s; chú ý `tableLinks` quét thân symbol.
- **Tài liệu**: cập nhật AGENTS.md (số chế độ của `hub`), skill `ask` (chỗ đang ghi "6 chế độ"), test mô tả tool hiện có (`tests/server-hub-tool.test.ts`). Phiên bản plugin nâng theo skill (0.5.0); server cùng repo.
- **Để builder chọn**: tên trường chi tiết trong câu trả lời, số tầng gọi tối đa (gợi ý 1 tầng trực tiếp + luồng đã có), số mục tối đa mỗi phần.

## Out of scope

- Script mẫu `hub.*` trong skill (anh Hai chọn cách 1).
- Hook nhắc khi gọi `hub` nhiều lần (anh Hai: làm như context-mode trước, đo rồi tính).
- Đổi quyền `hub_exec`.
- Dạng câu gộp khác ngoài `feature` và `overview`.

## Answers to open questions

- Lệnh gộp sẵn: thêm chế độ mới cho tool `hub` (anh Hai, 2026-11-21: "Làm cách 1 em nhé"). → R1–R4.
- Hook nhắc: không làm trong change này (anh Hai, 2026-11-21: "Đồng ý"). → R6.

## Policies applied

Repo chưa có policy skill. Áp dụng AGENTS.md: mọi khẳng định có nguồn; trả lời ≤ 4 KB; test dùng thư mục tạm; không dữ liệu MedViet trong repo; test đỏ thì sửa code.

## Flagged concerns

- Agent có thể vẫn không chọn chế độ mới nếu mô tả chưa đủ rõ; R8 đo đúng điều này.
- Câu `anh-huong` trong bộ đo là dạng "sửa X ảnh hưởng gì" nên phù hợp `overview`; các câu khác có thể không đổi.
