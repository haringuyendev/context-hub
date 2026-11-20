---
change: 2026-11-18-hub-hop-nhat
title: Context Hub hợp nhất (trí nhớ, tiết kiệm token, index code trong một công cụ)
owner: Hai
stage: review
next: ai-native-sdlc:finish (Hai chọn merge / PR / giữ nhánh). Follow-up: dọn bảng usage; tool_log kích thước mọi nơi; Codex vẫn đọc lại file ở câu làm tiếp; Codex real câu làm tiếp điểm 0.
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-18 }
  spec: { by: Hai, at: 2026-11-18, amended: 2026-11-18 }
  plan: { by: Hai, at: 2026-11-18, method: subagent-driven, implementer_model: sonnet }
links: {}
---
## Log

### 2026-11-18 — Hai + Claude
- Hai nêu ý: gộp khả năng của context-mode và deja (và tham khảo cách index code của gitnexus) vào Context Hub, không chép mã mà đọc repo gốc, hiểu nghiệp vụ rồi làm bản tối ưu hơn; mang một công cụ sang máy khác là đủ.
- Phỏng vấn 6 câu, ghi `intent.md` (Status: draft) bằng lời của Hai; phần Claude suy ra được đánh dấu là giả định. Số liệu lấy từ benchmark ngày 17–18/11 (kết quả thô ở `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/`, git-ignored).
- Chưa có commit mã. Intent chưa được duyệt.
- Còn dở: Hai duyệt intent; 9 câu hỏi mở trong intent.
- Rủi ro: phạm vi rất lớn (ba mảng mới: diễn biến phiên, giảm token đầu ra tool, index code tổng quát); change `2026-11-16-agent-memory-hub` còn mở trên cùng nhánh.

### 2026-11-18 — Hai + Claude (intent được duyệt)
- Hai nhắn "Duyệt intent em nhé!". Trước đó Hai bổ sung: nghiên cứu bản deja đang cài (vshulcz/deja-vu, MIT); gitnexus đang dùng cho cá nhân; Context Hub hướng tới mã nguồn mở và có giấy phép riêng. Đã ghi vào intent.md.
- Ba giả định của Claude trong intent (đo bằng bộ câu hỏi benchmark; gitnexus cũng không cần cài nữa; mỗi mục mang nguồn) chưa được Hai trả lời riêng từng điều; vẫn ghi là giả định và mang sang spec.
- Bước tiếp: nghiên cứu ba công cụ (đọc để hiểu, không chép mã), rồi viết spec.
- Còn dở: spec; các câu hỏi mở trong intent.
- Rủi ro: phạm vi lớn, cần chia nhiều change; change 2026-11-16-agent-memory-hub còn mở trên cùng nhánh.

### 2026-11-18 — Hai + Claude (nghiên cứu ba công cụ, đang chạy)
- Đã tải bản sao nông của ba repo công khai vào thư mục tạm của phiên (ngoài repo, không vào git): `vshulcz/deja-vu` @ 621cef8 (MIT), `abhigyanpatwari/GitNexus` @ 85e7d84 (PolyForm Noncommercial), `mksglu/context-mode` @ 99c5f38 (Elastic-2.0); cả ba commit ngày 2026-11-17.
- Đã giao ba subagent đọc song song, mỗi repo một agent: chỉ đọc mã và tài liệu, không chạy gì từ repo, không chép mã vào báo cáo, không đọc thư mục cấu hình của Hai, không gửi gì ra ngoài. Báo cáo sẽ nằm ở `.ai-sdlc/sdd/2026-11-18-hub-hop-nhat/research/{deja-vu,context-mode,gitnexus}.md` (git-ignored). Chưa có kết quả.
- Không có commit mã.
- Còn dở: đọc ba báo cáo → đề xuất cách chia change và thứ tự → viết spec.
- Rủi ro: báo cáo của subagent là bản tóm tắt, cần đối chiếu lại với mã ở những điểm định dựa vào khi thiết kế.

### 2026-11-18 — Hai + Claude (ba báo cáo nghiên cứu đã về; kiểm một điểm trên máy)
- Ba báo cáo ở `.ai-sdlc/sdd/2026-11-18-hub-hop-nhat/research/`: `context-mode.md` (commit 99c5f38), `deja-vu.md` (621cef8), `gitnexus.md` (85e7d84). Chưa đối chiếu lại với mã, trừ điểm dưới đây.
- Điểm chính của từng báo cáo: context-mode: benchmark của chính tác giả cho thấy plugin không giảm chi phí phiên (+2% đến +34%); hook sau tool của nó thay mọi kết quả tool MCP trên 4.096 byte bằng một con trỏ. deja-vu: trí nhớ do agent tự viết gần như không được dùng (9 lần ghi so với 3.793 lần tự đưa vào); giá trị nằm ở sổ phiên tự ghi từ hook và gói chuyển giao không cần model. GitNexus: luồng chạy tính sẵn, cạnh có độ tin cậy, phân tích ảnh hưởng có trần; không có trích route ASP.NET, entity EF hay khái niệm tính năng nghiệp vụ.
- Đã kiểm trên máy Hai với bản context-mode đang cài (2.2.0): một lượt `claude -p` bật cả hub lẫn context-mode, gọi `hub_projects` một lần. Model nhận 422 byte (một con trỏ vào index của context-mode) thay cho 14.408 byte hub trả về, rồi phải gọi `ToolSearch` và `ctx_search` để lấy lại. Vậy trong cấu hình Claude Code thật của Hai (cả hai plugin cùng bật), mọi câu trả lời của hub trên khoảng 4 KB đều bị thay; benchmark "chỉ hub" không mô tả cấu hình đó.
- Cũng thấy: tool của hub và của context-mode ở dạng tải chậm trong Claude Code (model phải gọi `ToolSearch` trước), nên hướng dẫn ghi trong mô tả tool không tới được model cho tới khi nó tự tìm.
- Tư vấn của advisor đã nhận: sửa thước đo trước (đáp án mẫu, chạy ≥3 lần, chỉ số chi phí cho Codex, biến thể có cả context-mode và deja); chia thành các lát nhỏ, mỗi lát một spec và một con số phải đạt; lát đầu là làm gọn câu trả lời của hub và tra tính năng theo từ khóa.
- Không có commit mã.
- Còn dở: Hai chọn thứ tự các lát; viết spec cho lát đầu.
- Rủi ro: mã mới cần nhánh và worktree riêng, vì hook Codex và plugin Claude Code đang chạy trực tiếp từ worktree này; hai commit 1b52932 và 03b0395 chưa qua review range.

### 2026-11-18 — Hai + Claude (lộ trình được đồng ý; spec nháp cho lát 0 và 1)
- Hai nhắn "oke em ơi!" cho đề xuất: sáu lát, mỗi lát một change, bắt đầu từ lát 0 (thước đo) và lát 1 (hub trả lời gọn), thước đo là bộ câu hỏi benchmark.
- Đo nền trên hub thật (chỉ đọc): `hub_projects` 14.795 byte; `hub_feature M02F00720` 178.197 byte; `hub_features` không lọc 28.252 byte, với từ khóa "kê đơn"/"Prescription"/"login" thì rỗng (cột `name` của `features` là null); mỗi kết quả `hub_search` mang `source` khoảng 250 byte.
- Đã viết `spec.md` (Status: draft): R1–R7 cho bộ chạy benchmark, R8–R18 cho hub trả lời gọn (trần 4.096 byte mỗi câu trả lời kèm lời gọi tiếp, `hub_projects` gọn, tra tính năng theo từ khóa và tên gọi, `hub_feature` tóm tắt trước, tham chiếu nguồn dạng chuỗi, giảm 30% khai báo tool, đích đo trên câu "API kê đơn"). Các quyết định của Claude được ghi rõ trong spec; sáu điểm cần Hai quyết nằm ở Flagged concerns.
- Đã giao builder check cho một subagent đọc spec; chưa có kết quả. Spec chưa đưa Hai duyệt.
- Không có commit mã.
- Còn dở: nhận kết quả builder check → sửa spec → đưa Hai duyệt.
- Rủi ro: đổi hình dạng câu trả lời sẽ làm một số test hiện có đỏ, cần Hai cho phép đổi từng khẳng định.

### 2026-11-18 — Hai + Claude (builder check xong; spec chờ Hai duyệt)
- Builder check trả 5 câu hỏi. Đã tự trả lời ba câu và ghi vào spec: `ref` mã hóa đủ mọi loại nguồn, kèm `at` cho người đọc (R13); tiêu đề của mọi mục tri thức active có `refs.features` thành văn bản tìm kiếm của tính năng, quyền ghi giữ như cũ (R11); `M02F00720` có 17 endpoint khoảng 800 byte (đo trên hub thật), tính năng nhiều nhất có 44, nên đích là một lần gọi, và tính năng có trên nhiều nhánh chỉ lấy một nhánh (R12).
- Hai câu là của Hai: cho phép trước việc đổi các khẳng định test mâu thuẫn trực tiếp với R9, R12, R13; cho phép chạy lượt đo thật theo R18 bằng tài khoản của Hai và chốt số câu, số lần.
- Spec vẫn là bản nháp. Không có commit mã.
- Còn dở: Hai trả lời hai câu trên và duyệt spec → `ai-native-sdlc:plan`.
- Rủi ro: như mục trước.

### 2026-11-18 — Hai + Claude (spec được duyệt)
- Claude hỏi ba điều trong một tin: cho phép trước việc đổi các khẳng định test mâu thuẫn với R9, R12, R13; cho phép chạy lượt đo thật bằng tài khoản của Hai; có duyệt spec không. Hai trả lời: "theo em đề xuất!". Claude hiểu đó là đồng ý cả ba và sẽ nói rõ cách hiểu này với Hai; plan vẫn cần Hai duyệt riêng trước khi có dòng mã nào.
- Đã ghi vào spec.md (Status: accepted) và progress.md (approvals.spec, stage: plan).
- Còn dở: viết plan.md.
- Rủi ro: nếu Hai chỉ định trả lời hai câu đầu, việc duyệt spec cần xác nhận lại.

### 2026-11-18 — Hai + Claude (plan nháp)
- Một subagent chỉ đọc đã lập bản đồ mã (13 tool, lớp truy vấn, schema, helper văn bản, các khẳng định test sẽ đỏ, các nơi dùng hình dạng cũ). Quyết định rút ra: gọn và phân trang ở lớp tool, giữ nguyên các hàm truy vấn mà REST và hook dùng chung; nhờ đó danh sách khẳng định phải đổi chỉ còn: `tests/server-http.test.ts` 261–263 (R12), `tests/server-knowledge.test.ts` 671, 673, 683–684, 693, 696 và `tests/data-format.test.ts` 439 (R13); R9 không phải đổi khẳng định nào.
- Đo: `tools/list` hiện 15.722 byte (đích R16: ≤ 11.005).
- Đã viết `plan.md`: 18 task (1–4 bộ đo; 5–17 hub trả lời gọn; 18 đo thật do controller chạy). Hai quyết định của Claude ghi trong plan: danh sách nhánh lấy bằng `hub_projects` kèm `repo`; endpoint trong bản tóm tắt `hub_feature` không mang `ref` (44 endpoint kèm ref vượt trần).
- Không có commit mã. Plan chưa được duyệt.
- Còn dở: Hai duyệt plan và chọn cách thực thi.
- Rủi ro: như mục Risks của plan.

### 2026-11-18 — Hai + Claude (mở rộng phạm vi)
- Hai chốt mở rộng change thành lát 0–4 ("là từ lát 0 - lát 4 á em ơi") và bỏ qua phỏng vấn ("bỏ qua").
- Đã sửa `spec.md`: thêm R19–R27 (lát 3 index đồ thị), R28–R35 (lát 2 sổ phiên, gói chuyển giao), R36–R40 (lát 4 dẫn agent tới hub), thêm phần Design, Flagged concerns, Answers, Out of scope. Toàn bộ lát 2–4 là quyết định của Claude theo ba báo cáo nghiên cứu. Thứ tự làm: 0 → 1 → 3 → 2 → 4.
- Stage lùi về `spec` vì spec đổi; `plan.md` 18 task hiện tại chỉ phủ lát 0–1, phải viết lại sau khi spec được duyệt.
- Chưa commit. Builder check đang chạy.
- Rủi ro: phạm vi lớn (ước 60–80 task); thêm gói `tree-sitter-typescript`; sổ phiên là dữ liệu nhạy cảm; R40 có thể không đạt.
- Builder check xong: 14 câu; Claude tự quyết 12 câu, ghi vào spec (mục "Trả lời câu hỏi của builder check"), sửa R29 (quyền đọc sổ phiên theo vai), R37 (hook sau tool). Còn 2 câu của Hai cộng 2 điểm flagged. Commit d58c1d3 (bản nháp spec).
- Hai duyệt spec sửa đổi lát 0–4 ("Đồng ý em nhé!"): cho đổi các khẳng định test về số tool (13 → 14) và kích thước `tools/list` mâu thuẫn trực tiếp với R36; cho thêm gói `tree-sitter-typescript`; sổ phiên giữ 365 ngày; plan chia theo lát, review sau mỗi lát. Stage → plan.
- Hai duyệt spec (commit 2a9134e). Đã viết lại `plan.md` cho lát 0–4: 43 task (1–17 giữ nguyên; 18, 28, 35, 42 là điểm dừng có review; 19–27 lát 3; 29–34 lát 2; 36–41 lát 4; 43 đo cuối R40). Commit 7dcc73b (bản nháp plan). Chưa có mã.
- Còn dở: Hai duyệt plan và chọn cách thực thi (Claude khuyên Subagent-driven).
- Rủi ro: như mục Risks của plan (WASM tree-sitter-typescript, R40, plan lớn).
- Worktree: nhánh `change/hub-hop-nhat` tại `.claude/worktrees/hub-hop-nhat`, tách từ `change/agent-memory-hub` ở aa7a8f3. Baseline: 666 pass, 5 skip, 0 fail (671 test, 48 file); `bunx tsc --noEmit` sạch. Hai chọn Subagent-driven, implementer là Sonnet, Claude verify.

### 2026-11-18 — Hai + Claude (build, phiên 1)
- Subagent-driven, implementer Sonnet. Xong Task 1–5 (lát 0 bộ đo; Task 5 hàm trần/phân trang `src/reply.ts`), mỗi task có review; Task 2 qua 2 vòng sửa (hook chặn git fail-closed), Task 3 qua 1 vòng (CODEX_HOME riêng mỗi cấu hình, dấu `[bench-guard]`). Commits df49272..31e9ea4 (+ tick commits). Full suite sau Task 4: 711 pass / 0 fail, tsc sạch.
- Đang chạy: Task 6. Minor hoãn và Ruling ghi trong ledger.
- Rủi ro: test plugin-latency đôi khi đỏ khi chạy chung cả bộ (máy tải), chạy riêng pass; Task 18 đụng hub thật của Hai, sẽ hỏi trước.
- Cập nhật: Task 6–9 xong và qua review (hub_projects gọn; tách từ + bảng tìm kiếm tính năng; tên gọi từ mục tri thức; hub_features tra từ khóa có phân trang). Commits đến 4281954; plan đã tick Task 1–9. Task 10 đang chạy. Flake thêm: plugin-hooks "rebuilds when the index is older than HEAD" (đỏ khi chạy chung, pass khi chạy riêng).
- Cập nhật: Task 10 xong (ref ngắn, hub_get theo ref; f67d709). Task 11 đang chạy. Ruling: thêm `tests/server-http.test.ts:272` vào danh sách khẳng định được phép đổi (mâu thuẫn trực tiếp R13 do trang hóa hub_search), commit ece4438 — Hai có thể bác, sửa lại một dòng.

### 2026-11-19 — Hai + Claude (build, tiếp)
- Task 11 (hub_search gọn, 28d17f6) và Task 12 (hub_feature tóm tắt trước, c736c76) xong, qua review; plan tick tới Task 12. Full suite sau Task 12: 789 pass / 0 fail. Task 13 đang chạy.
- Task 13 (d0f2e02) và Task 14 (7ebfa4f) xong, qua review; plan tick tới Task 14. Full suite sau Task 14: 800 pass / 0 fail. Task 15: Ruling — khoảng dòng của hub_get nằm ở trường `range` riêng thay vì trong `meta` (test data-format:456 ghim khóa meta, không có phép đổi).
- Task 15 (bcc4c78, khoảng dòng ở `range`) xong, qua review. Task 16 (139e1b6): tools/list 13 tool cũ còn 10.983 byte (≤ 11.005); review yêu cầu sửa mô tả hub_feature/hub_symbol còn sót chữ cũ — đang ở vòng sửa 1.
- Lát 0–1 xong: Task 16 (74f20e8, tools/list 10.785 byte), Task 17 (0f4b7ad, kiểm chéo trần + chặn vòng lặp). Điểm dừng Task 18: full suite 830 pass / 0 fail; review lát (review.md "Lát 0–1") tìm I1 vượt trần ở hub_feature → sửa db00271, re-review ADDRESSED, sẵn sàng lát 3. Đo mốc (Step 1–4) chờ Hai.
- Lát 3 bắt đầu: Task 19 (a4641f0) parser TypeScript, tree-sitter-typescript 0.23.2; Ruling — không cho sửa hai test cũ đếm file mini-web, fixture TS chuyển sang tests/fixtures/mini-ts (đang sửa).
- Lát 3: Task 19 (b643ef8, fixture TS ở tests/fixtures/mini-ts), Task 20 (0cbbfb2, giải lời gọi theo bậc; 2 vòng sửa: base/super, chỉ mục một lần, kiểu trùng tên khác namespace), Task 21 (9686f93, điểm vào/DI/entity; 1 vòng sửa: bỏ route Express không rõ mount, Next đúng tên file, uses_entity độ tin thấp) xong, qua review. Full suite: 890 pass / 0 fail. Task 22 đang chạy.
- Task 22 (1edadf2, luồng): chuỗi thật trên mini-his đứt ở MediatR (`_mediator.Send(new …)` không nối tới handler). Ruling: thêm bộ giải quy ước MediatR `engine/graph/mediatr.ts` (vòng sửa 1, đang chạy). Rủi ro: nếu his-server có kiểu gửi lệnh khác thì luồng vẫn đứt — kiểm ở Task 28.
- Phiên khởi động lại giữa Task 22 vòng sửa 1; phần sửa dở (engine/graph/mediatr.ts, engine/csharp.ts, test flows) chưa commit, đã giao implementer mới làm tiếp. Rủi ro giữ nguyên: his-server gửi lệnh kiểu khác thì luồng vẫn đứt, kiểm ở Task 28.
- Task 22 vòng sửa 1 xong (28215ee, cạnh MediatR; 906 pass / 0 fail). Review: 2 lỗi Important (bước có entity giữa chuỗi không thành luồng data; cắt nhánh theo chữ cái bỏ mất nhánh data) → vòng sửa 2 đang chạy. Ruling: Task 24 phải gắn mediatrEdges vào bộ ráp đồ thị.
- Task 22 xong (533bad5; vòng 2: luồng data giữa chuỗi, ưu tiên nhánh data khi cắt). Task 23 xong (9aa4c1d; hợp đồng HTTP chỉ từ URL dạng đường dẫn, bỏ comment/method không rõ). Task 24 xong (99bcc3f; đồ thị trong index, index lại theo phần, MediatR gắn vào bộ ráp, đồ thị qua bộ che secret, đổi cấu hình làm tính lại). Đã tick plan tới Task 24. Task 25 đang chạy. Rủi ro: cỡ index tăng do đồ thị chưa đo trên his-server (Task 28).
- Task 25 xong (94d2135; bảng g_* và liên kết repo theo hợp đồng HTTP, review sạch). Task 26 (53342c7, findFlows) review: 1 Important R20 (bước entity đoán theo tên trình bày như bước thật) → vòng sửa 1 đang chạy. Đã tick plan tới Task 25.
- Điểm dừng lát 3 (Task 28), số đo trên bản clone dùng một lần của his-server (commit 3fff67109, 937 file): index `--full` 12,3 s (R27 < 120 s, đạt); sửa 1 file + commit tạm, chạy lại 4,6 s (R27 < 15 s, đạt). index.json.gz 1,9 MB (24 MB khi giải nén, đồ thị chiếm 10,9 MB; trần submit 50 MB). Đồ thị: 14.673 symbol, 12.341 cạnh (calls high 6.797), 609 route, 197 entity, 3.468 luồng (data 1.089, http 26), 5.905 lời gọi chưa giải. Full suite 961 pass / 0 fail, tsc sạch.
- Dữ liệu cũ (bản sao hub.sqlite thật, mã mới, cổng tạm 7791): hub_projects, hub_features, hub_feature, hub_impact trả lời không lỗi, dưới 4.096 byte. Thiếu: câu trả lời cũ không có chữ "chưa có đồ thị" và không có staleness → chuyển vào review lát 3.
- Lát 3 xong: S3-I1 sửa ở 6aea5dd (hub_impact không đồ thị báo "chưa có đồ thị", epistemic cận dưới, staleness). Sang lát 2.
- Task 29 xong (e820954; bản ghi phiên, khóa journal, trần 300 bản ghi); matcher chưa gắn vì 4 khẳng định cũ ghim matcher, đã hỏi Hai. Task 30 (e7606ba..0ab475c): gửi lô, bộ che riêng cho sổ phiên (sk-/ghp_/JWT/URL/AWS/Azure/Slack/mysql -p/khóa riêng/văn xuôi), xóa theo giờ server, epoch journal; vòng sửa 3 đang chạy (bộ che chậm bình phương trên văn bản dài). Rủi ro: R28 chỉ đạt một phần nếu matcher không được đổi.
- Task 30 vòng 3 (5e393f2) chưa đóng: luật connection_string của engine bậc ba trên 16k ký tự, lọt đuôi secret ở mép cửa sổ → vòng 4 giao implementer Opus mới.
- Task 30 xong (7aa315a, 4 vòng sửa: bộ che riêng cho sổ phiên, giới hạn đầu vào, luật tuyến tính, không lấy đuôi cửa sổ). Task 31 xong (143cd77, gói chuyển giao). Task 32 xong (60ecb96, gói vào phiên mới và sau nén). Task 33 (67842b3, đề xuất phủ định, trạng thái rejected; migration bảng knowledge đã thử trên bản sao DB thật) đang vòng sửa 1: CLI candidate crash, người duyệt chưa rõ, chưa giới hạn theo project. Đã tick plan tới Task 32.
- Task 33 xong (bfd42a5). Task 34 chặn: khung <hub-data> và nhãn nguồn làm đỏ khẳng định cũ, đã hỏi Hai. Đổi thứ tự: Task 36 xong (5fa7a61, tool hub), Task 40 xong (d06d647, phiên giả cho bộ đo), Task 39 (538374d) đang vòng sửa 1 (saved_ratio thổi phồng khi lật trang, reuse không có id phiên). Đã tick 33, 36, 40.
- Task 39 xong (99ce47e; INSTRUCTIONS < 1 KB, bảng usage, gói cài trỏ về hub). Mọi task còn lại (34, 35, 37, 38, 41, 42, 43) chờ Hai.
- Hai cho đổi khẳng định matcher và khung/nhãn (ee8c49b). Task 39 xong (99ce47e). Nối matcher Task 29: e0f4282, 5ab125d, a2704e5; còn mất bản ghi hiếm khi gộp (test chịu tải ~1/15) → vòng 3 đổi thiết kế mỗi lô một file, đang chạy.
- Nối matcher vòng 3 (3fe0222): mỗi lô bản ghi một file, chịu tải 25/25 không mất. Vòng 4 (Opus) đang chạy: trần 500 file chờ mỗi phiên, đếm bản ghi bị bỏ.
- Nối matcher Task 29 xong sau 4 vòng (8e67c6f; trần 500 file chờ, đếm bản ghi bỏ). Task 34 đang chạy với phép đổi khẳng định của Hai.
- Task 34: khung <hub-data>, nhãn nguồn, cổng liên quan, không lặp đã viết (chưa commit); 2 khẳng định cùng loại ngoài danh sách (plugin-multi-repo.test.ts:314, plugin-repo.test.ts:538) em quyết cho đổi, báo Hai. Rủi ro: cổng liên quan nới cho từ có chữ số.
- Task 34 commit 45e8467 (1091 pass). Review: nhãn nguồn giả qua được, số năm gây gợi ý tràn → vòng sửa 1 đang chạy.
- Task 34 vòng 1 (eb82bfc, 1096 pass): nhãn thật mọi dòng, số thuần không gợi ý. Vòng 2 đang chạy: dòng tiếp nối trong đuôi gói chuyển giao giả được [người] → sửa ở renderHandoff.
- Lát 2 xong: Task 34 (f700611), Task 35 test độ trễ (312ef32), review lát 2 sửa S2-I1 (bd729df). 1106 pass / 0 fail.
- Task 37 xong (dcbb1e9, gợi ý cạnh lệnh tìm). Task 38 xong sau 3 vòng (b466665): dòng quyết định/tránh ở lần chạm file đầu, lệnh sửa lỗi từ phiên trước khi lệnh fail, lọc lệnh phá hoại kể cả sau sudo/docker exec.
- Task 41 xong (041ec16). Review lát 4: 2 Critical, 4 Important → sửa C2/I2/I3/I4 (1193b18). Hai quyết: bỏ mode note, hub chỉ đọc; tool_log chỉ ghi kích thước (đổi khẳng định server-log-scrub.test.ts:63,75). Đang chạy test toàn bộ trước khi commit.
- Quyết định của Hai đã commit (b57786c: hub chỉ đọc, bỏ mode note; tool_log chỉ ghi kích thước). Vòng sửa cuối lát 4 đang chạy: danh sách lệnh gợi ý sửa lỗi chỉ còn build/test/setup.
- bc35619: gợi ý sửa lỗi chỉ còn build/test/setup cho npm/bun run (1151 pass). Đang thu hẹp nốt danh sách make (bỏ clean/migrate/run/start/dev).
- Lát 4 xong (Task 42): sửa review lát 4 tới 1fb9f9e; full suite 1151/0.
- Review cuối toàn nhánh (Opus): merge sau khi sửa; F1 Important (bộ đo nhiễm phiên, ghi vào hub thật), 3 Nit. review.md đã ghi.

### 2026-11-20 — Hai + Claude
- Review cuối toàn nhánh (Opus): merge sau khi sửa. F1 (bộ đo nhiễm phiên, ghi vào hub thật) sửa ở 2c77f2e bằng CTXHUB_SESSION_LOG=0 cho câu không seed; F2 bộ chặn từ chối rg --pre và redirect; F4 README. F3 (dọn bảng usage) để change sau. Re-review sạch. Full suite 1159 pass / 0 fail.
- Còn lại: Task 18 và 43 trên máy Hai. Rủi ro: chưa đo index/độ trễ trên máy Hai với tài khoản thật.
- 2026-11-20: Task 18 đo mốc đang chạy trên hub hiện tại (mã agent-memory-hub, theo lựa chọn của Hai), 5 câu × 3 cấu hình × 3 lần × 2 agent; kết quả ở ~/.ctxhub/bench/2026-11-20/baseline. Trước đó sửa bộ đo: --strict-mcp-config làm Claude mất tool của plugin hub (4d771d6, fae91aa).

#### Mốc đo Task 18 (2026-11-20, hub mã agent-memory-hub, bộ đo 4d771d6+fae91aa, 90/90 lượt ok, kết quả ~/.ctxhub/bench/2026-11-20/baseline)
- Codex hub, câu "API kê đơn": điểm 0 (0–0) vì Codex trả lời tóm tắt "17 endpoint" bằng lời mà không liệt kê tên (bộ chấm cần tên endpoint); số lần gọi hub 7, 7, 8 (trung vị 7); chi phí 52k token so với 27k khi không hub (Codex không hub đạt 0,53).
- Claude hub, câu API: điểm 1; gọi hub 4, 4, 6; $0,36 so với $0,14 không hub. Claude hub gọi hub ở câu api/anh-huong/dang-do, gần như không ở lich-su.
- Claude cấu hình thật (hub + context-mode): câu API gọi hub 0 lần; dấu vết con trỏ context-mode trong lượt chạy 0–32 lần (chưa tách được bao nhiêu là câu trả lời của hub; R18 "phải là 0" coi như chưa đạt/chưa chứng minh).
- Tổng chi phí 5 câu (trung vị, Claude): none ≈ $0,66, hub ≈ $1,13, real ≈ $0,77.
- Task 18 xong (mốc). Hub thật đã chuyển sang mã nhánh này (sao lưu ở ~/.ctxhub/backup-2026-11-20-pre-hub-hop-nhat, khôi phục bằng cách chép lại data, config.json, codex-config.toml). Index lại his-server, auth-server, dhs-studio; cài gói Codex mới. Đo cuối Task 43 đang chạy.

#### Đo cuối Task 43 (2026-11-20, hub mã hub-hop-nhat, index lại his-server/auth-server/dhs-studio, 90/90 + 18/18 lượt ok, kết quả ~/.ctxhub/bench/2026-11-20/final và final-cont)
Đối chiếu R40:
- Claude chỉ bật hub gọi hub ở mọi câu về code: trung vị số lần gọi api 4, anh-huong 6, dang-do 3, lich-su 5 (mốc: lich-su 0) → ĐẠT. Điểm câu api 1 = không hub 1 → ĐẠT (các câu khác chưa chấm).
- Codex chỉ bật hub rẻ hơn không hub ở ít nhất 3/5 câu (token trung vị): anh-huong 26k < 40k, lich-su 19k < 21k, ngoai-le 10k < 15k; api 35,2k ≈ 35,1k (hơn 0,3%), dang-do 23,5k > 20,4k → 3/5, ĐẠT sát ngưỡng.
- Câu "làm tiếp" (phiên giả dựng từ commit thật 3fff67109): Claude hub điểm 1 (1–1), 6 vòng, đọc 1–2 lần (không hub: 0,67, 13 vòng); Codex hub điểm 1 (0,67–1) nhưng 2/3 lượt vẫn chạy 8 lệnh shell → Claude ĐẠT, Codex đúng nhưng chưa hẳn "không đọc lại file".
So với mốc (Task 18): Codex hub câu api điểm 0 → 0,88; Claude hub câu api $0,36 → $0,15; tổng 5 câu Claude hub $1,13 → $0,77 (không hub $0,59). Codex cấu hình thật câu "làm tiếp" điểm 0 (deja/gitnexus kéo Codex sang hướng khác) — ghi nhận, chưa phân tích sâu.
