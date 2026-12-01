# Review: Hub dùng được cho mọi repo, mọi ngôn ngữ
Range: ca79512..245cf4b. Reviewer: Claude Opus 5.5 (subagent, toàn nhánh, đọc 4 lượt). Ngày: 2026-12-01. Pass và mức độ theo REVIEW.md.

Reviewer tự chạy `cargo test --workspace`: 1715 pass, 0 fail. Chưa chạy nhóm A (`bun test`) và clippy. Trên bản copy DB: index context-hub mới có 0/5.396 symbol thiếu chữ ký, index cũ 5.315/5.315.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | hub/crates/index/src/enroll.rs:280-284; hub/crates/store/src/repos.rs:264,270 | Ghi danh lại repo his-server khi không có cờ, không có `ctxhub.json`, không có `repo.json` (bản clone mới, máy mới, `enroll --all`): client gửi `generic` (mặc định), và hai câu `UPDATE repos` ghi đè convention đã lưu. `repo.json` mới thành generic nên index sau mất endpoint, handler và mã tính năng theo đường dẫn. Đây là anti-goal của spec, trái R7 ("giá trị đã lưu luôn thắng"). `feature_regex` đã được bảo vệ, còn `conventions` thì chưa. | fixed d9d42c0 |
| 2 | Bugs | Important | hub/crates/index/src/setup.rs:200-203 | `ctxhub index setup` ghi `"conventions":"generic"` tường minh vào `ctxhub.json`. Với repo đã ghi danh his-server có `repo.json` his-server và không có `ctxhub.json`, chạy setup tạo ra `ctxhub.json` generic thắng cache mãi về sau. | fixed d9d42c0 |
| 3 | Bugs | Nit | hub/crates/core/src/features.rs:36 | Regex đã lưu có thể khớp chuỗi rỗng (ví dụ `[A-Z]*`), làm `codes_in` trả `""` thành mã tính năng. Regex giờ chạy cả phía server, và `/api/repos` không kiểm. Cần bỏ qua kết quả khớp rỗng. | fixed d9d42c0 |
| 4 | Compliance | Nit | hub/crates/index/src/frameworks/mod.rs:46; hub/crates/index/src/entities.rs:80 | R8 chưa đạt: `HisServer` vẫn chạy cho mọi repo nhờ phát hiện theo đường dẫn, và entities truyền `default_config()` MedViet. Ảnh hưởng thực tế với repo ngoài MedViet gần như bằng 0. Plan không có bước nào cho R8, và test dùng làm Proof không kiểm điều này. | cần người quyết: chỉ chạy bộ nhận diện his-server và entities khi repo khai báo có thể mất route của repo C# MedViet loại generic (vd. dhsc) |
| 5 | Compliance | Nit | sdlc/changes/2026-11-30-any-repo-any-language/spec.md (R7); progress.md | Hai lệch spec chưa ghi lại: (a) theo R7, `""` khai báo nghĩa là tắt kể cả với his-server (theo tiêu đề R7, không theo gạch đầu dòng), cần ghi vào spec; (b) progress.md dừng ở Task 1, các bảng đo, kích thước index và output test/clippy chỉ nằm trong `.ai-sdlc`. | fixed (spec.md ghi sửa đổi khi build; progress.md cập nhật — commit review findings addressed) |

Re-review phạm vi sửa d916067..374bb7f (Opus): F1–F3 đã hết, không lỗi mới. cargo test 1720 pass (d9d42c0); clippy sạch; nhóm A `bun test` 124/124 (374bb7f, base ca79512 cũng 124/124). Harness nhóm A (`tests/plugin-hook-harness.ts:121-123`) đổi `feature_regex: ""` sang regex his-server: chỉ đổi phần dựng dữ liệu, không đổi assert.

Còn lại sau vòng sửa (cần người quyết ở finish):
- Chạy `ctxhub index setup` trên bản clone chưa có cache vẫn ghi `"conventions":"generic"` mà không hỏi hub. Lần ghi danh sau coi giá trị đó là khai báo, nên ghi đè his-server đã lưu. Reviewer xếp mức Minor, đây là phần còn lại của F1/F2.
- Đổi convention bằng `--conventions` mà không khai báo `exclude`: client gửi `exclude` cũ hub đang lưu, không dùng mặc định của convention mới.

Nit vượt cap: 1. R14: spec ghi "13 ngôn ngữ" là sai, `LANGS: [LangSpec; 16]` mới đúng; lỗi nằm ở plan/spec, không phải code.

## Declined to judge
- Số liệu his-server trên checkout his-server thật: máy không có checkout này, nên chỉ so được trên fixture mini-his.
- p95 trên hub thật so với bản copy cache lạnh: reviewer chỉ có bản copy.

## Verdict
Ready to merge: With fixes. fast_search, symbol cho mọi convention và regex theo từng repo đều tốt và có test (1715/0). Nhưng ghi danh lại và `setup` vẫn ghi `generic` đè lên convention his-server đã lưu, dẫn thẳng tới anti-goal khi dùng bản clone mới. Cần sửa F1, F2 và chạy test nhóm A trước khi merge.
