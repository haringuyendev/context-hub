# Spec: Agent tự nhớ repo qua context hub
From: intent.md (2026-11-16). Status: accepted (Hai, 2026-11-16).

Anh Hai chọn bỏ qua phần phỏng vấn ("Viết luôn đi em ơi"), nên mọi dòng ghi **(Claude quyết)** là lựa chọn của agent, chưa được anh Hai xác nhận riêng. Dòng ghi **(anh Hai)** lấy từ intent hoặc buổi trao đổi 2026-11-16.

Nền: nhánh `change/shared-context-hub` tại `f178350` (server Bun + Hono + SQLite FTS5, engine `ctxhub-index`, plugin Claude Code, 10 tool MCP). Các yêu cầu R1–R20 của change `2026-10-27-shared-context-hub` vẫn giữ, trừ chỗ spec này ghi rõ là đổi.

## Requirements

### Phạm vi repo và ghi danh
- **R1** Trí nhớ chạy được trên mọi repo git, không phụ thuộc ngôn ngữ: commit, tài liệu `.md` trong repo, danh sách file, ghi chú làm việc. Cấu trúc code (endpoint, handler, symbol, lời gọi) vẫn chỉ có ở repo C# theo quy ước `his-server`. (Claude quyết. Lý do: thư mục MedViet hiện có khoảng 35 repo, gồm backend C#, frontend TypeScript và repo rollout YAML; engine hiện từ chối mọi `conventions` khác `his-server` và chỉ đọc `.cs`, `.sql`, `.md`, `.repx`.)
  - Quy ước `his-server` chỉ áp dụng cho repo có tên origin là `his-server`, hoặc repo được chỉ định rõ lúc ghi danh. Mọi repo khác, kể cả các backend C# còn lại, dùng quy ước `generic`. (Claude quyết; chưa ai kiểm quy ước `his-server` có đúng với các backend khác không)
  - Kiểm: ghi danh một repo TypeScript vào hub tạm, index thành công, `hub_search` tìm ra commit và đoạn `.md` của repo đó.
- **R2** Mọi repo MedViet nằm chung một project trong hub; tìm kiếm ưu tiên repo đang đứng, rồi tới các repo khác cùng project. Nhiều bản checkout của cùng một repo (ví dụ `his-server` và `his-server-PROJ-2646`) là một repo trong hub, khác nhau ở nhánh, và dùng chung ghi chú. (Claude quyết)
  - Kiểm: nộp ghi chú từ checkout thứ nhất, mở phiên ở checkout thứ hai cùng origin, ghi chú đó xuất hiện.
- **R3** Ghi danh một repo bằng một lệnh, và ghi danh cả một thư mục cha (mọi repo git bên dưới) bằng một lệnh. Cấu hình ghi danh (project, tên repo, URL origin, quy ước, nhánh mặc định, danh sách loại trừ) được lưu trong hub, không chỉ trong file `ctxhub.json` của repo. (Claude quyết)
  - Kiểm: ghi danh thư mục chứa 3 repo, hub liệt kê đủ 3 repo kèm cấu hình.
- **R4** Ở một repo chưa có `ctxhub.json`, plugin nhận ra repo qua URL origin đã lưu trong hub và hoạt động như repo đã ghi danh. Repo hub không biết thì plugin im lặng hoàn toàn. (Claude quyết; đây là điều kiện để R17 đúng)
  - Kiểm: xoá `ctxhub.json` và thư mục `.ctxhub/` của một repo đã ghi danh, mở phiên mới, context vẫn được đưa vào.

### Ghi lại
- **R5** Thêm một loại gói nộp mới, `work-note`, dành cho agent đọc lại. Loại `session-note` cho BA và mẫu của nó giữ nguyên. (Claude quyết)
- **R6** Mỗi `work-note` có phần tham chiếu có cấu trúc: repo, nhánh, commit lúc ghi, có thay đổi chưa commit hay không, danh sách file đã sửa, tên class/hàm, mã chức năng, mã ticket. Phần lời gồm 6 mục: Đang làm dở, Đã xong, Quyết định và lý do, Đã thử rồi bỏ, Chỗ cần biết (thứ gì nằm ở đâu), Bước tiếp theo. Phần lời tối đa 2.000 ký tự. (Claude quyết)
  - Mã chức năng và mã ticket do plugin tự rút từ tên nhánh, lời nhắn commit và đường dẫn file, theo đúng regex engine đang dùng. Tên class/hàm chỉ có khi model ghi vào lúc viết phần lời; ghi chú tự động không có. (Claude quyết)
  - Kiểm: nộp một `work-note`, đọc lại qua `hub_get` thấy đủ tham chiếu và 6 mục.
- **R7** Danh sách file đã sửa được ghi tự động, không tốn token của model: mỗi lần agent sửa file, plugin ghi đường dẫn vào nhật ký phiên trên máy; lúc lập ghi chú, plugin bổ sung các file git báo là đã đổi kể từ đầu phiên. (Claude quyết)
  - Chỉ tính việc của chính phiên đó: file agent sửa qua tool; file chuyển sang trạng thái có thay đổi chưa commit trong phiên (so với bản chụp lúc đầu phiên); file trong các commit được tạo trong phiên. Commit kéo về bằng pull, rebase hay checkout không tính, và file đã có thay đổi chưa commit từ trước phiên cũng không tính. (Claude quyết)
  - Kiểm: trong một phiên, kéo về 3 commit của người khác rồi sửa 1 file; ghi chú chỉ liệt kê 1 file đó.
  - Kiểm: trong một phiên sửa 2 file bằng tool Edit và 1 file bằng lệnh shell, ghi chú nộp lên liệt kê đủ 3 file.
- **R8** Phiên không có commit vẫn được ghi lại. (anh Hai nêu vấn đề; Claude quyết cách kích hoạt)
  - Khi agent dừng một lượt mà phiên có việc chưa ghi chú (file đã sửa hoặc commit mới), plugin yêu cầu agent viết `work-note`, nhưng không quá một lần mỗi 30 phút trong cùng một phiên.
  - Khi phiên kết thúc mà còn việc chưa ghi chú, plugin tự nộp một ghi chú chỉ có phần tham chiếu (không có phần lời), để phiên sau biết phiên trước đã đụng những gì.
  - Người dùng gọi được skill `note` bất cứ lúc nào để ghi ngay.
  - Kiểm: phiên chỉ sửa file, không commit, kết thúc; hub có một ghi chú cho phiên đó. Hai lượt liên tiếp có sửa file trong vòng 30 phút chỉ gây một lần yêu cầu viết ghi chú.
- **R9** Trong một lượt, agent bị yêu cầu dừng lại để ghi chú tối đa một lần, kể cả khi cả `work-note` lẫn `session-note` cho BA cùng tới hạn. (Claude quyết)
- **R10** Quy định dữ liệu nhạy cảm của bản trước áp dụng cho mọi thứ mới: nhật ký phiên, `work-note`, context được đưa vào phiên và file sao lưu. Dòng chứa mật khẩu, khoá API, chuỗi kết nối bị che; không nhận nội dung từ `.env`, chứng chỉ, dữ liệu mẫu bệnh nhân; ghi chú không trích nguyên văn hội thoại. Kiểm tra ở cả máy người nộp và server. (anh Hai: "giữ nguyên quy định đó")
  - Kiểm: nộp `work-note` có một dòng chứa chuỗi kết nối; dòng đó bị che trong dữ liệu lưu và trong kết quả tìm kiếm.

### Cập nhật code
- **R11** Code mới kéo về được nạp vào hub mà không cần anh Hai làm gì thêm. (anh Hai)
  - Đầu mỗi phiên, plugin so commit hiện tại của repo với commit hub đang giữ cho repo và nhánh đó. Nếu khác, plugin chạy index và nộp ở chế độ nền, không chặn phiên. Đây là cơ chế bắt buộc. (Claude quyết)
  - Hook git (`post-commit` đã có, thêm `post-merge` và `post-rewrite`) là cơ chế tăng tốc tuỳ chọn, cài qua lệnh ghi danh. (Claude quyết. Đã thử trên git 2.53: `pull` thường và `pull --rebase` không có commit local kích hoạt `post-merge`; `pull --rebase` có commit local kích hoạt `post-rewrite`; `fetch` rồi `reset --hard` không kích hoạt hook nào, nên không thể chỉ dựa vào hook git.)
  - Kiểm: ở repo không cài hook git, kéo commit mới bằng `fetch` + `reset --hard`, mở phiên mới; trong 60 giây hub giữ commit mới.
- **R12** Ngưỡng thời gian index của bản trước giữ nguyên: index toàn bộ dưới 60 giây, index lại sau một thay đổi dưới 10 giây, tính trên `his-server`.

### Đưa context cho agent
- **R13** Đầu phiên ở một repo hub biết, agent nhận một khối trạng thái tối đa 4.096 byte, gồm: hub đang giữ index của commit nào, ngày nào, có đang cập nhật không; tối đa 3 `work-note` gần nhất của repo (ưu tiên cùng nhánh) với mục Đang làm dở và Bước tiếp theo; phiên trước có việc chưa ghi chú phần lời hay không. Mỗi mục kèm `source` để đọc đầy đủ bằng `hub_get`. (anh Hai: "tự biết trạng thái hiện tại"; Claude quyết nội dung và giới hạn)
  - Ba chỗ dành cho ghi chú có phần lời, mỗi phiên lấy ghi chú có phần lời mới nhất. Nếu sau ghi chú đó phiên còn sửa thêm, khối ghi thêm một dòng liệt kê các file sửa sau. Phiên chỉ có ghi chú tự động hiện thành một dòng: ngày, danh sách file, "chưa có phần lời". (Claude quyết)
  - Kiểm: nộp 5 ghi chú dài, mở phiên; khối nhận được không quá 4.096 byte, chứa 3 ghi chú mới nhất, mỗi ghi chú có `source`.
- **R14** Mỗi prompt của người dùng, plugin tra hub và chỉ đưa thêm context khi khớp rõ; tối đa 3 mục, tối đa 2.048 byte. (anh Hai: "tự rà soát trong hub"; Claude quyết quy tắc)
  - Khớp rõ nghĩa là: prompt chứa một định danh có trong hub (mã chức năng, mã ticket, đường dẫn hoặc tên file, tên class/hàm), hoặc ít nhất 2 từ có nghĩa của prompt cùng xuất hiện trong một mục.
  - Một mục đã đưa vào phiên thì không đưa lại trong phiên đó.
  - Không khớp rõ thì không đưa gì, không in gì.
  - Kiểm: prompt chứa `M02F00720` nhận được mục liên quan; prompt "chào em" không nhận gì; gửi lại cùng prompt lần hai không nhận lại mục cũ.
- **R15** Lần đầu trong phiên agent đọc hoặc sửa một file, nếu hub có `work-note` tham chiếu file đó thì agent nhận tóm tắt tối đa 1.024 byte, gồm ngày ghi, mục Quyết định và lý do, `source`. (Claude quyết; đây là tình huống "đụng vào chỗ trước đó đã làm" trong intent)
  - Nếu ghi chú tham chiếu file là ghi chú tự động, tóm tắt chỉ gồm ngày, "phiên này đã sửa file, không có phần lời" và `source`.
  - Kiểm: nộp ghi chú tham chiếu `a.cs`, ở phiên mới cho agent đọc `a.cs` hai lần; tóm tắt xuất hiện đúng một lần.
- **R16** Mọi ghi chú được đưa vào phiên hoặc trả về qua tool đều kèm dấu hiệu còn mới hay đã cũ: số commit đã chạm vào các file của ghi chú kể từ commit của ghi chú. Không tính được thì ghi rõ là không kiểm được. (Claude quyết)
  - Kiểm: nộp ghi chú tại commit A tham chiếu `a.cs`, commit thêm 2 lần vào `a.cs`; khối đầu phiên ghi "2 commit đã đổi file này từ khi ghi chú".
- **R17** Hook không được làm chậm hay làm hỏng phiên: khi hub không chạy hoặc trả lỗi, hook thoát im lặng trong tối đa 2 giây; khi hub chạy trên cùng máy, hook đầu phiên, hook prompt và hook file trả lời trong 300 ms ở phân vị 95. (Claude quyết)
  - Kiểm: tắt server, mở phiên và gửi prompt; không có thông báo lỗi nào tới agent, mỗi hook thoát dưới 2 giây.

### Tool cho mọi agent
- **R18** Ba tool MCP mới, dùng được từ bất kỳ agent nào nói MCP: (Claude quyết)
  - `hub_state`: trạng thái một repo, cùng nội dung với khối đầu phiên ở R13.
  - `hub_file`: mọi thứ hub biết về một file: `work-note` tham chiếu nó, commit đã chạm nó, mã chức năng và symbol trong nó.
  - `hub_note`: nộp một `work-note`.
  - `hub_symbol` trả thêm các `work-note` tham chiếu symbol đó. `hub_search` tìm được theo một phần đường dẫn hoặc một phần tên.
  - Kiểm: gọi từng tool qua MCP trên hub tạm; `hub_search` với `F00720Serv` tìm ra `M02F00720Service`.
- **R19** Phần hướng dẫn (`instructions`) của MCP server nói rõ cho agent không có hook: gọi `hub_state` khi bắt đầu làm ở một repo, gọi `hub_file` trước khi sửa file, gọi `hub_note` trước khi kết thúc. Phần logic của hook không gắn vào tên sự kiện hay tên tool của Claude Code: mỗi agent là một dòng trong một bảng ánh xạ, bản này chỉ có dòng Claude Code. (anh Hai: "dùng chung cho tất cả agents"; Claude quyết cách làm)

### Chạy trên máy, sao lưu, sang máy mới
- **R20** Bản đầu hub chạy trên máy anh Hai. Plugin tự khởi động server khi mở phiên mà server chưa chạy. Chuyển lên VPS sau này chỉ là đổi địa chỉ server và token trong cấu hình; hook và tool chỉ nói chuyện với hub qua HTTP, không đọc thẳng file db. (anh Hai: "chạy trên máy anh trước, sau này mới lên VPS"; Claude quyết phần tự khởi động)
  - Kiểm: tắt server, mở phiên ở repo đã ghi danh; server chạy lại và prompt kế tiếp nhận được context.
- **R21** Plugin tự chứa đủ server, engine, hook và skill; kết nối MCP đọc địa chỉ và token từ `~/.config/ctxhub/`, không đòi người dùng đặt biến môi trường. Máy cần có sẵn `git` và `bun`. (Claude quyết)
- **R22** Một lệnh sao lưu tạo ra một file duy nhất chứa bản chụp nhất quán của db cùng thư mục gói nộp, chạy được khi server đang chạy. File sao lưu có quyền 0600. (anh Hai: "anh có thể backup được"; Claude quyết. Lý do: db chạy chế độ WAL, chép thẳng file db lúc server đang chạy có thể thiếu các lần ghi gần nhất.)
- **R23** Sang máy mới, ba bước là đủ: cài plugin, chạy lệnh khôi phục từ file sao lưu, clone repo. Lệnh khôi phục chỉ ghi vào thư mục trống và cấp token mới cho chủ hub (file sao lưu chỉ chứa mã băm của token). Không cần ghi danh lại từng repo (nhờ R4) và không cần cài hook git (nhờ R11). (anh Hai: "chỉ cần db backup và cài skill"; Claude quyết chi tiết)
  - Kiểm: sao lưu hub tạm, khôi phục vào thư mục trống với thư mục cấu hình trống, clone lại repo, mở phiên; R13, R14, R15 đều chạy.

### Tiết kiệm token
- **R24** "Đỡ tốn token" được đo, không ước lượng. (anh Hai nêu mục tiêu; Claude quyết cách đo)
  - Bước chuẩn bị: anh Hai làm việc thật trên một repo MedViet với plugin bật, để hub có index và `work-note` của chính những việc đó.
  - Bộ đo: 5 câu hỏi kiểu "quay lại làm tiếp" về những việc ở bước chuẩn bị, anh Hai chọn.
  - "Tắt" nghĩa là không có hub: không plugin, không tool MCP của hub. "Bật" nghĩa là plugin đầy đủ với hub đã có dữ liệu từ bước chuẩn bị.
  - Mỗi câu chạy trong một phiên Claude Code mới, một lần tắt và một lần bật; ghi tổng token vào và ra, số lần gọi tool, và anh Hai chấm câu trả lời đúng hay sai.
  - Đạt khi: trung vị tổng token lúc bật plugin thấp hơn lúc tắt, và không câu nào bị anh Hai chấm kém hơn.
  - Vì cần dữ liệu từ bước chuẩn bị, phép đo chạy sau khi phần ghi lại và phần đưa context đã build xong; đây là điều kiện để coi change là xong.

### Bổ sung 2026-11-17: phiên ở thư mục cha, repo không có remote, thư mục không phải git
Trạng thái: anh Hai duyệt ngày 2026-11-17 ("Duyệt em nhé, làm tiếp đi"). Nguồn: anh Hai, 2026-11-17: "mục tiêu là add vào bất cứ repo/folder nào cũng làm được", "nếu anh mở Medviet thôi thì sao?", "Làm cả hai hướng em nhé". Thực tế đo được trên máy: thư mục `~/MedViet` là một repo git không có remote và chưa có commit, chứa 30 checkout của 19 repo; 4 repo backend không có remote.

- **R25** Repo của một thao tác là repo chứa file được chạm, không phải thư mục mở phiên. Khi agent đọc hoặc sửa một file, plugin tìm thư mục gốc gần nhất chứa file đó mà hub biết (repo git hoặc thư mục đã ghi danh), và ghi nhật ký, tra gợi ý theo file cho đúng repo đó. Thư mục gốc gần nhất thắng: file trong `~/MedViet/Backend/his-server/` thuộc `his-server`, không thuộc `~/MedViet`. (anh Hai nêu tình huống; Claude quyết quy tắc)
  - Kiểm: mở phiên ở thư mục cha chứa 2 repo đã ghi danh, sửa một file trong mỗi repo → nhật ký của từng repo ghi đúng file của nó; đọc một file có ghi chú trong repo con → nhận gợi ý một lần.
- **R26** Lần đầu trong phiên agent chạm một repo khác với repo của thư mục mở phiên, agent nhận khối trạng thái của repo đó (cùng nội dung và giới hạn 4.096 byte như R13), đúng một lần cho mỗi repo trong phiên; lúc đó plugin cũng kiểm tra và cập nhật index của repo đó như ở đầu phiên (R11). Phiên mở ở thư mục hub không biết vẫn im lặng ở đầu phiên (R4 giữ nguyên). (Claude quyết. Lý do: ở thư mục cha có hàng chục repo, đưa trạng thái của tất cả vào đầu phiên là tốn token cho thứ có thể không dùng tới.)
  - Kiểm: phiên ở thư mục cha, đọc file đầu tiên trong repo con → context có khối trạng thái của repo con và tối đa 4.096 byte; đọc file thứ hai cùng repo → không có khối trạng thái nữa.
- **R27** Ghi chú khi dừng lượt và khi kết thúc phiên tính cho mọi repo phiên đã chạm, không chỉ repo của thư mục mở phiên. Mỗi repo có ghi chú riêng với danh sách file của riêng nó. Trong một lượt agent vẫn chỉ bị yêu cầu dừng lại tối đa một lần (R9): một yêu cầu duy nhất liệt kê từng repo có việc chưa ghi chú kèm đường dẫn file ghi chú của repo đó. Mỗi lần dừng lượt plugin xử lý tối đa 5 repo, repo có việc mới nhất trước; phần còn lại để lần dừng sau hoặc ghi chú tự động cuối phiên. (Claude quyết; con số 5 là để giữ ngân sách 2 giây của R17)
  - Kiểm: phiên ở thư mục cha sửa file trong 2 repo, dừng lượt → một yêu cầu duy nhất nêu 2 đường dẫn file ghi chú; viết cả hai, dừng lượt kế → hub có 2 ghi chú, mỗi ghi chú chỉ liệt kê file của repo mình.
  - Kiểm: phiên ở thư mục cha sửa file trong 2 repo rồi kết thúc → hub có 2 ghi chú tự động.
- **R28** Tra cứu theo prompt (R14) ở phiên mở tại thư mục hub không biết chỉ tra trong các repo phiên đã chạm; chưa chạm repo nào thì không tra, không in gì. (Claude quyết)
- **R29** Repo git không có remote ghi danh được, định danh bằng đường dẫn tuyệt đối của thư mục gốc trên máy đó. Tên repo mặc định là tên thư mục, đổi được bằng `--name`. Mọi tính năng của repo git có remote áp dụng đủ. Lệnh `enroll --all <dir>` xét cả chính `<dir>` chứ không chỉ các thư mục con. (anh Hai: "bất cứ repo/folder nào"; Claude quyết cách định danh)
  - Hệ quả phải nói rõ: định danh theo đường dẫn chỉ đúng trên một máy và một vị trí. Dời thư mục, hoặc sang máy mới sau khi khôi phục (R23), phải chạy lại `enroll --repo <đường dẫn mới> --name <tên cũ> --move` để gắn trí nhớ cũ vào vị trí mới. Không có `--move` mà tên đã có trong project thì lệnh từ chối, để hai thư mục trùng tên không lẫn vào nhau.
  - Kiểm: ghi danh một repo git không có remote, mở phiên → có khối trạng thái; dời thư mục, `enroll --move` → ghi chú cũ hiện ở vị trí mới.
- **R30** Thư mục không phải repo git ghi danh được bằng `enroll --repo <dir>`, định danh bằng đường dẫn như R29. Ở thư mục này có: ghi chú công việc (R5–R9), khối trạng thái (R13), tra cứu theo prompt (R14), gợi ý theo file (R15), danh sách file và tài liệu `.md` trong index (quét thư mục theo danh sách loại trừ, tối đa 20.000 file). Không có: lịch sử commit, nhánh, phát hiện file bị sửa bằng lệnh shell (chỉ file sửa qua tool của agent được ghi), dấu cũ/mới theo commit. Dấu cũ/mới (R16) ở thư mục này tính theo thời điểm sửa file so với thời điểm ghi chú: "<n> file đã đổi sau khi ghi chú" hoặc "chưa file nào đổi sau khi ghi chú". (Claude quyết phạm vi)
  - Thư mục không phải git nằm trong một repo git thì không ghi danh riêng được: file của nó thuộc repo git đó. (Claude quyết, để R25 luôn có một câu trả lời)
  - Kiểm: ghi danh một thư mục không có git, sửa 2 file qua tool, dừng lượt, viết ghi chú; phiên mới ở thư mục đó thấy ghi chú với 2 file; sửa một file rồi mở phiên mới → ghi chú báo "1 file đã đổi sau khi ghi chú".
- **R31** Đường dẫn tuyệt đối dùng để định danh chỉ lưu trong hub và trong `.ctxhub/repo.json`; không đưa vào nội dung ghi chú, không in ra context cho agent ngoài dạng đường dẫn tương đối với gốc repo. (Claude quyết. Lý do: đường dẫn có tên người dùng của máy; khi hub lên VPS thì đây là dữ liệu về máy cá nhân.)

### Bổ sung 2026-11-17 (2): lớp knowledge
Trạng thái: anh Hai chưa viết chữ "duyệt"; sau khi đọc bản tóm tắt R32–R38, anh Hai nhắn thêm yêu cầu R39, R40 và "khi nào thực thi xong thì làm giúp anh bản cho codex cùng agy". Claude hiểu đó là đồng ý cho thực thi và đã báo lại anh Hai cách hiểu này. Nguồn: anh Hai, 2026-11-17: "Thế còn code thì sao? Rồi knowledge thì lưu thế nào?", "Anh muốn bỏ vụ approve và phân quyền", "Làm tiếp trên change cũ, thêm lớp knowledge vào bản Bun được không em?". Ghi chú công việc (R5–R9) gắn với một phiên và trôi đi theo thời gian; quyết định, quy ước và sự thật về hệ thống cần một chỗ ở lâu dài, không gắn với phiên, không qua duyệt.

- **R32** Hub lưu thêm một loại mục, gọi là mục tri thức, gồm bốn loại: `decision` (quyết định và lý do), `convention` (quy ước phải theo), `fact` (sự thật về hệ thống: thứ gì nằm ở đâu, chạy thế nào), `guide` (cách làm một việc). Mỗi mục có: khoá ngắn duy nhất trong phạm vi của nó, tiêu đề, nội dung tối đa 2.000 ký tự, phạm vi (cả project, hoặc một repo), và tham chiếu tuỳ chọn tới file, mã chức năng, mã ticket. Mục tri thức không gắn với phiên, nhánh hay commit nào. (anh Hai nêu nhu cầu; Claude quyết bốn loại và các trường)
  - Kiểm: ghi một mục `decision` cho một repo, đọc lại thấy đủ tiêu đề, nội dung, phạm vi, tham chiếu.
- **R33** Ghi thẳng, không qua duyệt, không phân quyền theo nội dung: ai nộp được ghi chú công việc thì ghi được mục tri thức. Ghi lại cùng khoá tạo một phiên bản mới; phiên bản cũ còn nguyên và đọc lại được. Một mục có thể khai báo thay thế một mục khác (`supersedes`); mục bị thay thế và mục bị cho nghỉ (`retired`) không còn được đưa vào phiên nhưng vẫn tìm được và xem được lịch sử. (anh Hai: "bỏ vụ approve và phân quyền"; Claude quyết cách giữ phiên bản)
  - Kiểm: ghi một mục hai lần cùng khoá → mục hiện hành là bản sau, lịch sử có hai bản. Ghi mục B thay thế mục A → khối trạng thái có B, không có A; tìm kiếm vẫn ra A kèm nhãn đã bị thay thế.
- **R34** Agent ghi mục tri thức trong ba tình huống: người dùng bảo ghi lại (skill `remember`, ví dụ "ghi lại quyết định này"); agent chốt một quyết định hoặc quy ước trong phiên; lời nhắc ghi chú khi dừng lượt (R8) có thêm một dòng nhắc rằng quyết định và quy ước dùng lâu dài thì ghi thành mục tri thức, không chỉ ghi vào ghi chú công việc. Không thêm tool MCP mới: ghi qua tool `hub_submit` với một loại gói nộp mới. (Claude quyết. Lý do không thêm tool: số tool là 13 đã được ghim trong nhiều test và trong hướng dẫn theo vai.)
  - Kiểm: gọi `hub_submit` với loại mới, hub có mục; danh sách tool vẫn là 13.
- **R35** Đọc tự động, ba chỗ, đều trong các giới hạn byte sẵn có:
  - Khối trạng thái của một repo (R13, R26) có thêm tối đa 5 dòng mục tri thức đang hiệu lực của repo đó và của project, mỗi mục một dòng gồm loại, tiêu đề và `source`; mục của repo xếp trước mục của project, mới cập nhật xếp trước. Nội dung đầy đủ không nằm trong khối này. Ghi chú công việc được xếp trước; khi vượt 4.096 byte thì dòng mục tri thức bị bỏ trước.
  - Tra cứu theo prompt (R14, R28) xét cả mục tri thức; khi khớp rõ thì mục tri thức đứng trước ghi chú công việc và được đưa kèm nội dung, trong giới hạn 3 mục và 2.048 byte.
  - Gợi ý theo file (R15): mục tri thức có tham chiếu tới file đó được đưa kèm (loại, tiêu đề, dòng đầu của nội dung, `source`), đứng trước ghi chú, trong giới hạn 1.024 byte. Gợi ý bật khi file có ghi chú công việc hoặc có mục tri thức tham chiếu nó.
  (Claude quyết. Lý do chỉ đưa tiêu đề ở khối trạng thái: khối này hiện ở mọi lần chạm đầu một repo, đưa cả nội dung là tốn token cho thứ có thể không dùng.)
  - Kiểm: repo có 7 mục → khối trạng thái có 5 dòng tiêu đề, không có nội dung, tổng tối đa 4.096 byte. Prompt nhắc đúng tiêu đề một mục → context có nội dung mục đó, một lần trong phiên. Đọc file được một mục tham chiếu → gợi ý có mục đó.
- **R36** Mục tri thức có tham chiếu file mang dấu cũ/mới như ghi chú (R16): số commit đã đổi các file đó từ lúc mục được ghi lần gần nhất; ở thư mục không phải git thì theo thời điểm sửa file (R30). Mục không có tham chiếu file không có dấu này. (Claude quyết)
- **R37** Quy định dữ liệu nhạy cảm (R10) áp dụng đủ: dòng chứa mật khẩu, khoá API, chuỗi kết nối bị che ở máy người nộp và ở server; mục tri thức không trích nguyên văn hội thoại. Mục tri thức nằm trong file sao lưu (R22) và đi theo `--move` (R29) như ghi chú.
- **R38** Tool sẵn có trả mục tri thức: `hub_state` có danh sách mục đang hiệu lực; `hub_file` có mục tham chiếu file; `hub_search` tìm được mục tri thức (kể cả mục đã bị thay thế hoặc cho nghỉ, có nhãn); `hub_get` trả nội dung đầy đủ và lịch sử phiên bản của một mục. (Claude quyết)
- **R39** Dữ liệu trong hub theo một chuẩn duy nhất, không phụ thuộc agent nào. (anh Hai, 2026-11-17: "Anh muốn context-hub nó sẽ lưu dữ liệu theo 1 chuẩn, không giới hạn theo agents nào")
  - Mọi thứ hub nhận và trả (index, ghi chú công việc, mục tri thức, tài liệu) có định dạng được mô tả trong một tài liệu duy nhất, `docs/data-format.md`, kèm số phiên bản định dạng. Không trường nào mang tên sự kiện, tên tool hay khái niệm riêng của một agent. (Claude quyết cách thể hiện)
  - Ghi chú công việc và mục tri thức ghi thêm agent nào đã viết (`agent`, ví dụ `claude-code`, `codex`, `antigravity`); dữ liệu cũ không có trường này vẫn đọc được và hiện là "không rõ". Trường này chỉ để biết nguồn, không dùng để lọc quyền hay lọc nội dung: ghi chú do agent này viết được đưa cho agent khác như nhau. (Claude quyết)
  - Kiểm: một ghi chú nộp với `agent: "codex"` hiện trong khối trạng thái của phiên Claude Code ở cùng repo; tài liệu định dạng liệt kê đúng các trường mà server chấp nhận (test so tài liệu với bộ kiểm tra của server).
- **R40** Codex và Antigravity (`agy`) dùng được cùng hub, cùng dữ liệu. (anh Hai, 2026-11-17: "làm giúp anh bản cho codex cùng agy luôn"; làm sau khi lớp knowledge xong)
  - Mỗi agent có một bộ chuyển trong bảng adapter (R19 của thiết kế gốc: phần lõi chỉ thấy sự kiện chuẩn) và một gói cài riêng. Trước khi viết bộ chuyển phải kiểm chứng trên máy agent đó hỗ trợ những hook nào, như đã làm với Claude Code ở Task 1; kết quả ghi vào `docs/hook-contract.md`. (Claude quyết thứ tự)
  - Agent nào không có hook cho một sự kiện thì phần tự động tương ứng không có ở agent đó; thay vào đó agent dùng 13 tool MCP, kèm hướng dẫn (file hướng dẫn của agent và skill) bảo nó gọi `hub_state` đầu phiên và nộp ghi chú trước khi kết thúc. README có bảng: mỗi agent có những phần tự động nào. (Claude quyết)
  - Kiểm: với mỗi agent, một phiên thật trên repo tạm đã ghi danh: đọc được ghi chú do Claude Code viết, và ghi chú nó viết hiện ở phiên Claude Code.

## Design

### Tổng thể
```
 Claude Code ở một repo MedViet                     hub trên máy anh Hai (sau này: VPS)
 ┌──────────────────────────────────────┐           ┌─────────────────────────────────┐
 │ hook đầu phiên  ── trạng thái ───────┼── HTTP ──►│ REST đọc: trạng thái, tra prompt,│
 │ hook prompt     ── tra, đưa context ─┼──────────►│           tra file               │
 │ hook đọc/sửa file ─ tra file ────────┼──────────►│ /api/submit: code-index,         │
 │ hook sau khi sửa ─ ghi nhật ký phiên │           │   work-note, session-note, doc   │
 │ hook dừng lượt  ── yêu cầu work-note ┼──────────►│ /mcp: 13 tool                    │
 │ hook cuối phiên ── nộp tham chiếu ───┼──────────►│ SQLite + thư mục data/           │
 │ engine index (nền, khi HEAD ≠ hub) ──┼──────────►│                                  │
 └──────────────────────────────────────┘           └─────────────────────────────────┘
```

### Quyết định chính (tất cả là Claude quyết, trừ dòng ghi khác)
- **Giữ SQLite FTS5**, thêm một bảng trigram cho đường dẫn file và tên symbol. Không vector DB, không Postgres, không Rust. (anh Hai đồng ý 2026-11-16)
- **Quy ước `generic`** cho repo không phải C#: engine chỉ lấy danh sách file đã commit, commit (lời nhắn, file, mã ticket) và các đoạn `.md`. Không phân tích cú pháp ngôn ngữ nào ngoài C#.
- **Nhận diện repo** bằng URL origin đã chuẩn hoá; không có origin thì dùng tên trong `ctxhub.json`. Hai repo khác project trùng URL origin là lỗi ghi danh, lệnh ghi danh từ chối.
- **Nhật ký phiên** nằm ở `.ctxhub/sessions/` trong repo, mỗi phiên một file, chứa: commit đầu phiên, các file đã sửa, thời điểm ghi chú gần nhất, các `source` đã đưa vào phiên. Thư mục `.ctxhub/` đã được loại khỏi git từ bản trước.
- **Ghi chú chưa nộp được** (hub không chạy) nằm lại trong `.ctxhub/` và được nộp ở lần mở phiên kế tiếp.
- **Dấu hiệu cũ/mới (R16)**: hook tính bằng `git log <commit của ghi chú>..HEAD -- <các file>` ngay trên máy; tool MCP tính từ bảng commit trong index và ghi kèm index đang ở commit nào.
- **`work-note` là bất biến** như mọi gói nộp. Nhiều ghi chú của cùng một phiên được giữ cả. Ghi chú tự động (chỉ có tham chiếu) là một gói riêng, có cờ đánh dấu, không thay thế ghi chú có phần lời; cách chọn để hiển thị ở R13.
- **Một điểm vào cho hook**: một script nhận tên sự kiện và tên agent; bảng ánh xạ cho mỗi agent khai báo tên sự kiện, tên tool đọc/sửa file và định dạng trả lời. (Mẫu tham khảo: bảng adapter của repo context-mode; chỉ học cách tổ chức, không chép code vì giấy phép của repo đó không phải mã nguồn mở.)
- **Giữ R4 và R5 của bản trước**: hub không tự đi lấy dữ liệu, và server không lưu file source nguyên bản. Hub nằm trên máy anh Hai không làm đổi hai điều này, vì đích đến vẫn là VPS.
- **Giữ tài khoản và vai**: anh Hai dùng tài khoản `admin`. `work-note` chỉ vai `dev` và `admin` được nộp.

### Quyết định cho phần bổ sung 2026-11-17 (R25–R31; tất cả là Claude quyết, chờ anh Hai duyệt)
- **Tìm repo của một file** bằng cách đi ngược từ thư mục chứa file lên trên, dừng ở thư mục đầu tiên có `.git` hoặc có `.ctxhub/repo.json`; không chạy `git` cho bước này để giữ ngân sách 300 ms. Thư mục tìm được mà hub không biết thì coi như không có repo (im lặng).
- **Chỉ mục của phiên**: một file theo `session_id` trong thư mục cấu hình (`<config dir>/sessions/`) ghi các thư mục gốc repo phiên đã chạm và thời điểm chạm gần nhất. Hook dừng lượt và hook cuối phiên đọc file này để biết phải xét những repo nào. Nhật ký theo từng repo vẫn nằm ở `.ctxhub/sessions/` của repo đó như cũ.
- **Định danh trên server**: không đổi schema. Cột `origin` của bảng `repos` (đã `NOT NULL UNIQUE`) giữ khoá định danh: origin đã chuẩn hoá với repo có remote, hoặc `local:<đường dẫn tuyệt đối đã giải symlink>` với repo định danh theo đường dẫn. API trả `origin` rỗng và thêm trường `local_path` cho loại sau. `GET /api/repo` nhận `origin` hoặc `path`. Hub có sẵn dữ liệu dùng tiếp được, không cần chuyển đổi. (Sửa 2026-11-17 khi lập plan: bản nháp đầu ghi "thêm cột `local_path`"; SQLite không bỏ được ràng buộc `NOT NULL UNIQUE` của `origin` bằng `ALTER TABLE`, nên dùng tiền tố thay cho cột mới.)
- **Repo git lồng nhau** (như `~/MedViet` chứa các repo con): mỗi repo là một repo riêng; file thuộc repo gốc gần nhất. Repo cha chỉ sở hữu file không nằm trong repo con nào.
- **Thư mục không phải git**: engine có thêm quy ước `folder` (không commit, không nhánh; quét thư mục thay cho `git ls-files`). "Commit" của ghi chú ở thư mục này để trống.
- **Không đổi**: quy tắc R4 (thư mục hub không biết thì im lặng ở đầu phiên), giới hạn byte, ngân sách thời gian của hook, quy định dữ liệu nhạy cảm.

### Quyết định cho lớp knowledge (R32–R38; tất cả là Claude quyết, chờ anh Hai duyệt)
- **Lưu trữ**: bảng mới trong cùng `hub.sqlite` (thêm bằng `CREATE TABLE IF NOT EXISTS`, hub đang chạy dùng tiếp được): mỗi phiên bản một dòng, gắn với một gói nộp loại `knowledge` trong `submissions` như các loại khác; mục hiện hành là phiên bản mới nhất của khoá. Tham chiếu dùng lại bảng `note_refs`. Tìm kiếm toàn văn dùng cùng cơ chế FTS với tài liệu.
- **Khoá**: do người ghi đặt (chữ thường, số, gạch ngang; ví dụ `dung-postgres-cho-bao-cao`); không đặt thì sinh từ tiêu đề. Khoá duy nhất trong (project, repo) với mục của repo, trong (project) với mục của project.
- **Phạm vi project so với repo**: mục của project hiện ở khối trạng thái của mọi repo trong project; mục của repo chỉ hiện ở repo đó. Các checkout và worktree của một repo dùng chung mục (không theo nhánh).
- **Không có**: duyệt, phân quyền theo nội dung, mức bảo mật, embedding, quan hệ giữa các mục ngoài `supersedes`, tự động rút tri thức từ ghi chú cũ, giao diện xem. Lớp này không thay bản Rust; bản Rust vẫn là nơi dành cho tri thức cần duyệt và nhiều người dùng.
- **Rủi ro chấp nhận**: mục sai do agent ghi sẽ được đưa lại cho phiên sau. Giảm nhẹ bằng: chỉ đưa tiêu đề ở khối trạng thái, dấu cũ/mới (R36), và việc cho nghỉ một mục bằng một lệnh.

### Để người build tự quyết
Tên lệnh CLI và tên endpoint REST; lược đồ bảng mới; cách đóng gói phụ thuộc của plugin; cách tách từ có nghĩa ở R14; định dạng file sao lưu; cách khởi động server nền.

### Xử lý lỗi
- Mọi hook: lỗi nào cũng thoát mã 0, không in gì, không chặn phiên.
- Index nền thất bại: ghi vào log của repo; khối đầu phiên kế tiếp ghi "index đang ở commit X, cập nhật lần gần nhất thất bại".
- Lệnh khôi phục vào thư mục không trống: từ chối, không ghi gì.
- Ghi danh repo không có commit nào hoặc không phải repo git: báo lỗi rõ, bỏ qua repo đó, tiếp tục các repo còn lại.

## Policies applied
Repo chưa có policy skill nào (không có `.agents/skills/policy-*` hay `.claude/skills/policy-*`). Áp dụng `AGENTS.md` của repo: test chạy trên hub tạm, không chạy trên dữ liệu thật; không dùng `python`, `timeout`, `curl`, `wget`.

## Flagged concerns
- **Nhánh nền chưa tích hợp.** `change/shared-context-hub` đang ở stage review, còn 5 nit chờ anh Hai. Mặc định nếu anh Hai không nói khác: xử lý xong nhánh đó trước, rồi mở nhánh mới từ đó. Người quyết: anh Hai.
- **R23 khác lời trong intent.** Intent ghi "chỉ cần file backup và cài plugin/skill". Spec thêm hai điều kiện: máy có sẵn `git` và `bun`, và phải chạy một lệnh khôi phục. Người quyết: anh Hai.
- **Repo ngoài `his-server` chỉ có trí nhớ, không có cấu trúc code.** Với repo TypeScript và cả các backend C# khác, hub không trả lời được "hàm này ai gọi" hay "sửa chỗ này ảnh hưởng gì". Người quyết: anh Hai, nếu muốn thêm thì là một change riêng.
- **Chi phí token của việc ghi chú.** Mỗi `work-note` tốn token để viết, và mỗi phiên tốn token cho context được đưa vào. R24 là chỗ kiểm xem tổng lại có lời không; nếu không đạt thì phải chỉnh R8 (tần suất) và R13–R15 (dung lượng) trước khi coi change là xong. Người quyết: anh Hai.
- **Giả định chưa kiểm chứng về hook của Claude Code.** Thiết kế cần hook chạy lúc đầu phiên, lúc có prompt, trước hoặc sau khi dùng tool, lúc dừng lượt và lúc kết thúc phiên, và cần đưa được văn bản vào context từ ba loại đầu. Plan phải kiểm chứng trên bản Claude Code đang cài trước khi viết code. Người quyết: người build; báo lại anh Hai nếu thiếu.
- **File sao lưu chứa toàn bộ trí nhớ của mọi repo.** Dù đã che secret, file này vẫn chứa tên chức năng, cấu trúc code và quyết định nội bộ. Nơi cất file do anh Hai quyết.

## Answers to open questions
- **Tích hợp nhánh cũ trước hay làm tiếp trên nó?** Mang sang anh Hai; mặc định là tích hợp trước (xem Flagged concerns).
- **"Trạng thái hiện tại" gồm gì; phiên không commit có ghi không?** Gồm commit hub đang giữ, tối đa 3 ghi chú gần nhất với việc đang dở và bước tiếp theo, và việc chưa ghi chú của phiên trước (R13). Phiên không commit có được ghi (R8).
- **R4 và R5 của bản trước còn giữ không?** Giữ cả hai (mục Design).
- **Agent kiểm ghi chú cũ thế nào?** Mỗi ghi chú kèm số commit đã chạm vào các file của nó kể từ khi ghi (R16), và kèm `source` để agent đọc bản đầy đủ rồi đối chiếu với code.
- **Đo "đỡ tốn token" thế nào?** R24.
- **Context đầu phiên chiếm tối đa bao nhiêu?** 4.096 byte đầu phiên, 2.048 byte mỗi prompt, 1.024 byte mỗi file (R13–R15).
- **Thứ tự thêm agent khác?** Không quyết ở change này. Agent nào nói MCP dùng được ngay qua tool và hướng dẫn (R18, R19); hook cho agent khác là change sau.

## Out of scope
- Vector DB, embedding, Postgres, viết lại bằng Rust.
- Đưa hub lên VPS.
- Phân tích cú pháp TypeScript hay ngôn ngữ khác ngoài C#.
- Hook cho agent ngoài Claude Code, Codex và Antigravity (hai agent sau được thêm bằng R40 ngày 2026-11-17); thay đổi gói cài Claude Desktop.
- Index thay đổi chưa commit (ghi chú chỉ ghi nhận là có file chưa commit).
- Hub tự lấy dữ liệu từ GitLab, Jira, Lark, Drive.
- Giao diện web để xem hub.
- Điều không được xảy ra dù kỹ thuật vẫn chạy: context không liên quan bị đưa vào phiên; cùng một mục bị đưa lại nhiều lần; agent bị chặn lại để ghi chú ở mọi lượt; hook làm phiên chậm thấy rõ.
