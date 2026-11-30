# Spec: Hub dùng được cho mọi repo, mọi ngôn ngữ
From: intent.md (2026-11-30). Status: accepted (Hai, 2026-11-30).

## Requirements

### A. Symbol, chữ ký, đồ thị gọi hàm cho mọi repo
- **R1.** Index của mọi convention (`generic`, `folder`, `his-server`) phải ghi danh sách symbol cấp gốc (`symbols`) có `signature` cho mọi file indexer đã parse được: C#, TS/TSX/JS, và các ngôn ngữ qua `tags.rs`. Hiện tại danh sách này chỉ có khi `conventions == HisServer`.
- **R2.** Sau khi index lại, mode `symbol`, `impact`, `overview` và caller/callee của `hub` trả đúng symbol trên repo không phải his-server. Tiêu chí kiểm:
  - `hub symbol ensure_server` (project context-hub) trả `hub/crates/plugin/src/server.rs:131` kèm ít nhất một caller hoặc callee.
  - Một fixture TS và một fixture Python/Java (trong `tests/fixtures/` hoặc test Rust) cũng trả đúng.
- **R3.** Không mất gì trên his-server. Với cùng commit his-server, index mới có số symbol, số cạnh `calls`, endpoint, handler, entity, tính năng bằng hoặc nhiều hơn index cũ. Các test hiện có (1680) vẫn xanh mà không sửa test.
- **R4.** Tương thích index cũ. Hub mới vẫn nạp được `index.json.gz` cũ (không có `symbols` cho repo thường). Khi `symbol`/`impact` rỗng vì repo chỉ có index cũ không chữ ký, câu trả lời phải có lý do riêng, `reason: "index_without_signatures"`, và gợi ý chạy `ctxhub index run`. Không trả `symbol_not_found` như hiện nay.

### B. Bỏ mặc định MedViet
- **R5.** Convention mặc định khi repo không khai báo (không có `ctxhub.json`, không có `.ctxhub/repo.json`) là `generic` ở **mọi** nơi. Hiện có 5 chỗ mặc định khác nhau:
  - `core/src/config.rs` `load_repo_config` → his-server
  - `plugin/src/repo.rs:101` → his-server
  - `store/src/queries/common.rs:92` → his-server
  - `index/src/setup.rs:200` → luôn ghi his-server
  - `index/src/enroll.rs:277` → his-server nếu tên repo là `his-server`, còn lại generic

  Không có ngoại lệ nào theo tên repo hay bố cục thư mục (anh Hai chốt 2026-11-30: không bó buộc vào his-server). `his-server` chỉ bật khi repo khai báo (`ctxhub.json`, `--conventions his-server`, hoặc giá trị đã lưu trong `repos`/`repo.json`). Fixture `tests/fixtures/mini-his` được thêm `ctxhub.json` khai báo `{"conventions":"his-server"}`. Đây là dữ liệu fixture theo yêu cầu mới, không sửa assert nào (anh Hai duyệt).
- **R6.** `feature_regex` mặc định là rỗng: không tìm mã tính năng. Mã MedViet (`DEFAULT_FEATURE_REGEX` hiện tại) chỉ áp dụng khi:
  - repo khai báo nó, hoặc
  - convention là `his-server` (preset his-server mang sẵn regex này).

  Repo không có regex thì không sinh node `feature` từ mã. Mode `feature` trả lý do `no_feature_regex` thay vì kết quả nhiễu. Hiện context-hub đang có 15 "tính năng" kiểu `M02F00720` bắt được trong fixture/tài liệu.
- **R7.** Repo đã ghi danh không đổi hành vi. Bảng `repos` và `.ctxhub/repo.json` đã lưu `conventions` và `feature_regex` (hiện 23 repo đều lưu regex MedViet), và giá trị đã lưu luôn thắng mặc định mới. Không migrate xóa regex: repo MedViet thường như turbo-web, dhsc thật sự dùng mã `M02F…`. Ghi danh mới thì không tự ghi regex MedViet nữa:
  - `store/src/repos.rs:205` hiện thay `""` bằng `DEFAULT_FEATURE_REGEX`. Sửa để `""` được lưu là `""` (tắt), trừ convention `his-server`.
  - **Sửa đổi khi build (2026-12-01, theo tiêu đề R7):**
    - Giao thức ghi danh phân biệt "không khai báo" (bỏ khoá) với "khai báo".
      - Không khai báo: lần đầu ghi danh nhận mặc định theo convention; ghi danh lại thì giữ giá trị đã lưu.
      - Khai báo `""`: tắt mã tính năng với mọi convention, kể cả his-server. Điều này thay cho câu "trừ convention his-server" ở trên.
    - `conventions` dùng cùng quy tắc (review F1).
    - `ctxhub index setup` ghi convention đã resolve (review F2).
  - `index/src/enroll.rs:228,290` hiện ghi `DEFAULT_FEATURE_REGEX`. Sửa để ghi mặc định theo R6.
  - Repo đã ghi danh muốn tắt mã tính năng (như context-hub) thì khai báo `"feature_regex": ""` trong `ctxhub.json`. File này thắng `repo.json`, nên `""` phải được đọc là "tắt", không phải "không khai báo". Change này làm việc đó cho chính repo context-hub, để kiểm R6 trên DB thật.
- **R7b.** Phía server bỏ mặc định toàn cục `common::config()` (`store/src/queries/common.rs:86`). Cả 5 chỗ đang dùng nó đều lấy `feature_regex` theo phạm vi của lời gọi:
  - `queries/search.rs:92`, `queries/memory.rs:876`, `queries/history.rs:354`: tìm mã trong câu hỏi, recall, timeline. Có repo thì dùng regex của repo đó. Chỉ có project thì gộp các regex khác rỗng của các repo trong project. Không có project (recall nhiều project) thì gộp regex của mọi repo người hỏi thấy được.
  - `queries/symbols.rs:97`: tính năng của symbol theo đường dẫn. Dùng regex của repo chứa symbol (theo `rsk`).
  - `notes.rs:294`: mã tính năng gắn vào ghi chú lúc ghi. Dùng regex của repo của ghi chú; ghi chú không có repo thì dùng regex gộp của project. Ghi chú cũ đã lưu mã giữ nguyên, không tính lại (em chọn).
- **R8.** Code của MedViet (`frameworks/hisserver.rs`, `conventions.rs`, `MODULE_DIR`/`FEATURE_SUFFIX` trong `core/src/features.rs`) chỉ chạy khi convention là `his-server` hoặc repo có `feature_regex`. Không chạy cho repo `generic` mặc định. `mediatr.rs` là framework .NET chung, giữ nguyên, bật theo nhận diện như các framework khác.

### C. `fast_search` toàn project
- **R9.** `fast_search` không truyền `repo`, trên DB thật hiện tại (project medviet, 23 repo):
  - p95 ≤ 1,5 s cho mỗi truy vấn đo trong intent: `đơn thuốc` depth 0 và 1, `prescription` depth 1, `PrescriptionService` depth 1.
  - Có `repo` thì vẫn ≤ 100 ms như hôm nay.
  - Ngưỡng 1,5 s là em chọn: gấp khoảng 30 lần nhanh hơn hiện nay và vẫn dưới ngưỡng người dùng thấy treo.
- **R10.** Kết quả của `fast_search` sau khi sửa giữ cùng thứ tự top kết quả với bản hiện tại trên các truy vấn ở R9, so trên 12 seed đầu, ít nhất 10/12 trùng. Không đổi định dạng trả về và quỹ 6.144 byte.
- **R11.** Có test hiệu năng tự động cho `fast_search` trên hub tạm nhiều repo, giống `plugin/tests/latency.rs`: ≥ 30 repo, đủ node để lỗi O(repo × kết quả khớp) hiện ra. Test phải đỏ với code hiện tại.

### D. Chung
- **R12.** Độ trễ hook p95 < 300 ms (`plugin/tests/latency.rs`) giữ nguyên.
- **R13.** Nếu đổi schema SQLite thì phải có migrate tự chạy khi mở DB. DB thật 1,3 GB không phải xóa hay nạp lại từ đầu.
- **R14.** Cập nhật `AGENTS.md`/README: convention mặc định, cách bật preset his-server và `feature_regex`, số ngôn ngữ thực tế (13 tên trong `lang.rs`; AGENTS.md đang ghi 16, sửa cho đúng con số đếm được). Sửa đổi khi build: con số 13 là đếm sai; `LANGS: [LangSpec; 16]` nên 16 là đúng (TS và TSX tính riêng) và tài liệu giữ 16.

## Design

### 1. Symbol có chữ ký cho mọi convention (R1–R4)
- Trong `index/src/build.rs`, đưa đoạn gom `c.symbols` từ `files.cs`, `files.ts`, `files.generic` (dòng 341–353) ra **ngoài** nhánh `if cfg.conventions == Conventions::HisServer`. Nhánh his-server chỉ giữ:
  - phần gán feature/module theo đường dẫn (dòng 330–338),
  - `collect_his_server`.
  - Riêng `c.calls = resolve_calls(&files.cs)` ở lại nhánh his-server. Cạnh `calls` cho mọi repo đã có trong `graph.edges`: context-hub 14.977 cạnh, turbo-web 12.988.
- Store đã gộp `symbols` với `graph.symbols` theo id (`store/src/ingest.rs:9`, `:321`), nên node `symbol` sẽ có `signature`. `INDEX_SYMBOL` và các view ở `store/src/db.rs:158,162` không cần đổi.
- Thứ tự gán feature/module: với his-server giữ như cũ. Với repo khác, `feature`/`module` của symbol lấy từ `feature_of_path`, và hàm này trả rỗng khi không có regex (R6).
- Kích thước: `body` hầu như là `None` (`tags.rs:235`, `typescript.rs:430`), nên index chỉ tăng thêm chữ ký. Builder đo kích thước `index.json.gz` của context-hub trước/sau và ghi vào progress.md. Nếu tăng quá 50% thì báo lại trước khi đi tiếp.
- R4: trong `get_symbol`/`impact`, khi `find_symbols` rỗng, kiểm thêm xem trong scope có node `symbol` cùng tên mà không có `signature` không. Có thì trả `index_without_signatures`. Một truy vấn phụ chỉ chạy khi kết quả rỗng nên không ảnh hưởng đường nhanh.

### 2. Mặc định trung lập (R5–R8)
- `Conventions` có `impl Default` trả `Generic` (`core/src/config.rs`). Mọi chỗ nêu ở R5 dùng `Conventions::default()`. `setup.rs` không ghi cứng `"his-server"`; `enroll.rs` bỏ nhánh so tên `his-server`.
- `feature_regex`:
  - Đổi kiểu trong `CtxhubConfig` sang nghĩa "rỗng = tắt", vẫn là `String`.
  - `DEFAULT_FEATURE_REGEX` đổi tên thành `HIS_SERVER_FEATURE_REGEX`.
  - Mặc định là `""`, trừ khi convention là `his-server`.
  - `extract_feature_codes`, `feature_of_path`, `module_of` trả rỗng khi regex rỗng.
  - `store/src/repos.rs:205` và `enroll.rs` sửa theo R7.
- Server (R7b): thêm một hàm store, ví dụ `feature_regexes(c, scope) -> Vec<Regex>`, đọc `feature_regex` từ bảng `repos` theo scope và cache theo vòng đời kết nối. Hàm `extract_feature_codes` nhận danh sách regex. Danh sách rỗng thì không có mã.
- `conventions.rs`, `frameworks/hisserver.rs`: gate theo `cfg.conventions == HisServer`. Builder kiểm xem `frameworks::every()` có đang chạy `HisServer` cho mọi repo không (`frameworks/mod.rs:46`). Nếu có thì thêm điều kiện convention vào `detect`.
- Dữ liệu cũ: không migrate bảng `repos` hay `repo.json`, vì repo MedViet cần giữ regex. context-hub tắt mã bằng `ctxhub.json` (R7) rồi index lại. Các repo không phải MedViet khác, nếu có, làm tương tự.

### 3. `fast_search` toàn project (R9–R11)
- Bước 1, đo trước khi sửa. Builder thêm thời gian từng phần (FTS, trigram, fallback LIKE, symbol MATCH ở dòng 657, mở rộng đồ thị) qua log debug hoặc test, để xác nhận chỗ nóng. Giả thuyết đang có:
  - (a) `node_fts MATCH` / `node_trigram MATCH` chạy một lần cho mỗi repo (dòng 393, 402, 657). Mỗi lần SQLite lấy hết kết quả khớp toàn DB rồi mới lọc `n.rsk`.
  - (b) fallback `LIKE` (dòng 416) quét toàn bộ node của repo không có kết quả khớp.
- Bước 2, hướng sửa mà em chọn (builder được đổi nếu số đo chỉ ra chỗ khác):
  - Gộp các truy vấn MATCH theo từng repo thành **một** truy vấn cho mọi `rsk` (`n.rsk IN (SELECT value FROM json_each(?))`). Giới hạn số kết quả mỗi repo bằng `ROW_NUMBER() OVER (PARTITION BY n.rsk ...)`, giữ đúng các LIMIT 80/60 hiện có.
  - Chỉ chạy fallback LIKE khi **cả project** không có kết quả MATCH nào, không phải theo từng repo. Thêm `LIMIT` cứng cho số node quét.
- Không thêm bảng hay index mới nếu bước 2 đủ đạt R9. Nếu cần (ví dụ thêm cột `rsk` vào bảng FTS) thì theo R13 và báo lại trước.
- Test (R11): sinh hub tạm bằng code test hiện có (cách `latency.rs` dựng 35 repo), đặt ngưỡng theo tỉ lệ (toàn project ≤ k × một repo) để không phụ thuộc tốc độ máy. Số đo trên DB thật ghi vào progress.md bằng `probe.ts`/`fs.ts`, chép script vào `bench/` nếu cần giữ.

### 4. Thứ tự làm (gợi ý cho plan)
Làm C trước, vì độc lập và người dùng thấy ngay. Sau đó A, rồi B. Phần B dựa vào A: khi bỏ mặc định his-server, repo thường cần có sẵn symbol có chữ ký.

### Quyết định em tự chọn (anh xem kỹ)
1. Ngưỡng `fast_search` p95 ≤ 1,5 s (R9) và tiêu chí 10/12 seed trùng (R10).
2. `feature_regex` mặc định rỗng, tức repo thường không có "tính năng" theo mã cho tới khi khai báo (R6).
3. (Đã bỏ theo anh Hai) Không còn ngoại lệ his-server theo tên hay thư mục. Repo his-server đã ghi danh giữ convention nhờ giá trị đã lưu.
4. Không tự index lại trên hub; index cũ trả lý do `index_without_signatures` (R4).
5. Ngưỡng báo lại khi index tăng > 50%.
6. Không migrate xóa regex MedViet trên 23 repo đã ghi danh. Repo nào muốn tắt thì khai báo `"feature_regex": ""` trong `ctxhub.json` (R7).
7. Regex theo phạm vi lời gọi, gộp khi phạm vi rộng; ghi chú cũ không tính lại mã (R7b).

## Policies applied
Repo chưa có policy skill nào (`.agents/skills/policy-*` và `.claude/skills/policy-*` không tồn tại). Ràng buộc lấy từ `AGENTS.md`:
- không tích hợp hệ thống ngoài;
- dữ liệu chỉ dưới `CTXHUB_DATA`, test dùng thư mục tạm;
- `index` không phụ thuộc `store`;
- hook/bridge không mở SQLite khi không cần;
- test đỏ thì sửa code, không sửa test.

## Flagged concerns
- **Chỗ nóng của `fast_search` mới là suy luận**, chưa profile (Design 3, bước 1). Nếu nguyên nhân khác thì hướng sửa đổi theo, nhưng R9–R11 giữ nguyên.
- **R3 cần một bản index his-server để so.** Máy này có submission 719 (his-server, `feat/kho-chi-dinh-tmv`) nhưng có thể không có checkout his-server ở cùng commit. Nếu không index lại được thì so trên fixture `tests/fixtures/mini-his` và ghi rõ giới hạn đó.
- **Change `2026-11-29-hub-find-ranking` (đang ở spec) cũng sửa vùng store.** Hai change có thể đụng nhau ở `queries/`. Nên làm một change xong rồi mới làm change kia, hoặc gộp khi plan.

## Answers to open questions
- **"Mọi ngôn ngữ"**: là các ngôn ngữ indexer đã parse (13 tên trong `lang.rs`). Không thêm ngôn ngữ mới (anh đã duyệt giả định).
- **his-server**: giữ làm preset, chỉ bật khi repo tự khai báo (R5). Mã MedViet chuyển vào preset (R6).
- **Index lại**: người dùng tự chạy `ctxhub index run` hoặc qua hook `post-commit`; hub báo lý do khi index cũ (R4).
- **Ngưỡng `fast_search`**: p95 ≤ 1,5 s toàn project trên DB thật (R9, em chọn).
- **Dọn index của nhánh cũ**: để change riêng (anh đã duyệt giả định).

## Out of scope
- Thêm ngôn ngữ tree-sitter mới.
- Dọn hoặc hết hạn index của nhánh cũ, thu nhỏ DB/WAL.
- Tự suy ra "tính năng" cho repo thường từ thư mục hay cộng đồng trong đồ thị.
- `hub find` theo tên chậm (p95 khoảng 1 s); thuộc `2026-11-29-hub-find-ranking`.
- Tự index lại các repo trên hub; đổi tên hay gỡ preset his-server.
- **Anti-goal:** bản sửa làm his-server mất endpoint/handler/tính năng, hoặc `fast_search` nhanh lên nhờ bỏ bớt nguồn kết quả mà không nói ra. Cả hai đều tính là thất bại dù test xanh.
