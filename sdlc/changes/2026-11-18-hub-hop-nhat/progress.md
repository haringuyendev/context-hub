---
change: 2026-11-18-hub-hop-nhat
title: Context Hub hợp nhất (trí nhớ, tiết kiệm token, index code trong một công cụ)
owner: Hai
stage: done
next: không còn (merge vào master 18ebc4f). Follow-up: dọn bảng usage; tool_log kích thước mọi nơi; Codex còn đọc lại file ở câu làm tiếp; Codex real câu làm tiếp điểm 0.
blocked_by:
test_lock: false
approvals:
  review: { by: Hai, at: 2026-11-20 }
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

### 2026-11-20 — Hai + Claude (finish)
- Merge vào master tại 18ebc4f (local, Hai chọn). Suite trên master sau merge: 1166 pass / 0 fail, tsc sạch. Xung đột duy nhất: progress.md của agent-memory-hub (master ghi dropped trước khi có code) → lấy bản nhánh, thêm ghi chú.
- Rulings I made và minor đã hoãn (nguyên văn từ ledger):
  - | 6 ↔ 36, 17 | test tên tool | Ruling: test ở Task 6/17 viết dạng "13 tool cũ có mặt" — Task 36 thêm `hub` không làm đỏ — nếu sai: phải đổi thêm khẳng định, đã có phép R36 |
  - | 16 ↔ 39 | `INSTRUCTIONS` 11 dòng ghim vs < 1.024 byte | Ruling: Task 39 giữ 11 dòng và các cụm ghim trong 1.024 byte; không vừa thì dừng báo — cost: Task 39 có thể bị chặn |
  - | 29 ↔ 30 | `SessionRecord`, `seq` | Task 29 sinh `SessionRecord`; `seq` gán khi đưa vào hàng đợi (Task 30) — Ruling: `appendRecords` của Task 29 chưa gán `seq`; Task 30 gán — cost: nhỏ |
  - Task 1: minor (deferred): summarize([]) returns NaN/undefined; renderTable with empty runs prints NaN
  - Task 1: minor (deferred): costCell mixes usd/tokens units in one row silently
  - Task 1: minor (deferred): table test doesn't assert "median (min-max)" cell format
  - Task 1: minor (deferred): empty-string expected item always counts as found
  - Task 1: minor (deferred): broken runs still counted in medians (spec silent)
  - Task 2: Ruling: global constraint "hook không chặn" applies to the plugin hooks, not bench/guard-git.ts (R3 requires blocking) — spec R3 binds — cost if wrong: none, guard is bench-only
  - Task 2: Ruling: malformed stdin → print deny decision (fail closed) — guard exists to block writes — cost: a broken payload blocks one bench command, run marked broken
  - Task 2: Ruling: accept that a Bash segment mentioning the word git anywhere (e.g. grep git file, git -C "$(pwd)" log) is denied — fail-closed is R3's priority; agents search with the Grep tool — cost: a bench run could be refused a harmless grep (not marked broken, only read-only git denials are)
  - Task 2: minor (deferred): JSON git-branch flag edge cases; redirects `git log > f` allowed (not git state)
  - Task 3: Ruling: Codex isolation by a per-config CODEX_HOME (temp dir: symlink user's auth.json, config.toml holding only the chosen [mcp_servers.*] sections copied from the user's config, no hooks) set through env — R2 binds both agents — cost: if Codex needs other files from its home, a run fails visibly (not silently)
  - Task 3: Ruling: guard deny reason carries a fixed marker "[bench-guard]" and the parser counts a git denial only by that marker — R3 broken-run detection must not depend on guessed wording — cost: denials by other mechanisms (Claude's own permission prompt) not counted; allow-list already avoids those
  - Task 3: minor (deferred): TOML header regex ignores [[x]] array tables / multi-line strings in prepareCodexHome
  - Task 3: minor (deferred): `rg --pre <cmd>` in Bash allow-list can run a program (same class as find)
  - Task 3: minor (deferred): wallSeconds always 0 for Codex; runner must fill it
  - Task 4: minor (deferred): question.key unvalidated in raw file name (path chars)
  - Task 4: minor (deferred): a throwing spawn aborts the whole matrix; stderr discarded
  - Task 4: minor (deferred): "outside the repository" test assertion is vacuous; no --model CLI flag
  - Task 5: Ruling: cursor HMAC key is per process; after a hub restart old cursors get 422 invalid_field:cursor — agent re-asks from page 1 — cost: one extra call after restart
  - Task 5: minor (deferred): shrink can't get under cap when size is non-string; pageObject never shrinks base fields (later tasks assert cap per tool)
  - Task 5: minor (deferred): a lone item of ~3.8–4.0 KB is cut although it fits alone (room reserves envelope)
  - Task 5: minor (deferred): missing tests — cursor past end, pageObject oversized branch, page across list boundary
  - Task 5: minor (deferred): HMAC compare not timingSafeEqual; cursor not bound to args
  - Task 6: minor (deferred): no test of hub_projects cursor paging / bad cursor
  - Task 6: minor (deferred): hub_projects with repo merges same-named repos across projects, rows carry no project
  - Task 6: minor (deferred): README.md:158 and plugin/skills/ask/SKILL.md:21 stale about hub_projects — Task 16 owns these docs (pass to Task 16)
  - Task 7: minor (deferred): ftsTerms/searchFeatureCodes uncapped (50k-word query ~2.1 s); cap terms (e.g. 32) — pass to Task 9 caller
  - Task 7: minor (deferred): tableLinks O(project) on every rebuild incl. one-doc upload — watch at Task 17
  - Task 7: minor (deferred): tests missing — partial backfill, re-index drops vanished feature row; no TDD red captured
  - Task 8: Ruling: stale feature_search rows after deleting a code-index submission are neutralised in Task 9 — listFeatures keeps only codes present in the current features — cost: stale rows linger in the table (harmless, rebuilt on next ingest)
  - Task 8: minor (deferred): duplicate-case refs.features emit a title twice in featureNames; two knowledge queries could be one
  - Task 9: minor (deferred): featureNames queried per feature before paging; raw SQL project id instead of findProject; 32-word cap counts whitespace words not FTS terms
  - Task 10: minor (deferred): hub_get by ref tested only for knowledge kind; atOf prints repo@:file:0 without commit; 422 test asserts "ref" not invalid_field:ref; ref! assertion
  - Task 11: Ruling: tests/server-http.test.ts:272 (hub_search length on mini-his) contradicts R13 paging directly → inside Hai's permission class (assertions contradicting R9/R12/R13, each listed); added to plan's list and permitted — cost if wrong: Hai may want to re-approve; the change is one line, reversible
  - Task 11: Ruling: data-format.test.ts:424 setup (not an assertion) may follow more.args to collect all pages — keeps line 439's assertion meaning — cost: none
  - Task 11: minor (deferred): server-knowledge:673 no longer checks the hit's repo; at-format test covers feature hits only
  - Task 12: minor (deferred): hub_feature cursor not bound to section (summary vs section cursors interchangeable); featureSection reruns getFeature; loose casts; hub_get round-trip untested for non-doc sections
  - Task 13: minor (deferred): paged notes/callees and feature-on-every-page untested; _skeleton unused + any cast; hub_impact description one long line (+~240 chars on two descriptions — Task 16 must absorb for R16)
  - Task 14: minor (deferred): oversized single item truncation tested only for hub_state; small-state test lacks a knowledge entry
  - Task 15: Ruling: range keys go in a top-level `range: {from_line,to_line,total_lines}` on the hub_get reply, not in `meta` — data-format.test.ts:456 pins meta keys and no permission covers R14 test edits; spec R14 only says 'by line range' — cost: plan's wording 'meta thêm from_line…' not followed literally; docs/data-format.md must describe range
  - Task 15: Ruling: theoretical infinite loop at src/queries/source.ts:137 (room<0 with empty text) — one-line guard + test folded into Task 17's dispatch — reviewer rated Minor but a hang would be severe — cost: none
  - Task 15: minor (deferred): truncated also set when knowledge parts shrunk, doc says line cut only; cut-line remainder dropped silently; import order
  - Task 16: Ruling: restore hub_get source to sourceSchema.optional() once the description cleanup freed bytes — schema-driven clients keep the object shape — cost: none (10,785 ≤ 11,005)
  - Task 16: minor (deferred): handler safeParse duplicates SDK schema check; project/cursor/branch param hints dropped (INSTRUCTIONS covers cursor/branch only); empty-answer test was never red
  - Task 17: Ruling: tool log keeps lookup keys (cursor, ref, source, query) as sent and turns payload args into {bytes} — matches existing loggedArgs design; "không ghi nội dung" means no payload/reply text — cost: a ref string in the log reveals a file path (already true for source objects before this change)
  - Task 17: minor (deferred): tool-log test title misleading (rename); hub_get meta/more.args never cut → path ≥ ~2 KB exceeds 4096 (known limit); shared large() hub + DELETE tool_log relies on sequential tests
  - Task 18: Ruling: fix I1 + M1 in one fix dispatch before slice 3 (slice 3 reuses pageObject/featureSummary) — cost: one extra dispatch
  - Task 18: Ruling: M4 handled at measurement time — bench runs with a ba-role hub token if ba cannot write knowledge, else noted in results — cost: none to code
  - Task 18: Ruling: hub_features keeps accepting long queries (existing test server-features-tool:168 needs a 45 KB query) and cuts only the echoed query in more.args to 500 chars; hub_search rejects >500 with 422 — cost: hub_features/hub_search behave differently on long queries
  - Task 19: Ruling: existing-test edits in tests/engine-generic.test.ts and tests/server-memory-ingest.test.ts are not permitted (no R-permission covers them) — revert them and move the new TS graph fixture to a new folder tests/fixtures/mini-ts/ so the old mini-web stays as it was; later tasks' 'mini-web' means mini-ts — cost: plan text says mini-web; settled.md records the rename
  - Task 19: Ruling: Task 20 extends the TS parser to (a) emit a synthetic symbol `<file>#<module>` (kind function) holding module-level calls, and one synthetic symbol per inline route handler arrow (`<file>#<module>.<verb> <path>:<line>`), so Express handler calls enter the graph; (b) record re-exports (`export … from`, `export * from`) as TsImport entries — reviewer: Express flow route→service→entity otherwise never forms — cost: Task 20 grows a little
  - Task 19: minor (deferred): class fields not symbols (TypeORM @Entity fields read from source in Task 21); interface members / abstract signatures not symbols
  - Task 20: Ruling: parseCSharp receivers opt-in `{ receivers: true }` accepted (keeps engine-csharp.test.ts:44-49,62 objects unchanged) — cost: every graph path must pass it
  - Task 20: Ruling: Task 24 (graph build) owns: passing {receivers:true} through engine/cache.ts with the option in the cache key + cache-format version bump; producing `usings` (Map<file, namespace[]>) and `supertypes` (Map<type symbol id, base names[]>) from C#/TS base lists; GSymbol.module = C# namespace / TS folder — reviewer listed these as unsupplied — cost: Task 24 grows; Task 21 may need supertypes earlier for DI — it may build them locally from parse results
  - Task 20: Ruling: C# a?.Foo() calls now recorded in the default (non-receivers) output too — they were silently missing before; old calls table gains edges, existing tests green — cost: index content of existing repos changes on next re-index (more calls)
  - Task 20: Ruling: typeFor qualified match lacks a dot boundary (`Ns.IRepo` matches `OtherNs.IRepo`) — one-line fix + test folded into Task 21's dispatch — cost: none
  - Task 20: minor (deferred): typeFor not cached per call; route-handler symbol ids include line numbers (churn); C# primary-ctor/lambda params untyped
  - Task 21: Ruling: uses_entity from identifier match → confidence "low", reason "name-unique-guess", and matches inside strings/comments excluded; Task 22 may still use low uses_entity edges to classify a flow's terminal as `data` (flows only WALK high `calls` edges) — honest provenance per R20 — cost: data-flow kind relies on a name match
  - Task 21: Ruling: extra files engine/graph/route-path.ts and engine/graph/entry.ts accepted (avoid import cycle); EntryCtx optional files/cfg accepted — Task 24 passes them
  - Task 21: minor (deferred): primary-ctor no ctor-param edge; minimal-API lambdas map to the registering method (one handler fans out to many routes); Next verb export not checked; `use("/api", auth(), r)` drops router; template-literal ${Entity} missed
  - Task 22: Ruling: add MediatR dispatch as a convention resolver in a new file engine/graph/mediatr.ts: for a raw call `Send`/`Publish` whose single argument is `new <Req>(…)` (or `new <Outer>.<Req>(…)`), emit a `calls` edge sender → `<Handler>.Handle` where Handler is the class whose Handle's first parameter type is <Req> (fallback `<Req>Handler`), confidence high, reason "convention" — R21 allows conventions as extractors; mirrors engine/extract/handlers.ts logic — cost: handlers resolved by name within the feature; ambiguous matches give no edge. Done as Task 22 fix round 1; test.todo becomes the real test.
  - Task 22: Ruling: optional rawCalls input to computeFlows accepted (needed to detect http/queue terminals)
  - Task 22: Ruling: mediatrEdges wired only in test helper; Task 24 (graph assembler) must call mediatrEdges and merge its edges before computeFlows — carried into Task 24 dispatch — cost if missed: prescription flow breaks in real index.
  - Task 22: minor (deferred): mediatr fit() qualifier check loose; signatureOf cuts at first => ; round-robin per entry not across entries
  - Task 22: minor (deferred): computeFlows doc comment stale (kind from last step); isHttp /httpclient/ matches httpClientFactory.CreateClientAsync
  - Task 23: Ruling: brief says "his-client in mini-web"; use tests/fixtures/mini-ts (mini-web stays 5 files per Task 19 ruling) — cost: none, test name differs from plan text.
  - Task 23: Ruling: minors 2–4 (comments, non-constant method, member fetch) folded into fix round 1 with the Important — same root cause (guessed contracts violate brief "no guesses"), small — cost: a slightly larger fix diff.
  - Task 23: minor (deferred): consts keyed by last property name; root "/" dropped; test/spec files count as consumers (Task 25 may filter); regex not AST; C# {{ escapes partial
  - Task 23: minor (deferred): JS regex literals with quotes can desync comment blanker; fetchVerb matches nested `method` key
  - Task 24: Ruling: TS test uses mini-ts (not mini-web); mediatrEdges merged before computeFlows is mandatory and asserted on mini-his — cost: none.
  - Task 24: minor (deferred): 50% threshold counts non-source files; no test for C# semantic change equality, deleted imported TS file, or disk GraphCache across two buildIndex runs; .csproj grouping untested; grammar upgrade without ENGINE_VERSION bump reuses cache; index size growth vs 50MB cap unmeasured (check at Task 28).
  - Task 24: minor (deferred): graph redaction warnings attributed to "index" line 1; redacted route paths can collide on the marker; concurrent runs can prune each other's parse cache
  - Task 25: Ruling: consumer test uses mini-ts (not mini-web); relinkContracts runs in the same transaction after ingest and after delete — cost: none.
  - Task 25: minor (deferred): consumer links to provider on every branch (dupe links; Task 27 should collapse per repo / prefer default branch); relink O(consumers×providers); no test for mid-ingest rollback, segment-count mismatch, consumer-side delete; ingestGraph standalone not transactional; hasGraph false for edges-only graphs
  - Task 26: Ruling: out-of-brief change to src/ingest-graph.ts (FTS indexes identifier words) accepted — required for the brief's own "prescription" scenario; no prod graph data predates it — cost: none.
  - Task 26: Ruling: F2/F3 minors folded into fix round 1 (silent partial answers conflict with R20 honesty) — cost: small extra diff.
  - Task 26: minor (deferred): entity appended at end even when the using step is mid-flow; localeCompare tie-break; bm25 IDF across submissions; paging test doesn't cover symbols
  - Task 26: minor (deferred): entity step copies edge confidence instead of forcing low; weak hits assertion; `truncated` means both cap-hit and text-cut; no long without_graph test
  - Task 27: Ruling: cross-repo test uses mini-ts consumer; cross_repo collapsed per (repo, route, consumer); uses_entity not traversed — cost: none.
  - Task 27: Ruling: staleness — unknown head (not a hub submission) is `unknown`, not `diverged`; diverged only when head is known and indexed commit not in its ancestors — R20 honesty beats a confident wrong label — cost: fewer `behind` answers until the client sends ancestry.
  - Task 27: Ruling: keep resolution "by-name" on graph answers — server-http.test.ts:275 is not on the permitted-change list; under-claims rather than over-claims — cost: agents treat graph answers as "maybe"; revisit in final review.
  - Task 27: Ruling: M2 (depth≥1) and M3 (cross_repo consumers from latest submissions only) folded into fix round 1 — cheap correctness.
  - Task 27: minor (deferred): partial C# classes across files missed as seeds; cross-repo consumers not in risk; old hub_impact answer has no staleness (R25 every code answer — check Task 36+ / final review)
  - Task 27: minor (deferred): same-named symbol in non-graph repo ignored when target resolves in graphed repo (only reason line signals)
  - Slice 3: Ruling: fix S3-I1 + S3-M3 (unresolved reason scoped to target) now; S3-M1 (staleness on every code tool) and S3-M5 (findFlows more.tool) carried into Task 36 brief; S3-M2 (head ancestor of indexed → diverged) deferred to final review, spec lists 4 values; S3-M6 decompressed-size cap deferred (pre-existing) — gzip size recorded.
  - Slice 3: Ruling: Task 28 Step 3 phrase "chưa có đồ thị" applies to hub_impact only (hub_features/hub_feature are not graph answers) — cost: none.
  - Slice 3: Ruling: edited assertion tests/server-graph-impact.test.ts:251 (created in Task 27 of this change) pinned exactly the behaviour S3-I1 removes — cost: none.
  - Slice 3: minor (deferred): fallback says graph "absent" also when graph exists but target missing; fallback paging with head untested; multi-repo staleness collapses to unknown
  - Task 29: Ruling: ship record code without matcher wiring; ask Hai to allow those 4 assertions (like R36 permission); slices 2 tests use the harness so Tasks 30–35 are not blocked — cost: until allowed, real agents never send Bash/compaction events, command/compaction records only in tests (R28 partially unmet at Task 35 checkpoint).
  - Task 29: minor (deferred): Codex transcript format not parsed for conclusion fallback; conclusion recorded twice on stop_hook_active; Stop awaits resolveRepoAnswer (possible network); no test for 256KB tail / prompt-after-answer / codex exit_code edge cases
  - Task 29: minor (deferred): residual double-reaper race window and non-atomic release check (worst case one lost journal update)
  - Task 30: Ruling: session records get their own masker in src/ (engine rules minus IGNORE + token/JWT/URL-credential/prose/private-key-block rules); engine indexing masker unchanged — free text is not code, "example" skip is wrong there — cost: some false-positive masking in session text.
  - Task 30: minor (deferred): IDOR — any dev reads any session (spec R29 accepts, no per-repo ACL yet); session key has no owner/project so devs can append to others' sessions; agent/repo/branch/head unmasked; 404 unknown project held until cap; branch/head regress; 500-row read limit without more
  - Task 30: Ruling: no migration for DBs created at e7606ba — never run against real CTXHUB_DATA (real hub runs agent-memory-hub branch) — cost: a dev who ran the branch locally must delete session tables.
  - Task 30: minor (deferred): prose masker over-masks the word after "token:"/"password is"/"secret to" (fails safe)
  - Task 30: minor (deferred): exactly-40-char camelCase identifiers masked as aws_secret (over-mask)
  - Task 30: minor (deferred): connection strings with >512-char host lists fall back to password rules (password <8 chars may stay visible); 512-char edge margin assumes rules need ≤512 chars of context
  - Task 31: Ruling: `more` line uses hub({"mode":"recall","q":"<session id>"}); Task 36 must treat all-digits q in recall as a session id (with test) — cost: none if Task 36 honours it.
  - Task 31: minor (deferred): oversized newest tail record drops whole tail; multi-line tail text can imitate section lines (R33 framing in later task); fresh reflects HEAD only (no working-tree check)
  - Task 31: minor (deferred): `bun run test:unit`, `env CI=1 bun test`, flags before tool word not seen as checks; NFD Vietnamese not matched; "always-on" counts as standing
  - Task 32: Ruling: rendering stays server-side; GET /api/handoff gains max_bytes and self=1 (own session after compaction); exclusion is (agent, agent_session) so cross-agent handoff works — plugin may not import src — cost: small API extension.
  - Task 32: minor (deferred): nextCompaction before NO_SESSION guard; plugin trusts server 2048 cap (no client cutBytes); latestHandoff "\0" sentinel changes empty agent_session eligibility; ownHandoff not user-scoped; compaction packet not retried when hub down
  - Task 33: Ruling: acceptCandidate signature gains dataDir (putKnowledge needs it) — accepted; admin CLI accept/reject requires --as <user> (named actor) — audit honesty — cost: one extra flag.
  - Task 33: minor (deferred): false positives "should rollback?", "đừng rollback", "rollback_v2"; status interpolated into SQL (constant); MAX_AVOID_LINES declared after use; check rejected items excluded/labelled in hub_search (final review)
  - Task 33: minor (deferred): busy_timeout set after journal_mode=WAL; migrateKnowledge takes write lock on every open; no test for revoked --as user or savepoint path via key_exists
  - Task 34: Ruling: blocked on Hai for the older assertions; meanwhile proceed with slice 4 Task 36 (independent of framing), return to 34/35 after Hai answers — cost: slice 2 checkpoint delayed; order 0→1→3→2→4 bent.
  - Task 36: Ruling: "13 tools" assertions changed in server-http, server-memory-http, server-knowledge (not named in the R36 list, same kind as listed: exact tool count/name list) accepted as within R36 permission — flagged to Hai — cost: if Hai disagrees, revert those 3 and gate hub behind a flag.
  - Task 36: Ruling: dataDir + optional inferred project (422 when ambiguous, never guesses) and interleaved tagged find items accepted — brief test satisfied — cost: multi-project hubs must pass project.
  - Task 36: minor (deferred): numeric FTS q in recall read as session id; cursors bound to mode not args; find ignores repo for features/hits and runs findFlows unbounded before paging; recall-by-id ignores project when not given; desktop-bridge 13→14 unverified locally
  - Task 36: minor (deferred): hints test doesn't cover hub_symbol/hub_feature/hub_file; "convention" assertion matches enum
  - Ruling: Tasks 37, 38 need frameBlock (Task 34, blocked on Hai) and Task 37 needs Bash/Grep matchers (Task 29, blocked) — run independent Tasks 40 then 39 next; return to 34/35/37/38 after Hai answers — cost: order bent; Task 39 render edits may need rebase onto Task 34 framing.
  - Task 40: Ruling: continue question lives in bench/sample-continue-questions.json (bench-run test pins 3 sample questions; not on permitted list) — cost: two sample files.
  - Task 40: minor (deferred): seed edit line ranges past file end; --hub-token visible in process list (README should prefer CTXHUB_TOKEN); --seed overrides every seeded question; seeding happens in first config iteration
  - Task 39: Ruling: INSTRUCTIONS kept at 11 lines (server-http.test.ts:231 pins length) — cost: tight wording.
  - Task 39: minor (deferred): saved_ratio is a lower bound for hub_get/re-wrapped replies; INSTRUCTIONS still names old tools (mixed guidance); antigravity assertion weak (`hub` substring); HEAD line adds ~70 bytes to header; hub find with a file path vs hub_file parity unverified; plugin-latency flaky under load (1 of 4 runs over 300 ms)
  - Task 39: Ruling: reuse = repeat calls same user same UTC day (MCP transport stateless, no session id); agent_session reserved NULL — cost: no per-session reuse metric.
  - Task 39: minor (deferred): window boundary between page 1 and later pages counts negative savings; usage pagination test bypasses sourceFor in mcp.ts
  - Task 29: minor (deferred): Grep/Glob spawn hook for nothing; Codex trusted_hash upgrade-in-place unverified; new events' timeout not asserted
  - Task 29: Ruling: replace shared append file with one complete file per batch (tmp + rename), merger reads and unlinks exactly those files — removes the race by construction — cost: many small files between merges.
  - Task 29: minor (deferred): cross-process same-ms ordering by pid string; .tmp >60 s deletion theoretical; abandoned .tmp cleaned only on that session's merge
  - Task 29: minor (deferred): drop counter can undercount via rename window; orphan .dropped for vanished journals; cap soft under parallel appends
  - Task 34: Ruling: plugin-multi-repo.test.ts:314 and plugin-repo.test.ts:538 (same line-start regex broken by the [ghi chú repo] label) changed to tolerate the optional label — same kind Hai approved (accept frame and label prefix), flagged to Hai — cost: if Hai disagrees, revert and drop labels on note lines.
  - Task 34: minor (deferred): `>` kept in source attr (code-only sources); plainLines helper strips labels so old assertions no longer check labels (plugin-frame covers); handoff 1536 budget inside 2048 frame unverified on server; TDD order deviation
  - Task 34: minor (deferred): "v2.1" never recalls alone (splits below 4 chars)
  - Task 34: minor (deferred): newline in edit-record file name can forge a head line (pre-existing; oneLine file/agent/repo/branch); lone \r survives into frame
  - Slice 2 review: 1 Important (S2-I1 idle hub never purges — purge only on open and on ingest), 4 Minor. Ruling: fix I1 + M1 (candidates expire) + M3 (trim logged) + M4 (rebuild guard); M2 (candidate UNIQUE(record_id) after id reuse) deferred to final review.
  - Slice 2: minor (deferred): openDb purge doesn't set throttle (one redundant purge); purgeIfDue sets timestamp before purge (a throw waits an hour); M4 guard could pass on 'rejected' elsewhere in DDL
  - Task 37: minor (deferred): newline not a command separator in segments (multi-line search missed); $(…) yields false term; no negative cache for misses; search() computed twice; hint uses default-branch index; Antigravity gets no hint (no tool context)
  - Task 38: Ruling: tests/plugin-session-log.test.ts was created in Task 29 of this change (914c684), so its command-text assertions (lines ~52-56, ~372-376) may change to let command records carry "command
  - Task 38: minor (deferred): fix = next passing command even if an edit was the real fix; short knowledge title can suppress the file line; Codex errorText fallback untested
  - Task 38: minor (deferred): git restore --staged over-blocked (fails safe); "in foo: bad" lines dropped by stack-frame rule; all npm ERR! lines dropped
  - Task 38: minor (deferred): `sudo bash -c "<sql|truncate>"` not resolved (PROGRAM_RUNNERS checks seg[0]; fix base(seg[commandIndex(seg)])); `mysql db < seed.sql` over-blocked (fails safe)
  - Task 41: minor (deferred): tool_log still stores non-recall queries verbatim (pre-existing, an existing read-caps test pins it) — raise in final review vs AGENTS.md "log tool ghi kích thước"; test 4 shape-only; recall ground truth hard-codes session_id 1
  - Slice 4: Ruling: fix C2, I2, I3, I4, M2 now; C1 and I1 need Hai (C1 design choice: drop note mode + readOnly, or allowlist hub in bench/Codex; I1 requires changing an old read-caps assertion).
  - Slice 4: Ruling: tests/server-log-scrub.test.ts:63 and :75 are the assertions that pin a verbatim hub_search query (the one Hai meant; read-caps pins none) — change to {bytes:11} and "4 dòng" under Hai's S4-I1 permission — cost: none.
  - Slice 4: minor (deferred): hub_note refs object logged verbatim (identifiers); looksLikePath matches any slash word (falls through)
  - Slice 4: Ruling: server-hint.test.ts:220,:233 and the 1193b18 allowlist test were written in Task 38 / slice-4 fix of this change — script names swapped to allowed ones (build, test:db, lint, build:clean), meaning kept — cost: none.
  - Final review: minor (deferred): pushRecords dead code without switch check; guard misses bash -c "rg --pre"/redirect and tee (not reachable — allowedTools excludes bash/tee); README line placement
  - Task 43: Ruling: no real his-server session exists in the hub (0 his-server work notes); the "làm tiếp" seed is derived from Hai's real commit 3fff67109 (M02F30000 huỷ ký tablet: files, tried-and-dropped approach, test command). The question runs with --cwd ~/.ctxhub/bench/his-server-bench, a clone on branch bench/continue with the real origin URL, so seeded sessions never touch Hai's working branches — cost: the answer is also findable via git log in the clone.
- Phát hành local (2026-11-20): plugin Claude Code 0.2.0 (7cedadc), marketplace `context-hub` trỏ về checkout master `/Users/nguyenhoanghai1502/Workspace/context_hub`; `claude -p` thấy tool `hub` cùng 13 tool cũ. Hub thật chạy từ master (config.json install_dir = checkout master). Gói Codex cài lại từ master. Bản sao lưu cấu hình cũ (known_marketplaces.json, installed_plugins.json, ctxhub-config.json, codex-config.toml) và dữ liệu ở ~/.ctxhub/backup-2026-11-20-pre-hub-hop-nhat.
- Worktree `.claude/worktrees/hub-hop-nhat` và nhánh `change/hub-hop-nhat` giữ nguyên (worktree nằm ngoài `.worktrees/`, không tự xóa); có thể xóa khi anh muốn.
- 2026-11-20: đã xóa worktree .claude/worktrees/hub-hop-nhat và nhánh change/hub-hop-nhat (đã merge). Claude Code 2.1.329 đã là bản mới nhất; plugin context-hub 0.2.0.
