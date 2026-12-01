# Intent: Hub dùng được cho mọi repo, mọi ngôn ngữ
Author: Hai (owner). Status: accepted (Hai, 2026-11-30). Source: idea.

## Problem
Lời anh Hai: "hiện tại vẫn còn phụ thuộc vào các repo của medviet hả? Anh muốn nâng cấp lên có thể dùng cho mọi repo và ngôn ngữ!"

Hôm nay (đo ngày 2026-11-30 trên hub local) các phần phân tích sâu nhất của hub chỉ chạy đúng với repo theo kiểu his-server của MedViet:
- Hỏi một hàm có thật bằng mode `symbol` trên repo không phải his-server thì nhận `symbol_not_found`. Ví dụ `ensure_server` ở `hub/crates/plugin/src/server.rs:131` có trong DB nhưng không trả về. Lỗi xảy ra trên context-hub (Rust), turbo-web (TypeScript) và dhsc-his-warehouse-management (C#, convention generic). Mode `impact` và danh sách caller/callee dùng cùng bộ lọc, nên có thể cũng thiếu kết quả (chưa kiểm riêng).
- Tính năng mặc định được nhận theo mã MedViet: thư mục module 2–3 chữ hoa, mã `<MODULE>F<5 số>`. Repo khác chỉ có tính năng nếu tự viết `feature_regex`.
- `fast_search` toàn project khi không truyền `repo` mất 8–73 s trên project medviet (23 repo, 87 repo×nhánh, khoảng 476 nghìn node). Có `repo` thì khoảng 50 ms. Hub càng chứa nhiều repo thì càng chậm.

## Proposed outcome
- Một repo bất kỳ, thuộc một trong các ngôn ngữ indexer đã parse, khi index ở convention mặc định thì có đủ những gì his-server đang có: symbol kèm chữ ký; `hub` mode `symbol`, `impact`, `overview` trả đúng hàm, caller, callee; `find` theo tên hàm ra đúng chỗ.
- Bản thân code không còn quy ước nào chỉ đúng cho MedViet làm mặc định. Quy ước của MedViet (his-server, MediatR, mã tính năng `M02F00720`) chỉ được bật khi repo khai báo.
- `fast_search` toàn project trả lời nhanh cả trên hub nhiều repo. Ngưỡng cụ thể do spec chốt.
- Tiêu chí kiểm: `hub symbol ensure_server` trên context-hub trả đúng `server.rs:131`, có caller/callee. Repo his-server hiện có không mất kết quả nào so với hôm nay.

## Affected users and systems
- Người dùng: dev/BA dùng hub trên repo ngoài MedViet, gồm cả chính repo context-hub và người dùng cộng đồng (README public, Apache-2.0). Dev MedViet vẫn dùng his-server, turbo-web, dhsc.
- Indexer `crates/index`: `build.rs`, `frameworks/hisserver.rs`, `frameworks/mediatr.rs`, `conventions.rs`, `resolve.rs`.
- Cấu hình `crates/core`: `config.rs` (`Conventions`, `DEFAULT_FEATURE_REGEX`), `features.rs`.
- Store `crates/store/src/queries/` (`common.rs`, `symbols.rs`, `fast_search.rs`) và các tool MCP dùng chúng (`hub`, `fast_search`).
- Index đã nộp trên hub: các repo không phải his-server cần index lại mới có chữ ký.

## Current system
Đã kiểm trong code và DB (`~/.ctxhub/data/hub.sqlite`), commit 148a43d:
- **Có sẵn:**
  - Indexer parse 13 ngôn ngữ qua tree-sitter (`crates/index/src/lang.rs`: csharp, tsx, python, java, rust, go, kotlin, php, ruby, c, swift, scala, bash; AGENTS.md ghi 16).
  - Có framework riêng cho Spring, Django, FastAPI, Flask, Nest, Next, Express, ASP.NET, Axum, Actix (`crates/index/src/frameworks/`).
  - Đồ thị gọi hàm đã có cho repo thường: số cạnh `calls` là context-hub 14.977, turbo-web 12.988, his-server 12.518.
  - `feature_regex` đã cấu hình được qua `ctxhub.json`.
  - Có 3 convention: `HisServer`, `Generic`, `Folder` (`crates/core/src/config.rs:9`).
- **Chỉ có một phần:**
  - Danh sách symbol cấp gốc kèm `signature` chỉ được điền khi `conventions == HisServer` (`crates/index/src/build.rs:329`). Repo khác chỉ có `graph.symbols`, và trong đó không cái nào có `signature` (context-hub: 5.318 symbol, 0 có chữ ký).
  - Store lọc symbol bắt buộc `signature IS NOT NULL` (`INDEX_SYMBOL`, `crates/store/src/queries/common.rs:360`). Vì vậy `symbol`/`impact` bỏ qua toàn bộ symbol của repo thường.
  - Khoảng 30 nghìn symbol của vài nhánh his-server có `lang` rỗng.
- **Mặc định gắn MedViet:**
  - `DEFAULT_FEATURE_REGEX` là mã MedViet (`config.rs:35`).
  - `MODULE_DIR` và `FEATURE_SUFFIX F[0-9]{5}` viết cứng (`crates/core/src/features.rs:10-11`).
  - `default_exclude` khác nhau theo his-server (`config.rs:52`).
  - Tên tool cũ `medviet-context-hub` chỉ còn để đổi luật quyền (`crates/server/src/allow_run_tool.rs:10`).
- **Hiệu năng:** `fast_search` chạy FTS/trigram MATCH riêng cho từng repo×nhánh rồi mới lọc `rsk` (`crates/store/src/queries/fast_search.rs:384`). Mỗi vòng quét lại toàn bộ kết quả khớp của cả DB. Đây là suy luận từ code và số đo, chưa profile.
- **Change liên quan:** `2026-11-26-fast-search` (tạo tool, đã xong 4/4) và `2026-11-29-hub-find-ranking` (thứ tự kết quả `find`, đang ở spec) chạm cùng vùng store nhưng không trùng mục tiêu.

## Constraints
- Không làm hỏng his-server: kết quả `symbol`, `impact`, `feature`, endpoint/handler của các repo MedViet hiện có phải giữ nguyên hoặc tốt hơn. Test hiện có (1680 test xanh) không được sửa để cho qua.
- Độ trễ hook p95 dưới 300 ms (`hub/crates/plugin/tests/latency.rs`) giữ nguyên.
- Định dạng `index.json.gz` thay đổi phải tương thích: hub mới nạp được index cũ; khi gặp index cũ không có chữ ký thì hub nói rõ là cần index lại, không trả rỗng âm thầm.
- Không tích hợp hệ thống ngoài; dữ liệu chỉ dưới `CTXHUB_DATA`; không chép mã từ Graphify/GitNexus (chỉ tham khảo).
- DB thật hiện khoảng 1,3 GB; thay đổi schema phải có đường migrate, không bắt xóa dữ liệu.

## Open questions
- (Giả định) "Mọi ngôn ngữ" nghĩa là: mọi ngôn ngữ indexer đã parse đều được hỗ trợ đầy đủ như C# của his-server. Thêm ngôn ngữ mới (ví dụ Dart, Elixir, Lua) không thuộc change này. Anh muốn thêm ngôn ngữ nào ngay thì ghi vào đây.
- (Giả định) Giữ his-server như một tùy chọn mà repo MedViet khai báo trong `ctxhub.json`, không xóa. Repo MedViet chưa khai báo `feature_regex` thì vẫn nhận mã MedViet: mặc định cũ chuyển vào tùy chọn his-server, hoặc hub đọc cấu hình cũ. Spec chốt cách làm.
- (Giả định) Index lại các repo không phải his-server là chấp nhận được (người dùng tự chạy `ctxhub index run` hoặc qua hook `post-commit`); hub không tự index lại.
- Ngưỡng thời gian cho `fast_search` toàn project (spec chốt, đo trên DB thật).
- Có gộp việc dọn index của nhánh cũ (87 repo×nhánh, WAL 115 MB) vào change này không, hay để change riêng? Mặc định: để change riêng.
