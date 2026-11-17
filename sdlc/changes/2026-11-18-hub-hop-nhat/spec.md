# Spec: Context Hub hợp nhất, lát 0 và lát 1 (thước đo; hub trả lời gọn)
From: intent.md (2026-11-18). Status: draft.

Change này chỉ làm hai lát đầu của lộ trình anh Hai đã đồng ý ngày 2026-11-18 ("oke em ơi!" cho thứ tự lát 0 → 5, bắt đầu từ lát 0 và 1, thước đo là bộ câu hỏi benchmark). Các lát sau là change riêng, xem Out of scope.

Số đo nền (hub thật của anh Hai, 2026-11-18, chỉ đọc):
- `hub_projects`: 14.795 byte (37 dòng repo–nhánh, mỗi dòng 362 byte, trong đó `source` lặp lại repo, nhánh, commit).
- `hub_feature M02F00720`: 178.197 byte.
- `hub_features` không lọc: 90 mục, 28.252 byte. Với từ khóa "kê đơn", "Prescription", "login": rỗng. Bảng `features` có cột `name` nhưng dữ liệu là null; tính năng chỉ tìm được theo mã (`M02F00720`).
- `hub_search`: 20 kết quả khoảng 9 KB; mỗi kết quả mang một `source` khoảng 250 byte.
- Claude Code có bật context-mode 2.2.0: kết quả tool MCP trên 4.096 byte bị thay bằng một con trỏ (đo: 14.408 byte của `hub_projects` còn 422 byte tới model).
- Câu "API kê đơn ở his-server": Codex có hub 729k token đầu vào cộng dồn, 40 lần gọi hub; Codex không hub 431k; Claude Code có hub không gọi hub lần nào.

## Requirements

### Lát 0: thước đo
- **R1** Có một bộ chạy benchmark trong repo, chạy bằng một lệnh, hỏi cùng một danh sách câu hỏi qua Claude Code và Codex ở chế độ không giao diện, mỗi câu ít nhất 3 lần cho mỗi cấu hình, và in một bảng: thời gian, số vòng gọi model, token, chi phí, số lần gọi từng tool, điểm đúng. (Claude quyết: số lần mặc định là 3, đổi được bằng tham số.)
- **R2** Cấu hình đo gồm: không công cụ nhớ; chỉ hub; và cấu hình thật của anh Hai (hub cùng context-mode và deja). Mỗi cấu hình tắt mọi plugin, hook, MCP server khác.
- **R3** Agent trong benchmark không sửa được gì: tool sửa file bị cấm; lệnh `git` chỉ được chạy các lệnh con chỉ đọc (kể cả dạng `git -C <đường dẫn> …`), mọi lệnh con khác bị từ chối trước khi chạy. Lần đo trước cấp sai mẫu quyền nên `git` bị từ chối ở mọi cấu hình; lỗi đó không được lặp lại: một lượt chạy có lệnh `git` chỉ đọc bị từ chối là lượt hỏng và bảng phải báo.
- **R4** Mỗi câu hỏi có đáp án mẫu là một danh sách mục phải có (ví dụ tên endpoint); điểm đúng là tỉ lệ mục có mặt trong câu trả lời, tính bằng máy. Câu chưa có đáp án mẫu thì bảng ghi "chưa chấm", không ghi điểm.
- **R5** Chi phí được báo theo cùng một cách cho hai agent: Claude Code dùng số tiền nó tự báo; Codex dùng token đầu vào không cache cộng token đầu ra, kèm số token cache để tham khảo. Bảng ghi trung vị của các lần chạy, và giá trị nhỏ nhất, lớn nhất.
- **R6** Câu hỏi và đáp án về repo của MedViet không nằm trong repo này: bộ chạy đọc chúng từ một file do người chạy chỉ ra. Repo chỉ kèm một bộ câu hỏi mẫu trên repo giả `tests/fixtures/mini-his`. (Lý do: hub hướng tới mã nguồn mở.)
- **R7** Kết quả thô của mỗi lượt được ghi ra thư mục do người chạy chỉ ra, ngoài git.

### Lát 1: hub trả lời gọn
- **R8** Mọi câu trả lời của mọi tool đọc không vượt 4.096 byte (tính trên chuỗi JSON gửi cho agent). Câu trả lời gồm các mục nguyên vẹn, không cắt giữa mục. Khi còn dữ liệu chưa đưa, câu trả lời có trường `more` chứa đúng lời gọi tiếp theo (tên tool và tham số) để lấy phần kế. (Số 4.096 lấy từ ngưỡng đo được của context-mode đang cài; Claude quyết.)
- **R9** `hub_projects` trả danh sách project và tên repo, không kèm chi tiết từng nhánh; chi tiết một repo lấy bằng `hub_state`. Trên hub của anh Hai, câu trả lời dưới 1.500 byte.
- **R10** `hub_features` tìm được tính năng theo từ khóa, không chỉ theo mã: khớp trên mã tính năng, module, tên controller, tên và đường dẫn endpoint, tên handler, tên entity, tiêu đề tài liệu gắn với tính năng, và tên gọi do người hoặc agent đặt (R11). Tên định danh được tách thành từ (`AddPrescription` → "add", "prescription"); tiếng Việt khớp cả có dấu lẫn không dấu. Kiểm: trên hub của anh Hai, "prescription" trả về `M02F00720` trong 5 kết quả đầu.
- **R11** Một tính năng có thể được đặt tên gọi (ví dụ "Kê đơn thuốc" cho `M02F00720`) qua tool ghi sẵn có; tên gọi đó được `hub_features` tìm thấy từ lần sau, với mọi agent. Tên gọi mang nguồn: ai đặt (agent nào), lúc nào. Đây là bước đầu của "điều một agent đã tìm ra thì agent khác dùng lại được". Claude quyết các điểm sau:
  - Cách ghi: `hub_submit` kind `knowledge` với tham chiếu tới mã tính năng (`refs.features`), không thêm tool mới.
  - Quy tắc: tiêu đề của mọi mục tri thức đang active có `refs.features` trở thành văn bản tìm kiếm của các tính năng đó. Hai agent đặt hai tên khác nhau thì cả hai cùng tìm được. Mục bị thay thế hoặc cho nghỉ thì tên của nó không còn được tìm.
  - Quyền ghi giữ như hiện nay (dev và admin); BA đặt tên là việc sau.
- **R12** `hub_feature` mặc định trả bản tóm tắt trong giới hạn R8: danh sách endpoint (verb và đường dẫn) cùng số lượng handler, entity, test, tài liệu, commit; từng phần lấy riêng bằng tham số `section`, có phân trang theo R8. Khi một tính năng có mặt trên nhiều nhánh của cùng repo, bản tóm tắt lấy một nhánh (nhánh được hỏi, nếu không thì nhánh mặc định của repo, nếu không có thì nhánh nộp gần nhất) và ghi tên các nhánh còn lại, không lặp nội dung. Kiểm: `hub_feature M02F00720` trả đủ 17 endpoint của tính năng đó trong một lần gọi (đo trên hub của anh Hai: 17 endpoint khoảng 800 byte; tính năng nhiều endpoint nhất có 44).
- **R13** Kết quả `hub_search` gọn: mỗi kết quả mang hai trường thay cho đối tượng `source`: `ref`, một chuỗi ngắn mã hóa đủ để lấy lại đúng nguồn với mọi loại nguồn (code, tài liệu, ghi chú, commit, tri thức); và `at`, chuỗi cho người đọc (repo và file:dòng khi có). `hub_get` nhận `ref`, và vẫn nhận đối tượng `source` cũ. Số kết quả mỗi trang là số mục vừa trong R8.
- **R14** Các tool đọc còn lại (`hub_symbol`, `hub_impact`, `hub_timeline`, `hub_get`, `hub_state`, `hub_file`) tuân R8; `hub_get` trả nội dung theo khoảng dòng.
- **R15** Câu trả lời rỗng vẫn nói lý do và gợi ý bước kế như hiện nay.
- **R16** Tổng kích thước phần khai báo tool (`tools/list`) giảm ít nhất 30% so với hiện tại, đo bằng byte. Tên 13 tool giữ nguyên trong change này. (Claude quyết: việc gộp tool để sang lát "dẫn agent tới hub", vì đổi tên tool làm hỏng các bản đã cài cho Codex, Antigravity và Claude Desktop.)
- **R17** Mọi luật hiện có giữ nguyên: 13 tool; tool đọc mang nhãn chỉ đọc; che secret; log tool ghi kích thước, không ghi nội dung; các giới hạn byte của hook (khối trạng thái 4.096, recall 2.048, gợi ý file 1.024); p95 của hook dưới 300 ms.
- **R18** Đích đo của lát 1, bằng bộ chạy của lát 0, trên máy anh Hai, câu "API kê đơn ở his-server":
  - với Codex có hub: điểm đúng ít nhất bằng cấu hình không hub, tối đa 5 lần gọi hub (trung vị), chi phí theo R5 thấp hơn cấu hình không hub;
  - với Claude Code có hub cùng context-mode và deja: không câu trả lời nào của hub bị context-mode thay bằng con trỏ.
  Phần "xong" của change gồm bộ chạy benchmark, bộ câu hỏi mẫu trên `mini-his`, và mã của R8–R17 có test. Lượt đo thật theo R18 là bước kiểm cuối, do Claude chạy trên máy anh Hai sau khi anh Hai cho phép dùng tài khoản và chốt số câu, số lần; kết quả là số được ghi lại, không phải cổng chặn: nếu đích chi phí không đạt, change vẫn kết thúc, và kết quả đo là đầu vào cho lát "dẫn agent tới hub". (Claude quyết: Claude Code hiện không tự gọi hub cho câu này; chuyện đó thuộc lát dẫn agent, không phải điều kiện của lát 1.)

## Design
- **Bộ chạy benchmark** nằm ở `bench/` (TypeScript chạy bằng bun, không thêm gói npm): một file định nghĩa cấu hình (cờ dòng lệnh cho `claude` và `codex` của từng cấu hình), một file chạy và gom số từ luồng JSON của từng agent, một file chấm điểm, một file in bảng. Điểm xuất phát là hai script đã dùng ngày 17–18/11 (`.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/`), viết lại cho gọn.
- **Chặn `git` ghi**: cấu hình benchmark nạp một hook trước tool (file riêng trong `bench/`) đọc lệnh shell sắp chạy; lệnh `git` có lệnh con ngoài danh sách chỉ đọc (`log`, `show`, `diff`, `status`, `branch`, `ls-files`, `grep`, `blame`, `rev-parse`, `shortlog`, `describe`) bị từ chối kèm lý do; lệnh shell khác theo danh sách cho phép hiện có. Codex chạy với sandbox chỉ đọc sẵn có của nó.
- **Giới hạn câu trả lời** là một hàm dùng chung ở lớp tool (`src/mcp.ts`): nhận danh sách mục và lời gọi hiện tại, xếp các mục cho tới khi chạm 4.096 byte, rồi thêm `more` với tham số `cursor` cho lần gọi sau. Các hàm truy vấn (`src/queries/*`) nhận `cursor` và trả theo thứ tự ổn định, để hai lần gọi liên tiếp không trùng và không sót. Tool nào trả một đối tượng lớn (`hub_feature`, `hub_get`) được chia thành tóm tắt và các phần.
- **Tham chiếu nguồn dạng chuỗi**: `ref` mã hóa mã lần nộp, loại nguồn, file và dòng (đủ cho cả ghi chú, commit và mục tri thức, là những nguồn không có repo, commit hay dòng theo nghĩa của code); `at` có dạng `<repo>@<7 ký tự commit>:<file>:<dòng>` khi nguồn là code, và dạng ngắn tương ứng cho loại khác. Hub phân giải `ref` về đúng bản ghi nguồn hiện có. Đối tượng `source` cũ vẫn được `hub_get` nhận, để bản cài cũ không hỏng.
- **Tra tính năng theo từ khóa**: khi nạp index (`src/ingest*.ts`), hub dựng cho mỗi tính năng một văn bản tìm kiếm từ các tên nêu ở R10 và đưa vào bảng FTS; tên gọi ở R11 được thêm vào cùng bảng khi mục tri thức tương ứng được ghi. Cơ sở dữ liệu cũ được dựng bảng này một lần khi mở (như cách chỉ mục tri thức đã làm). Không cần index lại repo.
- **Dữ liệu và nâng cấp**: chỉ thêm bảng và cột; hub đang có dữ liệu mở bằng mã mới không mất gì.
- **Nhánh làm việc**: mã của change này làm trên nhánh và worktree riêng, tách từ nhánh `change/agent-memory-hub`. Hook của Codex và plugin Claude Code trên máy anh Hai đang chạy thẳng từ worktree `agent-memory-hub`; chúng chỉ đổi khi change này được gộp và hub được khởi động lại.
- **Xử lý lỗi**: `cursor` không hợp lệ trả lỗi có tên trường; tham chiếu nguồn không phân giải được trả rỗng kèm lý do.

## Policies applied
Repo chưa có policy skill nào (`.agents/skills/policy-*` không tồn tại). Áp dụng `AGENTS.md` của repo: test dùng thư mục tạm, không chạy trên dữ liệu thật; test đỏ thì sửa mã, không sửa test; token chỉ lưu dạng hash; log ghi kích thước, không ghi nội dung; không dùng `python`, `timeout`, `curl`, `wget`.

## Flagged concerns
- **Đổi hình dạng câu trả lời làm một số test hiện có đỏ** (test khẳng định `source` là đối tượng, `hub_projects` có chi tiết nhánh, `hub_feature` trả đủ mọi phần). Các test đó nằm ở `tests/server-queries.test.ts`, `tests/server-http.test.ts`, `tests/desktop-bridge.test.ts` và các test có khẳng định trên `source`. Luật repo cấm sửa test; đề nghị của Claude: anh Hai cho phép trước, trong change này, việc đổi những khẳng định mâu thuẫn trực tiếp với R9, R12, R13, mỗi khẳng định được liệt kê trong plan và trong nhật ký; mọi khẳng định khác vẫn không được đụng. Nếu anh Hai không cho phép trước, hình dạng mới phải nằm sau một tham số và hình dạng cũ là mặc định, tức agent không được lợi gì cho tới khi đổi mặc định. Người quyết: anh Hai.
- **"kê đơn" không khớp được bằng từ vựng với `M02F00720`** cho tới khi có ai đặt tên gọi (R11), vì mã nguồn dùng tiếng Anh. R10 chỉ cam kết khớp từ tiếng Anh và những gì có trong tài liệu. Người quyết: anh Hai, nếu muốn hub tự dịch thì là việc khác.
- **Benchmark dùng tài khoản Claude và Codex của anh Hai**: một lượt đủ (3 cấu hình × 5 câu × 3 lần × 2 agent) khoảng 90 lượt hỏi; lượt 20 câu trước tốn khoảng 1,7 USD theo số Claude Code báo. Người quyết: anh Hai, về số lần và số câu.
- **Đáp án mẫu cho câu "ảnh hưởng"** cần người hiểu hệ thống xác nhận; Claude chỉ lập được bản nháp. Người quyết: anh Hai.
- **Ngưỡng 4.096 byte dựa trên bản context-mode đang cài**; bản khác có thể dùng ngưỡng khác.
- **Intent ghi hub "giảm token như context-mode"**: số đo cho thấy cơ chế chặn đầu ra tool của context-mode không giảm chi phí, nên change này chỉ lấy kỷ luật kích thước câu trả lời. Anh Hai đã đồng ý lộ trình có ghi điểm này, nhưng chưa trả lời riêng.

## Answers to open questions
- Repo gốc và giấy phép: đã có trong intent. Ba báo cáo nghiên cứu nằm ở `.ai-sdlc/sdd/2026-11-18-hub-hop-nhat/research/` (ngoài git).
- Ba công cụ làm gì, phần nào mang sang: đã nghiên cứu; change này lấy từ context-mode nguyên tắc "câu trả lời có trần, mục nguyên vẹn, kèm lời gọi tiếp". Các ý của deja-vu và GitNexus: mang sang các lát sau.
- Diễn biến phiên lưu ở mức nào; thông tin agent tìm ra ghi tự động hay chủ động: mang sang lát "sổ phiên". Change này chỉ có tên gọi tính năng (R11).
- Làm sao để agent chọn hub trước khi grep: mang sang lát "dẫn agent tới hub"; lát 0 cho con số để đo việc đó.
- Index code cho TypeScript và backend khác: mang sang lát "index dạng đồ thị".
- Mang trí nhớ sang máy khác: mang sang lát "xuất và nhập".
- Quan hệ với change `2026-11-16-agent-memory-hub` và bản Rust: mang sang; change này tách nhánh từ `change/agent-memory-hub` và không đụng bản Rust. Anh Hai vẫn cần quyết việc đóng change cũ (còn Task 15).
- Chia thành mấy change: sáu lát, mỗi lát một change (anh Hai đồng ý ngày 2026-11-18).
- Giấy phép khi mở mã nguồn và việc dọn dữ liệu riêng: mang sang; R6 giữ cho phần mới không thêm dữ liệu của MedViet vào repo.
- Ba giả định của Claude trong intent: "đo bằng bộ câu hỏi benchmark" đã được anh Hai đồng ý cùng lộ trình; "gitnexus cũng không cần cài nữa" và "mỗi mục mang nguồn" vẫn là giả định (R11 áp dụng điều sau cho tên gọi tính năng).

## Out of scope
- Lát 2 sổ phiên tự ghi và gói chuyển giao; lát 3 index code dạng đồ thị; lát 4 dẫn agent tới hub (kể cả gộp tool, hook gợi ý, hướng dẫn cấp server); lát 5 xuất và nhập trí nhớ. Mỗi lát là một change sau.
- Máy chủ dùng chung; giấy phép và việc dọn repo để mở mã nguồn.
- Chặn hay thay đầu ra của tool khác (cách làm của context-mode).
- Tìm theo nghĩa bằng embedding; tự dịch từ khóa Việt–Anh.
- Sửa plugin, gói Codex, gói Antigravity, trừ chỗ bắt buộc để chúng đọc được hình dạng câu trả lời mới.
- Các việc còn mở của change `2026-11-16-agent-memory-hub` (Task 15, #8, #24, các Nit).
