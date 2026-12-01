---
change: 2026-11-30-any-repo-any-language
title: Hub dùng được cho mọi repo, mọi ngôn ngữ
owner: Hai
stage: done
next: Hai review/merge PR; quyết F4 và xác nhận các đổi assert/setup test trong PR; follow-up có thể: tự ghi danh repo mới (auto_enroll), sửa setup trên clone chưa có cache
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-30 }
  spec: { by: Hai, at: 2026-11-30 }
  plan: { by: Hai, at: 2026-11-30 }
  review: { by: Hai, at: 2026-12-01 }
links: { pr: "https://github.com/haringuyendev/context-hub/pull/2" }
---
## Log
### 2026-11-30 — Hai + Claude
- Kiểm tra hub Rust: build, test (1680 pass, 0 fail), clippy sạch. Đo độ trễ trên hub local: `fast_search` toàn project medviet 8–73 s; mode `symbol` trả rỗng trên repo không phải his-server.
- Khảo sát indexer, store, DB; viết intent.md bản nháp. Chưa commit, chờ Hai duyệt.
- Hai duyệt intent (giữ các giả định trong Open questions làm mặc định cho spec).
- Viết spec.md (R1–R14, R7b); builder check nêu 2 điểm (regex MedViet đã lưu tự động khi ghi danh; 5 chỗ dùng config() toàn cục), em tự quyết cả 2 (quyết định 6–7). Chưa commit, chờ Hai duyệt.
- Hai duyệt spec.
- Viết plan.md (8 task, thứ tự C → A → B → nghiệm thu). Phát hiện: fixture mini-his và langs/* không có ctxhub.json, đang dựa vào mặc định his-server; đề xuất nhận his-server theo bố cục HIS.API/ + HIS.Server/ (lệch R5, chờ Hai duyệt). Chưa commit.
- Hai duyệt plan, chọn subagent-driven; bỏ mọi ngoại lệ his-server (theo tên/thư mục): mặc định luôn generic, fixture mini-his tự khai báo ctxhub.json. Đã sửa spec R5 và plan Task 5 theo đó.
- Worktree: .claude/worktrees/any-repo-any-language, nhánh change/2026-11-30-any-repo-any-language (từ ca79512). Baseline cargo test: 142 binary, 1680 pass, 0 fail.
- Build (subagent-driven): Task 1 complete (8f8a01e, review clean): test đếm MATCH (đỏ: 48 lệnh cho 30 repo, #[ignore]) + bench/fast-search-real.ts. Mốc trước khi sửa trên bản copy DB (cổng 7790): p95 toàn project 5,8–36,5 s, có repo 37 ms. Task 2 (gộp truy vấn fast_search) đang chạy. Rủi ro: số đo trên bản copy có cache lạnh khác hub thật.

### 2026-12-01 — Hai + Claude
- Build xong 8/8 task, mỗi task qua review riêng. Rulings và các minor hoãn nằm trong ledger `.ai-sdlc/sdd/2026-11-30-any-repo-any-language/ledger.md`; build log sẽ tổng hợp sau fix-review.
  - **fast_search** (Task 1–2: 8f8a01e, f6d16bc, f182e42, 265b6a0). Đo trên bản copy DB thật, cổng riêng, binary nhánh, cache lạnh:
    - p95 toàn project từ 5,8–36,5 s xuống 59–664 ms.
    - Khi có repo: 36 ms.
    - Seed trùng mốc gốc 3/3 mỗi truy vấn; 9/9 khi có repo.
    - Số lệnh MATCH cho 30 repo từ 48 còn 6.
  - **Symbol cho mọi convention** (Task 3: 12f75e2). Fixture mini-his giữ nguyên (29, 4, 3, 2, 1, 2, 8). Index context-hub gzip tăng từ 1.240.713 lên 1.422.566 byte (+14,7%).
  - **Task 4** (15a1d30, b167805): reason `index_without_signatures` kèm gợi ý chạy `ctxhub index run`.
  - **Task 5** (220813d): mặc định convention là generic, không còn ngoại lệ his-server; fixture mini-his tự khai báo his-server. 5 assert test mã hoá mặc định cũ được cập nhật theo R5, cần Hai xác nhận.
  - **Task 6** (61afb3f, 166a1da): feature_regex mặc định `""` (tắt), his-server là preset. Ghi danh lại mà không khai báo regex thì giữ regex đã lưu. 3 assert và dữ liệu test cập nhật theo R6, cần Hai xác nhận.
  - **Task 7** (6b5b715): server lấy regex theo repo/project, bỏ `common::config()`. Sửa setup của 19 test để khai báo his-server; không đổi assert nào.
  - **Task 8** (31466d8): nghiệm thu trên bản copy.
    - `ensure_server` → `server.rs:131`, có caller.
    - `M02F00720` → `no_feature_regex`.
    - `ctxhub.json` của repo tắt mã tính năng; tài liệu đã cập nhật.
    - `cargo test` 1715 pass, 0 fail; clippy sạch.
- Review toàn nhánh (Opus): With fixes.
  - 2 Important: ghi danh lại và `setup` ghi generic đè lên convention his-server đã lưu.
  - 3 Nit, cộng 1 nit chỉ ghi số đếm.
  - Đã ghi review.md.
- Fix-review đang chạy:
  - Một agent sửa F1, F2 và F3, rồi chạy cargo test, clippy và nhóm A bun test.
  - F4 (gate HisServer/entities theo convention) để Hai quyết.
  - F5: đã ghi vào spec.md hai điểm lệch (giao thức ghi danh; số ngôn ngữ 16). Chưa commit.
  - Rủi ro: nhóm A chưa từng chạy trên nhánh.

### 2026-12-01 — Hai + Claude (build log)
- Fix-review:
  - F1–F3 sửa ở d9d42c0; harness nhóm A ở 374bb7f. Re-review sạch.
  - Kết quả: cargo test 1720 pass, clippy sạch, nhóm A 124/124.
  - F4 cần Hai quyết.
  - Còn lại sau vòng sửa: setup trên bản clone chưa có cache vẫn ghi generic (Minor); đổi convention thì client gửi exclude cũ.
- Chưa làm:
  - Kiểm trên checkout his-server thật (máy không có).
  - Cài binary mới lên hub thật (nghiệm thu chỉ trên bản copy DB).
  - Index lại các repo.
- Rulings I made (theo thứ tự trong ledger; không dòng nào là guess):
  - | Task 3, Task 4 tự thân | Trước Task 5, fixture langs/* không có ctxhub.json nên mặc định là his-server; test "generic" có thể xanh sẵn mà không chứng minh gì | Ruling: [self] Test Task 3/4 ghi `ctxhub.json` `{"conventions":"generic"}` vào bản copy tạm của fixture — plan Task 3 Step 3 đã nêu; áp dụng cả Task 4 — inferred — test giả xanh nếu bỏ qua |
  - | Task 2 Step 4, Task 8 Step 1–3 | Plan cài binary nhánh chưa merge vào ~/.local/bin, khởi động lại server thật và nộp index lên hub thật: tác động ngoài worktree tới plugin anh Hai đang dùng | Ruling: [self] Không thay binary cài đặt, không đụng server/hub thật. Đo và nghiệm thu trên bản copy DB (`cp ~/.ctxhub/data/hub.sqlite*` vào scratch), chạy `ctxhub serve` của worktree ở cổng riêng với CTXHUB_DATA=bản copy; index context-hub qua CTXHUB_CONFIG_DIR tạm trỏ cổng đó. `bench/fast-search-real.ts` nhận `--url` — inferred — nếu sai: số đo trên bản copy có thể khác nhẹ so với hub thật (cùng dữ liệu, cache lạnh) |
  - Task 1: Ruling: [implementer] trường seed là `seeds` (đọc từ fast_search.rs ~864) — controller đã xác minh bằng chạy thật (3–9 seed/truy vấn) — measured — không
  - Task 1: Ruling: [implementer] repo "không có discovery meta" làm bằng cách bỏ discovery_graph khỏi index của repo lẻ — inferred — nếu sai: nhánh không-discovery không được phủ
  - Task 1: Ruling: [self] R10 so trên min(12, số seed thật có): toàn project chỉ trả 3 seed (quỹ 6.144 byte), nên tiêu chí là ≥ ⌈10/12 × n⌉ seed trùng (n=3 → 3/3) — measured — nếu sai: tiêu chí lỏng hơn ý spec
  - Task 2: Ruling: [implementer] LIKE fallback toàn project thêm ORDER BY n.id LIMIT 60 cho tất định — inferred — thấp
  - Task 2: Ruling: [self] R10 ràng buộc: cửa sổ mỗi rsk sắp theo n.id (giữ đúng tập ứng viên cũ = thứ tự rowid của FTS5), không theo rank; cải thiện xếp hạng BM25 để change khác — measured (0/3 seed do đổi thứ tự) — nếu sai: bỏ lỡ cải thiện chất lượng kết quả
  - Task 2: Ruling: [implementer] discovery_candidates/symbol_candidates và DNode thành #[doc(hidden)] pub để test gọi trực tiếp — inferred — lộ API nội bộ của crate store
  - Task 2: Ruling: [self] LIKE fallback chạy lại theo từng rsk rỗng (một câu lệnh, cửa sổ n.id ≤ 60 mỗi rsk), không theo cả project như plan ghi — spec R10 (giữ kết quả cũ) là ràng buộc cao hơn plan — inferred (reviewer chỉ ra lớp đầu vào từ 1–2 ký tự) — nếu sai: một câu lệnh LIKE thêm khi có repo rỗng, tốn thêm chút thời gian
  - Task 2: Ruling: [self] LIKE fallback giữ 60 dòng id nhỏ nhất mỗi repo; khi repo có > 60 dòng LIKE khớp, bản cũ trả theo thứ tự quét chỉ mục idx_node_file (do planner chọn, không phải hợp đồng) nên tập 60 có thể khác — chấp nhận, không bám thứ tự phụ thuộc planner — inferred — nếu sai: vài seed khác trong ca hiếm (từ 1–2 ký tự, > 60 khớp trong một repo)
  - Task 3: Ruling: [implementer] symbol module tổng hợp `<file>#<module>` của TS có signature `function <module>` thay vì rỗng, để mọi symbol đều có chữ ký — inferred — chữ ký giả có thể gây hiểu lầm khi đọc
  - Task 3: Ruling: [implementer] sửa assert cũ index/tests/generic.rs `symbols.len() == 0` → 3 symbol có chữ ký: assert này mã hoá đúng hành vi spec R1 bỏ đi (đổi hợp đồng đã duyệt), không phải nới test — inferred — chờ reviewer xác nhận
  - Task 3: Ruling: [implementer] giữ ENGINE_VERSION; cache parse cũ có thể còn symbol module chữ ký rỗng tới lần --full — inferred — chờ reviewer
  - Task 3: Ruling: [self] chấp nhận sửa assert index/tests/generic.rs (0 → 3 symbol có chữ ký): spec R1 đã duyệt đổi đúng hợp đồng này, assert mới chặt hơn — measured (reviewer xác nhận) — nếu sai: vi phạm luật "không sửa test" của AGENTS.md
  - Task 4: Ruling: [self] gợi ý `ctxhub index run` của R4 đặt ở store (Empty.hint tuỳ chọn, bỏ qua khi None) để mọi đường (symbol, impact, overview, REST) đều có; câu gợi ý tiếng Việt cố định — inferred — nếu sai: đổi chỗ đặt hint sang server
  - Task 5: Ruling: [self] cập nhật 5 assert mã hoá mặc định his-server cũ sang generic (core/tests/config.rs:22,213,218; index/tests/cli_tool.rs:177; index/tests/enroll.rs:70-74; plugin/tests/hooks.rs:300), giữ độ chặt (giá trị chính xác) — spec R5 đã duyệt + anh Hai chỉ đạo rõ bỏ mặc định và quy tắc tên his-server; đây là đổi hợp đồng, không phải nới test cho qua — inferred — nếu sai: trái luật AGENTS.md "không sửa test", anh Hai cần xác nhận
  - Task 6: Ruling: [self] core/tests/config.rs:24 mong "" (đổi hợp đồng R6); config.rs:136 test regex MedViet chuyển sang khai báo his-server/HIS_SERVER_FEATURE_REGEX, giữ mọi giá trị assert; plugin/tests/hooks.rs:466 thêm "conventions":"his-server" vào ctxhub.json của test — đổi dữ liệu/assert theo spec R6, không nới — inferred — nếu sai: trái luật "không sửa test", anh Hai cần xác nhận
  - Task 6: Ruling: [self] lỗi enroll: ghi danh repo có ctxhub.json his-server mà không cờ --conventions lưu feature_regex "" nên tắt mã tính năng — sửa enroll_one resolve convention theo thứ tự cờ → ctxhub.json → repo.json → default, regex mặc định theo convention đã resolve — inferred (agent đọc code) — nếu không sửa: repo his-server ghi danh mới mất mã tính năng
  - Task 6: Ruling: [implementer] store/src/submit.rs DOC_CONFIG dùng queries::common::config() tạm thời để giữ mã tính năng cho tài liệu/ghi chú phía server tới Task 7 — inferred — Task 7 phải thay
  - Task 6: Ruling: [self] giao thức ghi danh phân biệt "không khai báo" (None, bỏ khoá) với "khai báo tắt" (Some("")): UPDATE với None giữ regex đã lưu, INSERT với None dùng default_feature_regex(convention); Some("") là tắt cho mọi convention kể cả his-server — R7 "giá trị đã lưu luôn thắng" là ràng buộc; câu R7 về repos.rs:205 ("" lưu là "") mâu thuẫn tiêu đề nên theo tiêu đề — inferred — nếu sai: client cũ luôn gửi chuỗi nên vẫn ghi đè như trước
  - Task 6: Ruling: [implementer] store RepoConfig.feature_regex giữ kiểu String; "khai báo hay không" đi qua Option tới hàm mới enroll_repo_declared (api.rs gọi); enroll_repo cũ là wrapper chỉ test dùng — inferred — wrapper coi "" là không khai báo, không có đường production đi qua
  - Task 7: Ruling: [self] sửa phần dựng dữ liệu của 19 test để repo test khai báo regex his-server (helper biến thể his-server hoặc khai báo khi ghi danh), không đổi giá trị assert nào — giữ ý định cũ của test dưới hợp đồng R7b — inferred — nếu sai: trái luật "không sửa test" (đây là sửa setup), anh Hai cần xác nhận
  - Task 7: Ruling: [implementer] recall dùng regex của mọi repo trong project (tìm toàn project) — inferred — có thể bắt mã của repo khác trong cùng project
  - Task 7: Ruling: [implementer] (None, None) = regex của mọi repo, không lọc theo người dùng (hub cá nhân) — inferred — hub nhiều người sẽ cần lọc quyền
  - Task 8: Ruling: [self] nghiệm thu trên bản copy DB (cổng 7792, binary nhánh, CTXHUB_CONFIG_DIR tạm), không cài binary vào ~/.local/bin, không khởi động lại server thật, không nộp/ghi danh lên hub thật — tác động ngoài worktree tới môi trường anh Hai đang dùng trước khi merge — inferred — nếu sai: chưa kiểm trên hub thật cho tới khi anh Hai cài bản mới
  - Task 8: Ruling: [self] R3 chỉ kiểm trên fixture mini-his (máy không có checkout his-server) — measured (không tìm thấy thư mục his-server) — nếu sai: his-server thật có thể lệch số liệu chưa được phát hiện
  - Task 8: Ruling: [implementer] thêm lý do no_feature_regex ở mode feature khi rỗng, có repo trong scope và không repo nào khai báo regex (has_repos dùng cùng điều kiện scope với feature_patterns) — inferred — có thể báo no_feature_regex cho câu tìm tên tự do không ra kết quả
  - Fix-review: Ruling: [self] F1 giữ conventions/exclude bắt buộc trên dây (hợp đồng docs/data-format.md:120, test data_format.rs); client resolve convention theo cờ → ctxhub.json → repo.json → giá trị hub đang lưu (/api/repo) → default; lookup lỗi khác "không biết repo" thì dừng ghi danh, không mặc định generic — giữ tương thích hub cũ, không đổi hợp đồng dữ liệu — inferred — nếu sai: thêm một request khi ghi danh
  - Fix-review: Ruling: [self] F4 (gate HisServer/entities theo convention) để anh Hai quyết: gate có thể mất route của repo C# MedViet loại generic (dhsc) — inferred
  - Fix-review: Ruling: [self] F5 ghi vào spec.md (giao thức ghi danh khai báo/không khai báo; số ngôn ngữ 16); progress.md đã cập nhật
- Minor hoãn:
  - Task 1: minor (deferred): bench/fast-search-real.ts không kiểm r.ok/msg.error, lỗi HTTP thành lỗi JSON.parse mù
  - Task 1: minor (deferred): --save/--compare thiếu giá trị bị bỏ qua im lặng; chỉ giữ seed của lần chạy cuối
  - Task 1: minor (deferred): fast_search_scale.rs static AtomicUsize cần chú thích "một test mỗi file"; m10 không in khi m30 fail
  - Task 2: minor (deferred): tên ranked_matches gây hiểu lầm (giờ sắp theo n.id)
  - Task 2: minor (deferred): chưa có test kết hợp FTS+trigram nhiều rsk (một rsk đủ FTS bỏ trigram, rsk khác thiếu)
  - Task 2: minor (deferred): DNode/helper thành #[doc(hidden)] pub vào API công khai của crate store
  - Task 2: minor (deferred): fast_search.rs 1013 → ~1127 dòng; có thể tách fast_search/candidates.rs
  - Task 2: minor (deferred): test cap 60 chỉ kiểm số lượng, không kiểm đúng 60 id nhỏ nhất; chưa có test đường từ ngắn bị safe_trigram_match bỏ
  - Task 3: minor (deferred): ENGINE_VERSION chỉ đổi theo version crate; cache parse cũ cùng version có thể còn symbol module chữ ký rỗng tới lần --full — cần tăng version khi phát hành hoặc ghi chú chạy --full
  - Task 3: minor (deferred): chữ ký giả `function <module>` của symbol module TS có thể gây hiểu lầm khi hiển thị
  - Task 3: minor (deferred): assert chữ ký trong symbols_any_lang.rs không nói symbol nào thiếu
  - Task 4: minor (deferred): unsigned_symbol_named bỏ phần owner của tên dạng Class.Method nên `Other.run` có thể báo index_without_signatures khi có `run` không chữ ký; chưa có test tên đầy đủ hay cô lập scope
  - Task 4: minor (deferred): hub_tool.rs:520 overview chỉ fallback sang tóm tắt tính năng khi reason == "symbol_not_found"; với index cũ và tên trùng mã tính năng sẽ không fallback
  - Task 4: minor (deferred): overview dùng OverviewEmpty riêng, không bao giờ trả index_without_signatures (R4 chỉ nêu symbol/impact)
  - Task 5: minor (deferred): chưa có test .ctxhub/repo.json "his-server" (không ctxhub.json) vẫn ra HisServer — đúng theo code, chưa pin
  - Task 5: minor (deferred): repo MedViet chưa khai báo giờ bỏ qua thêm dist/build/.next/coverage (default_exclude Generic); repo đã ghi danh giữ exclude đã lưu
  - Task 6: minor (deferred): enroll --all với một ctxhub.json hỏng: in lỗi từng repo, chạy tiếp, exit 1 — chưa có test
  - Task 6: minor (deferred): client cũ luôn gửi regex MedViet nên có thể ghi đè "" đặt bởi client mới — cần nâng client trước khi bảo repo đặt ""
  - Task 6: minor (deferred): plugin/src/repo.rs đổi nghĩa "" (trước: thay bằng MedViet; giờ: tắt), chưa có test to_config
  - Task 6: minor (deferred): index/src/submit.rs:66 luôn nối "Mã chức năng: " kể cả khi rỗng (có sẵn từ trước)
  - Task 6: minor (deferred): test feature_of_path_without_regex_is_empty gán "" thừa trên config generic
  - Task 6: minor (deferred): ngay sau ghi danh lại từ bản clone mới, cache plugin chưa có feature_regex nên trích mã tính năng cục bộ tắt tới khi cache làm mới từ /api/repo
  - Task 6: minor (deferred): declared_feature_regex coi repo.json (cache từ hub) là khai báo; gửi sang hub khác hoặc sau khi admin đổi regex sẽ đẩy giá trị cũ
  - Task 7: minor (deferred): impact gọi feature_patterns mỗi symbol không có feature (chưa cache theo repo trong một lời gọi)
  - Task 7: minor (deferred): chưa có test riêng cho regex theo phạm vi ở symbols.rs (feature theo đường dẫn), timeline, ghi chú không repo
  - Task 7: minor (deferred): feature_of còn pub; recall bỏ qua q.repo (dùng regex gộp project — đã chấp nhận)
  - Task 8: minor (deferred): no_feature_regex chưa kèm hint khai báo feature_regex; gọi find_project thừa một lần; chưa test project không có repo
  - Task 8: minor (deferred): report chỉ ghi số đếm test/clippy, không dán output

### 2026-12-01 — Hai + Claude (finish)
- Hai chọn push + PR. Suite trên HEAD trước khi push: cargo test 1720 pass / 0 fail, nhóm A 124 pass / 0 fail.
- PR opened: https://github.com/haringuyendev/context-hub/pull/2
- Còn chờ Hai: F4 (gate HisServer/entities theo convention), xác nhận các đổi assert/setup test (danh sách trong build log ở trên), lỗ setup trên clone chưa có cache.
- Rulings I made và minor hoãn: xem mục build log 2026-12-01 ở trên (sao từ ledger).
