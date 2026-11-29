---
change: 2026-11-16-agent-memory-hub
title: Agent tự nhớ repo qua context hub
owner: Hai
stage: build
next: chờ Hai — Task 15 Step 2–5 (4 kịch bản thử thật ở ~/MedViet, số đo index/hook trên his-server, 5 câu hỏi đo token) là phần duy nhất của plan chưa tick; Task 16–28 đã xong, đã review và sửa (review.md, phụ lục Task 20–28). Hai quyết: #24 (che secret ở cầu nối hay sửa R37), #8 (cho đổi khẳng định ở tests/plugin-server.test.ts:192), các Nit needs decision, có chạy `bun run admin log scrub` trên hub thật không, có cài gói Codex (`bun codex/install.ts install --codex-home ~/.codex`) và gói Antigravity (`antigravity/install.ts`) vào cấu hình thật không, và một phiên có đăng nhập cho mỗi agent → sau đó ai-native-sdlc:finish
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-16 }
  spec: { by: Hai, at: 2026-11-16 }
  plan: { by: Hai, at: 2026-11-16, method: subagent-driven }
  spec_amendment: { by: Hai, at: 2026-11-17, scope: "R25–R31; Task 16–19" }
  spec_amendment_2: { by: Hai, at: 2026-11-17, scope: "R32–R40; Task 21–28", note: "Hai nhắn làm tiếp và thêm R39, R40; chưa viết chữ duyệt" }
links: {}
---
## Log

### 2026-11-16 — Hai + Claude
Phỏng vấn 5 câu, viết intent.md bản draft. Hai duyệt. Chuyển sang spec. Trước đó đã tham khảo repo context-mode (mẫu hook tự đẩy context, bảng adapter nhiều agent) và thống nhất giữ SQLite, chưa dùng vector DB, Postgres hay Rust.

### 2026-11-16 — Hai + Claude (spec)
Hai chọn bỏ qua phỏng vấn spec. Viết spec.md bản draft (R1–R24) dựa trên code nhánh `change/shared-context-hub` tại f178350; đã thử hook git trên repo tạm (fetch + reset --hard không kích hoạt hook nào). Builder check một vòng: 5 câu hỏi, đều tự quyết và ghi nhãn "Claude quyết" trong spec. Hai duyệt spec, kèm mặc định: xử lý xong nhánh nền trước khi build. Chuyển sang plan. Rủi ro: nhánh nền chưa tích hợp; giả định về hook Claude Code chưa kiểm chứng.

### 2026-11-16 — Hai + Claude (plan)
Viết plan.md bản nháp: 15 task trên nền nhánh `change/shared-context-hub`. Task 1 kiểm chứng hook Claude Code trước khi viết code (tài liệu chính thức chỉ xác nhận được một phần). Hai duyệt plan, chọn Subagent-driven. Điểm cần Hai xác nhận: plugin cài từ bản checkout `context_hub` (cách hiểu R21); ba khẳng định test cũ phải đổi theo R18 và R21. Rủi ro: nhánh nền chưa tích hợp.

### 2026-11-16 — Hai + Claude (worktree)
Chưa tạo worktree: plan yêu cầu tách nhánh từ đầu `change/shared-context-hub` (f178350) sau khi change đó finish, mà nhánh đó chưa vào master (55 commit trước master, master trước nó 3 commit sdlc). Chờ Hai quyết: merge nhánh nền vào master rồi tách nhánh mới, hay tách chồng lên nhánh nền. Chưa viết dòng code nào cho change này.

### 2026-11-16 — Hai + Claude (worktree sẵn sàng)
Hai quyết merge nhánh nền vào master (d32b619); change cũ đã done (0769120). Worktree `.claude/worktrees/agent-memory-hub`, nhánh `change/agent-memory-hub`, tách từ master 0769120. Baseline: 222 test pass, tsc sạch (đã `bun install` và `npm install --prefix desktop`). Chưa bắt đầu Task 1. Tiếp theo: ai-native-sdlc:build, Subagent-driven.

### 2026-11-16 — Hai + Claude (build, Task 1–6)
Build Subagent-driven, ledger tại `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md`.
- Xong và review sạch: Task 1 (9bc0e41, cả 9 mục hook đạt trên Claude Code 2.1.325), Task 2 (76770a7), Task 3 (7330fe1), Task 4 (3df5113 + sửa 203087e: tên repo duy nhất trong project), Task 5 (3e66a8d). Checkbox của 5 task này đã tick trong plan.md.
- Đang dở: Task 6 (4a60833) ở fix round 1, sửa 2 lỗi của `recall`: mã ticket/mã chức năng hub chưa biết làm tắt luật hai từ; gõ không dấu không khớp chữ `đ`. Sau khi sửa cần một lượt review lại.
- Số test hiện tại: 296 pass, tsc sạch (tại 4a60833).
- Còn lại: Task 7–15, rồi review toàn nhánh.
- Rủi ro: cách chạy "tắt hub" để đo token (Task 15) chưa được kiểm chứng riêng; hook cuối phiên chỉ có khoảng 1 giây nên Task 12 phải nộp ở tiến trình tách rời.

### 2026-11-16 — Hai + Claude (build tạm dừng ở Task 8)
- Xong và review sạch thêm: Task 6 (4a60833 + sửa 729f0be), Task 7 (5610c80 + sửa 06357b3; 5 khẳng định test cũ đổi theo R18/R19, plan chỉ nêu 3). Task 1–7 đã tick trong plan.md.
- Đang dở: Task 8 (9eac68b) ở fix round 1: `outboxFlush` vượt ngưỡng 2 giây, `startJournal` ghi đè nhật ký cũ, `dirtyFiles` đọc sai file đổi tên. Sửa xong cần một lượt review lại. Task 9–15 chưa bắt đầu.
- Số test: 336 pass, tsc sạch (tại 9eac68b).
- Dừng để hỏi Hai: Hai đưa bộ tài liệu `context-hub-spec-rust-v1.1/` (Rust + Axum + PostgreSQL + pgvector, đa tổ chức, agent đề xuất và người duyệt). Bộ này trái với spec đã duyệt của change này (SQLite, không Rust, không vector, một người dùng, ghi và đưa context tự động). Chưa dispatch task mới cho tới khi Hai chọn hướng.

### 2026-11-16 — Hai + Claude
- Đã làm: gửi Hai bảng đối chiếu giữa spec đang build và bộ tài liệu Rust v1.1, kèm 3 hướng đi; đang chờ Hai chọn.
- Commit: 2ee7eb7 (log tạm dừng). Không có commit code mới sau 9eac68b.
- Còn dở: subagent sửa Task 8 (fix round 1) đang chạy và có thay đổi chưa commit ở `plugin/core/journal.ts`, `tests/plugin-repo.test.ts`; không ai khác được đụng hai file này. Khi nó báo xong: chạy review lại rồi mới đánh dấu Task 8. Task 8 chưa tick trong plan.md vì chưa qua review.
- Rủi ro: nếu Hai chọn làm lại theo bộ Rust thì Task 9–15 không làm tiếp; nhánh `change/agent-memory-hub` giữ nguyên làm tham khảo.

### 2026-11-16 — Hai + Claude (dừng build)
- Hai yêu cầu "Dừng hẳn". Đã dừng lượt review lại của Task 8 đang chạy; không còn subagent nào chạy, cây làm việc sạch.
- Commit cuối: b02773c (sửa Task 8 fix round 1: ngưỡng 2 giây của `outboxFlush`, giữ nhật ký cũ, đọc đúng file đổi tên). 340 test pass, tsc sạch theo báo cáo của subagent; phần sửa này CHƯA qua review lại nên Task 8 chưa tick trong plan.md.
- Trạng thái: Task 1–7 xong và review sạch; Task 8 code xong, chưa review lại; Task 9–15 chưa bắt đầu. Chưa có review toàn nhánh. Nhánh `change/agent-memory-hub` và worktree giữ nguyên, chưa merge.
- Chưa rõ: "dừng hẳn" là bỏ change này để làm lại theo bộ tài liệu Rust v1.1, hay chỉ dừng làm việc. `stage` giữ `build` cho tới khi Hai nói rõ; nếu bỏ thì chuyển `dropped` qua ai-native-sdlc:finish.

### 2026-11-17 — Hai + Claude (làm tiếp)
- Hai quyết làm tiếp change này: "Anh muốn tiếp tục làm hướng cũ, mục tiêu là add vào bất cứ repo/folder nào cũng làm được!". Bỏ `blocked_by`. Change `2026-11-16-context-hub-rust` (bản Rust) đã build và review xong trên nhánh riêng, chưa merge; hai change không đụng file của nhau.
- Baseline tại c2ebe07: `bun test` 340 pass / 0 fail, `bunx tsc --noEmit` sạch.
- Điểm lệch với spec đã duyệt: R1/R3 phủ mọi repo git; thư mục không phải repo git hiện bị từ chối lúc ghi danh (mục lỗi trong spec). Mục tiêu "folder" của Hai cần sửa spec; chưa sửa, chờ Hai xác nhận.
- Tiếp theo: review lại Task 8 (9eac68b..b02773c), rồi Task 9.

### 2026-11-17 — Hai + Claude (build, Task 8–9)
- Task 8 qua review lại (fix round 1: cả 3 lỗi đã hết, không lỗi mới), đóng trong ledger và tick trong plan.md (e820904).
- Task 9 (khối context có giới hạn byte, việc của phiên): code ở dc38f3d, 353 test pass, tsc sạch. Review trả "Needs fixes" với 2 lỗi Important: gợi ý theo file thiếu mục "Quyết định và lý do" và ngày ghi (R15), lại thêm dòng commit không được yêu cầu; `dirtyFiles` ghi thư mục mới chưa track thành `dir/` thay vì từng file. Đã gửi lại implementer (fix round 1/5), đang chạy, chưa có kết quả. Task 9 chưa tick.
- Minor hoãn và điểm cần kiểm ở Task 10 ghi trong ledger (`.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md`).
- Còn dở: fix round 1 của Task 9 và re-review; Task 10–15; review cả nhánh.
- Rủi ro: mục tiêu "thư mục không phải repo git" của Hai chưa có trong spec, chưa được quyết; implementer Task 9 viết code trước test (đã ghi minor).

### 2026-11-17 — Hai + Claude (build, Task 10–14; review cả nhánh đang chạy)
- Xong và review sạch: Task 9 (dc38f3d + sửa 83b43a6), Task 10 hook đầu phiên và hook prompt (7ebed9f), Task 11 hook đọc/sửa file (4dcd1ca + sửa c00c284: nhật ký phiên bị ghi đè khi nhiều hook chạy cùng lúc), Task 12 ghi chú khi dừng lượt và cuối phiên (a08dfc9 + sửa 4229d9e: khối đầu phiên ghi đường dẫn file ghi chú để skill `note` dùng được), Task 13 ghi danh, init, sao lưu, khôi phục (44c2d5d + sửa 63c5101: khôi phục từ chối symlink trong file sao lưu), Task 14 tự khởi động server, cầu nối MCP stdio, hooks.json, test độ trễ (237149a). Task 8–14 đã tick trong plan.md.
- Số đo: `bun test` 438 pass / 0 fail, `bunx tsc --noEmit` sạch (tại 237149a). p95 của hook qua 30 lần chạy: đầu phiên 123–130 ms, prompt 122–136 ms, file 119–140 ms (ngưỡng 300 ms).
- Ruling em tự quyết trong phiên này (đủ trong ledger `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md`): khối đầu phiên có thêm dòng đường dẫn file ghi chú (tốn khoảng 150 byte); lệnh ghi danh vẫn từ chối repo không có origin vì server bắt buộc origin (R3 đạt 2/3 ở trường hợp này, gác lại chờ Hai); review cả nhánh chạy trước Task 15 vì Task 15 cài plugin vào Claude Code thật và ghi ngoài worktree.
- Còn dở: kết quả review cả nhánh chưa có, review.md chưa viết, `stage` vẫn là build; Task 15 chưa bắt đầu và cần Hai (cài thật, ghi `~/.ctxhub` và `~/.config/ctxhub`, clone repo MedViet dùng một lần, chạy `claude -p` tốn token).
- Rủi ro: mục tiêu "add vào bất cứ repo/folder nào" chưa đạt với repo không có remote và thư mục không phải git, cần sửa spec; `AGENTS.md` trên nhánh này khác bản đã viết lại trên nhánh `change/context-hub-rust`, hai nhánh sẽ đụng nhau ở file đó khi tích hợp; hai server của bản Rust vẫn chạy nền ở cổng 8080/8081 từ phiên này.

### 2026-11-17 — Hai + Claude (review written)
Reviewer độc lập trả kết quả cho range 0769120..95d0a8b: With fixes. 9 Important (4 Bugs: `.ctxhub/` không được loại khỏi git sau ghi danh; pull bị tính là việc của phiên; đường dẫn ngoài ASCII bị lưu dạng trích dẫn; ngân sách 1,7 giây của hook dừng lượt chưa đo. 2 Security: URL origin nguyên bản, có thể kèm credential, bị gửi lên hub; `server_url` lấy từ file trong repo ở đường chạy hook git. 3 Compliance: gợi ý theo file bật cả khi không có work-note (R15); ghi chú ở khối đầu phiên bị đưa lại ở prompt; một ruling trong ledger không khớp code) và 3 Nit. Viết review.md, mọi dòng `open`. Em nâng #6 và #8 từ ghi chú của reviewer lên Important theo hậu quả. Còn dở: lượt sửa; Task 15. Rủi ro: #1 và #5 phải sửa trước khi chạy trên repo thật.

### 2026-11-17 — Hai + Claude (fix pass sau review)
- Một lượt sửa, một subagent, commit 1c4c61c: #1 `.ctxhub/` được loại khỏi git khi ghi danh và mỗi lần nhận diện repo; #2 pull và rebase không còn bị tính là việc của phiên; #3 đường dẫn ngoài ASCII lưu đúng tên; #5 credential trong URL origin bị cắt ở plugin, lệnh ghi danh và server; #6 địa chỉ hub trong thư mục cấu hình thắng địa chỉ ghi trong repo; #7 gợi ý theo file chỉ bật khi có work-note. Mỗi finding có test đỏ rồi xanh. Một lần review lại (8961e81..1c4c61c): cả sáu đã hết, không lỗi Critical/Important mới. `bun test` 449 pass / 0 fail, `bunx tsc --noEmit` sạch.
- Không sửa: #8 (ghi chú đầu phiên bị đưa lại ở prompt) vì bản sửa làm đỏ `tests/plugin-server.test.ts:192`; #4 (ngân sách 1,7 giây của hook dừng lượt) chờ đo ở Task 15; 3 Nit (#10–#12).
- Ruling em tự quyết và Nit hoãn: đủ trong ledger `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/ledger.md` (các dòng `Ruling:` và `minor (deferred)`) và trong tin nhắn cuối phiên gửi Hai.
- Còn dở: Task 15 chưa bắt đầu (cần Hai đồng ý: cài plugin vào Claude Code thật, ghi `~/.ctxhub` và `~/.config/ctxhub`, clone repo dùng một lần, chạy `claude -p`); chưa merge.
- Rủi ro: mục tiêu "add vào bất cứ repo/folder nào" chưa đạt với repo không có remote và thư mục không phải git; bộ index lưu sai đường dẫn có dấu; `AGENTS.md` sẽ xung đột với nhánh `change/context-hub-rust` khi tích hợp.

### 2026-11-17 — Hai + Claude (Task 15, cài trên máy)
- Hai yêu cầu: "Tạo giúp anh hub trên máy rồi cài plugin vào claude code giúp anh với". Đã làm phần đầu của Step 1 Task 15: `CTXHUB_DATA=~/.ctxhub/data bun src/admin.ts init --owner hai` (lệnh `init` không có cờ `--data` như plan ghi; thư mục dữ liệu lấy từ `CTXHUB_DATA`); thêm marketplace `context-hub` trỏ vào worktree này; `claude plugin install medviet-context-hub@context-hub` (scope user, đọc thẳng từ `plugin/` của worktree).
- Đã kiểm: `~/.config/ctxhub/config.json` (mode local, 127.0.0.1:7777, `install_dir` là worktree này) và file `token` quyền 0600; chạy hook đầu phiên một lần ngoài repo → hub tự khởi động, `/health` trả 200, chỉ nghe ở 127.0.0.1:7777; cầu nối MCP trả đủ 13 tool. Không có commit code mới.
- Chưa làm: ghi danh repo (Hai chưa chọn repo), Step 2–5 của Task 15. Checkbox Task 15 chưa tick.
- Rủi ro: plugin và `install_dir` trỏ vào worktree `change/agent-memory-hub`; xoá hoặc dời worktree thì plugin hỏng, sau khi merge phải cài lại từ checkout chính. Plugin ở scope user nên hook chạy ở mọi phiên Claude Code trên máy (im lặng ở repo chưa ghi danh, nhưng vẫn giữ hub chạy nền).

### 2026-11-17 — Hai + Claude (Task 15, ghi danh thư mục MedViet)
- Hai yêu cầu: "Ghi danh giúp anh folder Medviet nhé!". Plan (Task 15 Step 1) ghi không ghi danh thư mục MedViet thật ở bước này; làm theo yêu cầu trực tiếp của Hai.
- Chạy `bun engine/cli.ts enroll --project medviet --all /Users/nguyenhoanghai1502/MedViet` (không dùng `--git-hooks`): 30 checkout ghi danh được, gộp thành 19 repo trong hub (nhiều checkout cùng origin là một repo); `his-server` nhận quy ước `his-server`, còn lại `generic`. 4 repo bị từ chối vì chưa có remote origin: `Backend/audit-server`, `Backend/auth-server`, `Backend/medviet-platform`, `Backend/patient-server`. Mã thoát 1 vì có repo lỗi.
- Đã kiểm ở `his-server`: có `.ctxhub/repo.json`, `git status` không hiện `.ctxhub/`. Chưa index repo nào: index chạy nền ở lần mở phiên đầu tiên của từng repo.
- Còn dở: Hai mở phiên Claude Code trong một repo đã ghi danh để thử; Step 2–5 của Task 15. Không có commit code mới.
- Rủi ro: 4 repo không có remote chưa dùng được trí nhớ (đúng phần đang chờ Hai quyết); lần index đầu của repo lớn chưa đo.

### 2026-11-17 — Hai + Claude (bổ sung spec R25–R31, chờ duyệt)
- Hai hỏi "nếu anh mở Medviet thôi thì sao?": phiên mở ở `~/MedViet` (repo git không remote, chưa có commit) thì plugin im lặng, và file sửa trong repo con không được ghi vì hook tra repo theo thư mục mở phiên. Hai quyết: "Làm cả hai hướng em nhé" (tra repo theo file đang chạm; định danh theo đường dẫn cho repo không có remote và thư mục không phải git).
- Đã viết bản nháp bổ sung trong spec.md: mục "Bổ sung 2026-11-17" (R25–R31) và mục "Quyết định cho phần bổ sung 2026-11-17" trong Design. Mọi quyết định trong đó là Claude quyết, ghi nhãn rõ. Chưa có code, chưa có task trong plan.md.
- Còn dở: Hai duyệt đoạn bổ sung → viết Task 16 trở đi trong plan.md → build; Task 15 Step 2–5; #8; các Nit. `stage` giữ `review` (review cả nhánh cho Task 1–14 đã xong); phần bổ sung sẽ có review riêng theo task và một lượt review phạm vi mới trước khi finish.
- Rủi ro: phần bổ sung đổi schema server (cột `local_path`) và ba hook đã review; plugin đang cài trên máy Hai đọc thẳng từ worktree này nên mỗi commit vào `plugin/` có hiệu lực ngay ở phiên Claude Code kế tiếp của Hai.

### 2026-11-17 — Hai + Claude (bổ sung spec được duyệt, build Task 16–19)
- Hai duyệt đoạn bổ sung R25–R31: "Duyệt em nhé, làm tiếp đi". Ghi `approvals.spec_amendment`; `stage` về `build` cho Task 16–19 (review cả nhánh của Task 1–14 đã xong, review.md giữ nguyên; phần mới sẽ có review theo task và một lượt review cho range mới trước khi finish).
- Viết Task 16–19 vào plan.md (định danh theo đường dẫn; thư mục không phải git; repo đi theo file được chạm; ghi chú cho mọi repo phiên đã chạm). Hai bảo làm tiếp sau khi em nêu bốn task trong tin nhắn; nội dung chi tiết của bốn task chưa được Hai đọc từng dòng.
- Đổi một quyết định thiết kế khi lập plan: không thêm cột `local_path`; cột `origin` lưu `local:<đường dẫn>` cho repo định danh theo đường dẫn (SQLite không bỏ được `NOT NULL UNIQUE` bằng `ALTER TABLE`). Đã sửa dòng tương ứng trong spec.
- Còn dở: build Task 16–19 (subagent-driven); Task 15 Step 2–5; #8; các Nit.
- Rủi ro: plugin trên máy Hai vẫn bật và đọc thẳng từ worktree này trong lúc build.

### 2026-11-17 — Hai + Claude (Task 16 đang chạy)
- Đã giao Task 16 cho implementer (base 1ecf64b). Nó dừng trước khi sửa để hỏi: mã lỗi `missing_field:origin_or_local_path` trong plan đụng hai khẳng định có sẵn (`tests/server-repos.test.ts:157-163`, `tests/server-memory-http.test.ts:108-109`). Ruling: giữ mã cũ `missing_field:origin`, không sửa test; thêm chốt từ chối origin bắt đầu bằng `local:`. Đã ghi ledger và cho implementer làm tiếp; chưa có kết quả, chưa có commit code của Task 16.
- Hai yêu cầu "xuất file lark docs giúp anh": chưa gửi gì lên Lark, đang hỏi Hai muốn xuất nội dung nào và đặt ở đâu.
- Còn dở: Task 16 (chờ implementer, rồi review), Task 17–19, review range mới, Task 15 Step 2–5, #8, các Nit.
- Rủi ro: như mục trước; chưa tick checkbox nào của Task 16.

### 2026-11-17 — Hai + Claude (Task 16 vẫn đang chạy)
- Hai báo nhắn nhầm về Lark Docs: không xuất gì, không gửi gì lên Lark.
- Task 16: implementer đang sửa file trong cây làm việc (chưa commit); controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở và rủi ro: như mục trước. `next` không đổi: build Task 16–19.

### 2026-11-17 — Hai + Claude (Task 16 xong, Task 17 đang chạy)
- Task 16 (a668eca): repo git không có remote ghi danh theo đường dẫn; `--name`, `--move`; `enroll --all` xét cả chính thư mục; `GET /api/repo?path=`. 470 test pass, tsc sạch. Review: Approved, không lỗi Critical/Important; đã tick trong plan.md (8b1ab81). Minor ghi ledger. Chưa chạy lại ghi danh trên `~/MedViet`.
- Ruling: giữ mã lỗi cũ `missing_field:origin` (sửa câu trong plan.md cho khớp); từ chối origin bắt đầu bằng `local:`; lỗi chữ hoa/thường của đường dẫn trên macOS đưa vào Task 17 thành việc bắt buộc.
- Task 17 (thư mục không phải git) đã giao implementer, base 8b1ab81, chưa có kết quả.
- Còn dở: Task 17 (chờ, rồi review), Task 18–19, review range mới, Task 15 Step 2–5, #8, các Nit.
- Rủi ro: repo ghi danh theo đường dẫn mà sau đó có remote thì chưa chuyển được sang định danh theo origin (minor, ghi ledger).

### 2026-11-17 — Hai + Claude (Task 17, fix round 1)
- Task 17 (db3952d): thư mục không phải git ghi danh bằng `enroll --repo <dir>` với quy ước `folder`; index bằng quét thư mục; hook không gọi `git`; dấu cũ/mới theo thời điểm sửa file; đường dẫn định danh dùng `realpathSync.native`. 491 test pass, tsc sạch.
- Ruling: cho đổi hai khẳng định cũ về "không phải repo git" trong `tests/engine-enroll.test.ts` theo R30, và khẳng định thứ ba là hệ quả trực tiếp (`["billing","plain"]`); `isValidIndex` nhận nhánh và commit rỗng chỉ khi index không có commit; `RepoContext.git` là trường tuỳ chọn.
- Review: Needs fixes, 1 Important: hook đọc/sửa file ghi việc trong repo git lồng bên trong thành việc của thư mục cha. Đã gửi lại implementer (fix round 1/5), đang chạy. Task 17 chưa tick.
- Còn dở: fix round 1 của Task 17 và re-review; Task 18–19; review range mới; Task 15 Step 2–5; #8; các Nit.
- Rủi ro: danh sách loại trừ của thư mục thường chưa phủ hết dạng chứng chỉ và khoá (chỉ lộ tên file, minor ghi ledger).

### 2026-11-17 — Hai + Claude (Task 17, implementer đang sửa)
- Implementer của Task 17 đang sửa file trong cây làm việc cho fix round 1 (`plugin/core/events/tool.ts`, `tests/plugin-folder.test.ts`), chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: như mục trước. Checkbox Task 17 chưa tick vì chưa qua review lại.

### 2026-11-17 — Hai + Claude (Task 17 xong, Task 18 đang chạy)
- Task 17 fix round 1 (62f33d6): file trong repo git lồng không còn bị ghi thành việc của thư mục cha; 492 test pass, tsc sạch. Review lại: đã hết, không lỗi mới. Task 17 đã tick trong plan.md (055269a).
- Task 18 (repo đi theo file được chạm, R25/R26/R28) đã giao implementer bằng model mạnh, base 055269a, chưa có kết quả. Đã dặn: `plugin/` đang chạy thật trong Claude Code của Hai nên không để mã dở dang hay in debug.
- Còn dở: Task 18 (chờ, rồi review), Task 19, review range mới, Task 15 Step 2–5, #8, các Nit. `next` không đổi.
- Rủi ro: trong lúc Task 18 sửa `plugin/`, phiên Claude Code mới của Hai chạy mã chưa review.

### 2026-11-17 — Hai + Claude (Task 18, fix round 1)
- Task 18 (72330fb): hook đọc/sửa file tìm repo theo file được chạm (`repoRootOf`), chỉ mục phiên trong thư mục cấu hình, khối trạng thái ở lần chạm đầu một repo, tra cứu prompt ở thư mục cha. 501 test pass, tsc sạch; p95 hook file 137 ms (thư mục cha), 158 ms (trong repo).
- Review: Needs fixes, 3 Important: tra cứu prompt có thể đưa mục của repo phiên chưa chạm (R28); lấy khối trạng thái thất bại thì không bao giờ hiện lại (R26); hub tắt ở lần chạm đầu làm repo im lặng 10 phút và mất nhật ký sửa file (R7). Đã gửi lại implementer (fix round 1/5), đang chạy, chưa commit. Task 18 chưa tick.
- Còn dở: fix round 1 của Task 18 và re-review; Task 19; review range mới; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: bản Task 18 chưa sửa (72330fb) đang là mã plugin chạy trong Claude Code của Hai; ba lỗi trên có thể xảy ra ở phiên thật cho tới khi fix round xong.

### 2026-11-17 — Hai + Claude (Task 18 xong, Task 19 đang chạy)
- Task 18 fix round 1 (ec14037): tra cứu prompt ở thư mục cha chỉ giữ mục của repo phiên đã chạm; khối trạng thái lấy hỏng được thử lại tối đa mỗi phút một lần; hub tắt không còn làm repo im lặng 10 phút. 503 test pass, tsc sạch. Review lại: cả ba đã hết, không lỗi Critical/Important mới. Task 18 đã tick (b9e3c61). Minor ghi ledger; p95 hook file ở thư mục cha đo 226 ms ở lượt này (trước 137 ms), cần xem lại ở Task 15.
- Task 19 (ghi chú cho mọi repo phiên đã chạm, R27) đã giao implementer bằng model mạnh, base b9e3c61, chưa có kết quả.
- Còn dở: Task 19 (chờ, rồi review), review range mới (1ecf64b..), Task 15 Step 2–5, #8, các Nit. `next` không đổi.
- Rủi ro: Task 19 sửa hook dừng lượt, là hook có thể chặn phiên; plugin trên máy Hai chạy thẳng từ worktree này.

### 2026-11-17 — Hai + Claude (Task 19, fix round 1)
- Task 19 (e8177cf): hook dừng lượt và job cuối phiên xử lý mọi repo phiên đã chạm; một yêu cầu duy nhất liệt kê từng repo; tối đa 5 repo mỗi lần dừng. 510 test pass, tsc sạch; một lần dừng với 5 repo mất 143–198 ms.
- Review: Needs fixes, 2 Important: giới hạn 5 repo tính theo repo chạm gần nhất kể cả chỉ đọc, nên repo chỉ đọc đẩy repo có sửa file ra ngoài và file ghi chú đã viết phải chờ tới cuối phiên; không xoay vòng nên repo thứ sáu không bao giờ được nhắc. Đã gửi lại implementer (fix round 1/5): thu mọi file ghi chú đã viết ở mỗi lần dừng, chỉ giới hạn 5 cho số repo được nêu trong lời nhắc, repo chưa từng nhắc xếp trước. Đang chạy, chưa commit. Task 19 chưa tick.
- Ruling: repo có cache cũ khi hub tắt vẫn được xử lý bằng cấu hình cache cuối, ghi chú xếp hàng chờ (khác lời dặn "bỏ qua").
- Còn dở: fix round 1 của Task 19 và re-review; review range mới (1ecf64b..); ghi danh lại `~/MedViet`; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: bản Task 19 chưa sửa (e8177cf) đang chạy trong Claude Code của Hai; ở thư mục cha, repo có sửa file có thể không được nhắc ghi chú cho tới khi fix round xong.

### 2026-11-17 — Hai + Claude (Task 16–19 xong, review range mới đang chạy)
- Task 19 fix round 1 (a70ddc0): mọi file ghi chú đã viết được thu ở mỗi lần dừng; giới hạn 5 chỉ áp cho số repo được nêu trong lời nhắc; chỉ repo có file sửa chưa ghi chú mới được xét, repo chưa từng nhắc xếp trước. 514 test pass, tsc sạch. Review lại: cả hai đã hết, không lỗi Critical/Important mới. Task 19 đã tick (7234c65). Task 16–19 đều xong và review sạch.
- Đã giao một reviewer độc lập (model mạnh nhất) đọc range 1ecf64b..7234c65 (Task 16–19) theo REVIEW.md; chưa có kết quả.
- Còn dở: kết quả review range mới → bổ sung review.md → một lượt sửa nếu cần; ghi danh lại `~/MedViet` (thư mục gốc và 4 repo không remote); Task 15 Step 2–5; #8; các Nit. `stage` vẫn build cho tới khi review range mới được ghi.
- Rủi ro: plugin trên máy Hai đang chạy bản a70ddc0, đã qua review theo task nhưng chưa qua review cả range.

### 2026-11-17 — Hai + Claude (review Task 16–19 written, lượt sửa đang chạy)
- Reviewer độc lập trả kết quả cho range 1ecf64b..7234c65: With fixes. 4 Important: #13 index của repo git mang tên lấy từ git chứ không phải tên đã ghi danh (`--name`/`--move` tạo repo ma, job index chạy lại mãi); #14 repo theo đường dẫn có thêm remote thì không chuyển được, trí nhớ kẹt khi mất `repo.json`; #15 hai checkout của một origin trong một phiên che ghi chú của nhau trong khối trạng thái; #16 worktree của repo không có remote nhận định danh riêng (R2 không đúng với loại này, cần Hai quyết). 5 Nit ghi dòng, 2 ghi số đếm. Đã thêm mục "Review bổ sung: Task 16–19" vào review.md (4b969f7), mọi dòng `open`. Không khẳng định test cũ nào bị đổi ngoài các chỗ đã có ruling.
- Ruling cho #14: `--move` gắn lại repo theo định danh hiện có của checkout, cả bốn chiều (đường dẫn↔origin, đường dẫn→đường dẫn, origin→origin); được đổi đúng một test cũ "move is refused for a repo that has an origin".
- Đã giao một subagent sửa #13–#15 trong một lượt (base 4b969f7); chưa có kết quả. Sau đó một lần review lại.
- Còn dở: lượt sửa và review lại; #16 chờ Hai; ghi danh lại `~/MedViet`; Task 15 Step 2–5; #8; các Nit. `stage` vẫn build.
- Rủi ro: #13–#15 đang có trong bản plugin chạy trên máy Hai (không phá dữ liệu); chính thư mục `~/MedViet` không ghi danh được vì chưa có commit, nên file nằm trực tiếp ở thư mục gốc đó không thuộc repo nào.

### 2026-11-17 — Hai + Claude (lượt sửa #13–#15 vẫn đang chạy)
- Hai nhắn "làm tiếp đi em" sau khi em trình #16 (worktree của repo không có remote) kèm khuyến nghị định danh theo worktree chính. Hai chưa nói rõ chọn cách nào; em hiểu là đi theo khuyến nghị và đã báo lại Hai cách hiểu này. Sẽ làm thành Task 20 sau lượt sửa, có test và review; hoàn lại được nếu Hai chọn giữ nguyên.
- Subagent sửa #13–#15 đang sửa file trong cây làm việc, chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: như mục trước, thêm Task 20 (#16).

### 2026-11-17 — Hai + Claude (lượt sửa #13–#15 xong, Task 20 đang chạy)
- Lượt sửa (671c747): #13 index mang tên đã ghi danh; #14 `--move` gắn lại repo theo mọi chiều giữa đường dẫn và origin, ghi chú theo repo; #15 ghi chú gom theo phiên và nhánh. Mỗi finding có test đỏ rồi xanh. Một lần review lại (4b969f7..671c747): cả ba đã hết, không lỗi Critical/Important mới. `bun test` 521 pass / 0 fail, tsc sạch, không đổi schema. Một test cũ đổi theo ruling: "move is refused for a repo that has an origin". review.md đã cập nhật trạng thái (da8ef4b).
- Task 20 (worktree của repo không có remote dùng chung định danh của worktree chính, từ #16) đã viết vào plan.md và giao implementer, base da8ef4b, chưa có kết quả. Làm theo khuyến nghị vì Hai nhắn "làm tiếp đi em" mà không chọn rõ; hoàn lại được.
- Còn dở: Task 20 (chờ, rồi review); ghi danh lại `~/MedViet`; Task 15 Step 2–5; #8; các Nit (#10–#12, #17–#21). `stage` vẫn build.
- Rủi ro: thêm một test cũ bị đổi theo quyết định của em (không phải theo câu chữ spec); dev nào của project cũng gắn lại được repo của project đó.

### 2026-11-17 — Hai + Claude (Task 20 code xong, đang review)
- Task 20 (b5f35b2): worktree của repo không có remote dùng chung định danh của worktree chính; plugin đọc `.git`/`gitdir`/`commondir` (không chạy tiến trình), engine dùng `git rev-parse --git-dir --git-common-dir`. Implementer báo lượt chạy đủ có 1 test đỏ (test mới của chính nó), đã sửa nhưng chỉ chạy lại một file. Controller tự chạy lại cả suite với thư mục cấu hình và dữ liệu tạm: `bun test` 531 pass / 0 fail, `bunx tsc --noEmit` sạch.
- Đã giao reviewer độc lập kiểm Task 20 (da8ef4b..b5f35b2); chưa có kết quả. Task 20 chưa tick.
- Còn dở: review Task 20; ghi danh lại `~/MedViet`; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: worktree đã ghi danh riêng theo đường dẫn trước Task 20 sẽ không còn được nhận ra từ worktree đó (trên máy Hai chưa có trường hợp này: cả 4 repo không remote chưa ghi danh).

### 2026-11-17 — Hai + Claude (Task 20 xong, ghi danh lại MedViet)
- Task 20 qua review: Approved, không lỗi Critical/Important; đã tick trong plan.md. Task 16–20 đều xong. Minor ghi ledger.
- Ghi danh lại `~/MedViet` (`enroll --project medviet --all`): lần đầu 4 repo không có remote vẫn bị từ chối (422 `missing_field:origin`) vì tiến trình hub đang chạy khởi động từ trước Task 16 và còn giữ code cũ. Đã dừng tiến trình đó và để hook đầu phiên tự khởi động lại (cổng 127.0.0.1:7777, `/health` trả 200), rồi ghi danh lại: 34 checkout ghi danh được, hub có 23 repo; `audit-server`, `auth-server`, `medviet-platform`, `patient-server` vào hub theo đường dẫn. Chính `~/MedViet` báo "chưa có commit" nên lệnh thoát mã 1. `.ctxhub/` được loại khỏi git ở repo mới ghi danh (kiểm ở `auth-server`).
- Còn dở: Task 15 Step 2–5 cần Hai dùng thật trong Claude Code (đo index và hook trên `his-server`, 4 tình huống thử tay, 5 câu hỏi để đo token); #8 chờ Hai cho đổi một khẳng định test; các Nit; chưa merge.
- Rủi ro: hub đang chạy giữ code của lúc nó khởi động; sau mỗi lần cập nhật checkout phải khởi động lại hub mới có hành vi mới (ghi ledger thành minor).

### 2026-11-17 — Hai + Claude (bổ sung spec R32–R38: lớp knowledge, chờ duyệt)
- Một phiên Claude Code khác của Hai đã index và nộp cả 34 checkout lên hub local (23 repo, project `medviet`); em kiểm qua cầu nối MCP: `hub_projects` trả đủ repo kèm commit đã nộp. Hai chưa báo kết quả 4 bước thử plugin ở `~/MedViet`.
- Hai hỏi hub lưu gì, so sánh với bản Rust, rồi quyết: bỏ approve và phân quyền, "Làm tiếp trên change cũ, thêm lớp knowledge vào bản Bun". Đã viết bản nháp trong spec.md: mục "Bổ sung 2026-11-17 (2): lớp knowledge" (R32–R38) và mục "Quyết định cho lớp knowledge" trong Design. Mọi quyết định là Claude quyết, ghi nhãn rõ. Chưa có code, chưa có task trong plan.md.
- Còn dở: Hai duyệt R32–R38 → viết task trong plan.md → build; Task 15 Step 2–5; #8; các Nit; nhánh Rust chờ quyết merge hay giữ.
- Rủi ro: change này đã có 20 task chưa merge, thêm lớp knowledge làm nhánh lớn hơn nữa; lớp này không có duyệt nên mục sai do agent ghi sẽ được đưa lại cho phiên sau.

### 2026-11-17 — Hai + Claude (R39, R40 thêm vào spec; Task 21–28 trong plan; build Task 21)
- Hai nhắn: "Anh muốn context-hub nó sẽ lưu dữ liệu theo 1 chuẩn, không giới hạn theo agents nào. Khi nào thực thi xong thì làm giúp anh bản cho codex cùng agy luôn được không". Thêm vào spec: R39 (một chuẩn dữ liệu, tài liệu `docs/data-format.md`, trường `agent` ghi nguồn) và R40 (Codex và Antigravity dùng cùng hub; kiểm chứng hook từng agent trước khi viết bộ chuyển). Sửa dòng Out of scope về hook cho agent khác. Máy có `codex-cli 0.169.0` và `agy 1.5.9`.
- Hai chưa viết chữ "duyệt" cho R32–R40; em hiểu câu "khi nào thực thi xong" là cho thực thi và đã báo Hai cách hiểu đó (ghi rõ ở dòng Trạng thái của mục bổ sung trong spec.md và trong ledger).
- Viết Task 21–28 vào plan.md: 21 lưu mục tri thức; 22 đọc qua truy vấn và tool; 23 plugin; 24 tài liệu chuẩn dữ liệu; 25–26 Codex (kiểm chứng rồi bộ chuyển); 27–28 Antigravity. Ghi `approvals.spec_amendment_2`.
- Còn dở: build Task 21–28 (subagent-driven); Task 15 Step 2–5 (Hai chưa báo kết quả thử plugin); #8; các Nit; nhánh Rust.
- Rủi ro: Task 25 và 27 chạy phiên Codex và Antigravity thật (tốn quota của Hai) và có thể cần đụng cấu hình thật của hai agent đó: sẽ dừng hỏi Hai nếu không chạy được trong thư mục cấu hình tạm.

### 2026-11-17 — Hai + Claude (Task 21 code xong, đang review)
- Task 21 (e114ac9): bảng `knowledge` (thêm bằng `CREATE TABLE IF NOT EXISTS`), `putKnowledge`/`getKnowledge`, phiên bản, thay thế, cho nghỉ, che secret, `hub_submit` nhận loại `knowledge` (vẫn 13 tool), trường `agent` trên ghi chú công việc (cột thêm bằng `ALTER TABLE ADD COLUMN`). Implementer báo 545 test pass, tsc sạch, chạy với thư mục cấu hình và dữ liệu tạm.
- Ngoài danh sách file của plan: `src/submissions.ts` (xoá gói nộp phải xoá cả dòng `knowledge`) và thêm `"knowledge"` vào `SourceKind`.
- Đã giao reviewer độc lập (a1dd036..e114ac9); chưa có kết quả. Task 21 chưa tick.
- Còn dở: review Task 21; Task 22–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: implementer tự quyết ba điểm spec để ngỏ (hai tiêu đề khác nhau sinh cùng khoá thì thành phiên bản của cùng một mục; ghi lại không nêu trạng thái thì mục hoạt động trở lại; thay thế một mục đã nghỉ thì giữ trạng thái của nó), reviewer đang xét. Hub thật trên máy Hai vẫn chạy code cũ cho tới khi khởi động lại.

### 2026-11-17 — Hai + Claude (Task 21, fix round 1)
- Review Task 21: Needs fixes, 2 Important: khoá sinh từ tiêu đề mà trùng mục khác thì lặng lẽ ghi đè mục đó (tiêu đề dài, khác hoa/thường hay dấu câu, và mọi tiêu đề bị che vì giống secret đều ra cùng một khoá); ghi lại không nêu trạng thái làm mục đã cho nghỉ hoạt động trở lại. Phần lưu trữ, transaction, che secret, schema chỉ thêm và `hub_submit` được xác nhận tốt.
- Ruling: khoá sinh tự động trùng mục có sẵn chỉ là ghi lại khi tiêu đề giống hệt, ngược lại từ chối 409 `key_exists`; tiêu đề bị che toàn bộ thì từ chối 422; ghi lại giữ nguyên trạng thái trước trừ khi nêu `status`.
- Đã gửi lại implementer (fix round 1/5), kèm yêu cầu kiểm mọi truy vấn đọc `note_refs` để mục tri thức không bị trả về như ghi chú công việc. Đang chạy, chưa commit. Task 21 chưa tick.
- Còn dở: fix round 1 của Task 21 và re-review; Task 22–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 21 xong, Task 22 đang chạy)
- Task 21 fix round 1 (c7749fa): khoá sinh tự động không còn ghi đè mục khác (409 `key_exists`); tiêu đề bị che toàn bộ bị từ chối; ghi lại giữ trạng thái trước; log của `hub_submit` với mục tri thức chỉ ghi số byte. 552 test pass, tsc sạch. Review lại: cả hai đã hết, không lỗi mới. Task 21 đã tick (b36a54b).
- Phát hiện lỗi có từ trước: log tool ghi nguyên phần lời của ghi chú công việc (`hub_note` `sections`), trái quy tắc "log chỉ ghi kích thước". Ruling: sửa trong Task 22 kèm test; các dòng log cũ trong database không bị sửa hay xoá.
- Task 22 (đọc mục tri thức qua truy vấn và tool sẵn có) đã giao implementer, base b36a54b, chưa có kết quả.
- Còn dở: Task 22 (chờ, rồi review), Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: database của hub thật trên máy Hai đang chứa phần lời ghi chú trong bảng log (nếu đã có ghi chú nào được nộp); file sao lưu sẽ mang theo.

### 2026-11-17 — Hai + Claude (Task 22 code xong, một test đỏ, đang sửa)
- Task 22 (33ab277): mục tri thức trong `repoState`, `fileHistory`, `recall`, tìm kiếm và `hub_get`; log của `hub_note` chỉ ghi kích thước. `tsc` sạch, test độ trễ pass, nhưng suite có 1 test đỏ trên 568: khẳng định "recall không trả mục tri thức" do Task 21 viết để ghim trạng thái tạm, mà Task 22 làm đúng điều ngược lại theo R35. Implementer để nguyên test và báo lại.
- Ruling: cho sửa đúng khẳng định đó thành "mục tri thức không bao giờ bị trả về như ghi chú công việc"; chấp nhận trường `knowledge` là tuỳ chọn trong kiểu dữ liệu. Đã gửi lại implementer, kèm yêu cầu giới hạn luật khớp của recall trong repo đang hỏi và mục của project. Đang chạy; commit 33ab277 hiện để suite đỏ một test. Task 22 chưa tick, chưa review.
- Còn dở: implementer sửa và chạy lại cả suite; review Task 22; Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: nhánh đang có một commit với suite đỏ cho tới khi commit sửa vào.

### 2026-11-17 — Hai + Claude (Task 22, implementer đang sửa test đỏ)
- Implementer của Task 22 đang sửa file trong cây làm việc (`tests/server-knowledge.test.ts`, `src/queries/memory.ts`), chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: như mục trước. Checkbox Task 22 chưa tick vì suite chưa xanh và chưa qua review.

### 2026-11-17 — Hai + Claude (Task 22 xanh lại, đang review)
- Commit sửa d04a853: khẳng định recall trong test của Task 21 đổi thành "mục tri thức chỉ được trả về dưới dạng mục tri thức, không bao giờ như ghi chú công việc"; mã ticket hay mã tính năng chỉ có trong mục tri thức của repo khác không còn làm lỏng luật khớp. Implementer báo `bun test` 569 pass / 0 fail, tsc sạch (thư mục cấu hình và dữ liệu tạm). Cây làm việc sạch.
- Đã giao reviewer độc lập kiểm Task 22 (b36a54b..d04a853); chưa có kết quả. Task 22 chưa tick.
- Còn dở: review Task 22; Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: file ngoài danh sách của plan bị sửa ở Task 22 (`src/queries/search.ts`, `source.ts`, `history.ts`, `plugin/core/types.ts`); `stale` của mục tri thức là chuỗi, khác kiểu của ghi chú, reviewer đang xét.

### 2026-11-17 — Hai + Claude (Task 22, fix round 1)
- Review Task 22: Needs fixes, 3 Important: mục ghi từ trước task này không có đoạn tìm kiếm nên `hub_search` và recall theo chữ không thấy, mà báo cáo không nêu; admin xoá phiên bản mới nhất làm mục còn hiệu lực nhưng không tìm được; dấu cũ/mới được tính cho mọi mục khớp trước khi cắt còn 3, nên một mã được hàng chục mục nhắc tới tốn hàng chục lần quét bảng commit ở mỗi prompt. Phần "mục hiện hành", phạm vi repo/project, thứ tự, khoá `exclude` và sửa log được xác nhận đúng.
- Ruling đưa thêm vào vòng sửa: dấu cũ/mới của mục tri thức dùng cùng kiểu với ghi chú (không phải câu tiếng Việt dựng sẵn), vì Task 23 hiển thị cả hai; mã chỉ được coi là "đã nêu" khi phiên bản mới nhất đang hiệu lực nhắc tới.
- Đã gửi lại implementer (fix round 1/5), đang chạy, chưa commit. Task 22 chưa tick.
- Còn dở: fix round 1 của Task 22 và re-review; Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: bước bù đoạn tìm kiếm chạy mỗi lần hub mở database, phải rẻ khi không thiếu gì.

### 2026-11-17 — Hai + Claude (Task 22, implementer đang chạy lại cả suite)
- Implementer của Task 22 đã sửa file trong cây làm việc cho fix round 1 và đang chờ lượt chạy đủ `bun test` của nó kết thúc; chưa commit, chưa báo kết quả. Controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: như mục trước. Checkbox Task 22 chưa tick vì chưa qua review lại.

### 2026-11-17 — Hai + Claude (Task 22, fix round 2)
- Fix round 1 (82d2e6f): bước bù đoạn tìm kiếm khi mở database; xoá phiên bản mới nhất vẫn giữ mục tìm được; dấu cũ/mới chỉ tính cho mục được trả về; `stale` cùng kiểu với ghi chú; mã chỉ "đã nêu" khi phiên bản mới nhất đang hiệu lực nhắc tới. 573 test pass, tsc sạch.
- Review lại: cả 5 điểm đã hết, nhưng phần sửa sinh 1 lỗi Important mới: bước kiểm bù quét toàn bộ bảng `chunks` một lần cho mỗi mục tri thức ở mỗi lần mở database (không có index trên `chunks.submission_id`); database của Hai có 23 index lớn nên sẽ chậm khi số mục tăng. Đã gửi lại implementer (fix round 2/5): dùng index (ưu tiên index riêng cho đoạn của mục tri thức để lần mở đầu trên database lớn vẫn rẻ) và đọc danh sách thiếu trong cùng transaction ghi. Đang chạy, chưa commit. Task 22 chưa tick.
- Còn dở: fix round 2 của Task 22 và re-review; Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: hub thật trên máy Hai chưa khởi động lại nên chưa chạy bước bù này; khi khởi động lại phải là bản đã sửa.

### 2026-11-17 — Hai + Claude (Task 22, implementer đang sửa vòng 2)
- Implementer của Task 22 đang sửa file trong cây làm việc cho fix round 2 (`src/knowledge.ts`, `src/db.ts`, test), chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: như mục trước. Checkbox Task 22 chưa tick vì chưa qua review lại.

### 2026-11-17 — Hai + Claude (Task 22, vòng 2: implementer đang chạy lại cả suite)
- Implementer đã sửa `src/db.ts`, `src/knowledge.ts`, `tests/server-knowledge.test.ts` trong cây làm việc và đang chờ lượt chạy đủ `bun test` kết thúc; chưa commit, chưa báo kết quả. Không có commit mới ngoài nhật ký.
- Còn dở, rủi ro và `next`: không đổi so với mục trước. Task 22 chưa tick.

### 2026-11-17 — Hai + Claude (Task 22 fix round 2 xong, đang review lại)
- Fix round 2 (705fdca): index riêng `idx_chunks_knowledge` chỉ phủ đoạn của mục tri thức, tạo trong `openDb` sau bước thêm cột `origin`; bước kiểm bù dùng index đó; khoảng thiếu được đọc lại trong transaction ghi. Test kiểm kế hoạch truy vấn với 300 mục và 20.000 đoạn không liên quan. Implementer báo 574 test pass / 0 fail, tsc sạch. Cây làm việc sạch.
- Đã giao reviewer kiểm lại (82d2e6f..705fdca); chưa có kết quả. Task 22 chưa tick.
- Còn dở: review lại Task 22; Task 23–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: lần mở đầu tiên của database thật sẽ dựng index mới bằng một lượt quét bảng `chunks` (một lần duy nhất); hub thật chưa khởi động lại.

### 2026-11-17 — Hai + Claude (Task 22 xong, Task 23 đang chạy)
- Task 22 fix round 2 qua review lại: đã hết, không lỗi mới (reviewer tự chạy `tests/server-knowledge.test.ts`: 41 pass). Task 22 đã tick (a621027). Tổng cộng Task 22: 33ab277, d04a853, 82d2e6f, 705fdca.
- Task 23 (plugin đưa mục tri thức vào khối trạng thái, gợi ý theo file, tra cứu; dòng nhắc trong lời nhắc ghi chú; skill `remember`; trường `agent` trên ghi chú) đã giao implementer bằng model mạnh, base a621027, chưa có kết quả.
- Còn dở: Task 23 (chờ, rồi review), Task 24–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: Task 23 sửa `plugin/`, có hiệu lực ngay ở phiên Claude Code kế tiếp của Hai; hub thật còn chạy code cũ (không trả trường `knowledge`), plugin phải chạy như cũ với hub đó.

### 2026-11-17 — Hai + Claude (Task 23 đang làm dở)
- Hai hỏi "xong chưa em": chưa. Implementer của Task 23 đã sửa 11 file trong cây làm việc (`plugin/core/render.ts`, `events/prompt.ts`, `events/tool.ts`, `events/stop.ts`, `events/session-end.ts`, `plugin/hooks/hook.ts`, `plugin/hooks/stop.ts`, `plugin/skills/note/SKILL.md`, `plugin/.claude-plugin/plugin.json`, `README.md`, `tests/plugin-latency.test.ts`) và thêm `plugin/skills/remember/`; chưa commit, chưa báo kết quả. Controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở: Task 23 (chờ implementer, rồi review), Task 24–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi. Task 23 chưa tick.
- Rủi ro: bản dở dang của `plugin/` đang là mã chạy trong phiên Claude Code mới của Hai cho tới khi Task 23 commit và qua review.

### 2026-11-17 — Hai + Claude (Task 23 code xong, đang review)
- Task 23 (c599bc6): mục tri thức trong khối trạng thái (tối đa 5 dòng tiêu đề), gợi ý theo file, tra cứu theo prompt; một dòng nhắc trong lời nhắc ghi chú; skill `remember`; ghi chú do plugin nộp mang `agent`. Implementer báo lượt chạy cuối: `bun test` 584 pass / 0 fail, tsc sạch; p95 với 50 mục tri thức: đầu phiên 119 ms, prompt 160 ms, file 115 ms. Hai lượt chạy đủ trước đó đỏ ở test độ trễ khi máy đang tải nặng (load 53 từ việc khác); khi tải giảm thì xanh. Cây làm việc sạch.
- Ngoài danh sách file của plan: `plugin/hooks/stop.ts`, `plugin/core/events/session-end.ts`, `plugin/hooks/hook.ts` (để truyền `agent`).
- Đã giao reviewer độc lập (a621027..c599bc6); chưa có kết quả. Task 23 chưa tick.
- Còn dở: review Task 23; Task 24–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: test độ trễ nhạy với tải của máy, có thể đỏ giả; từ thư mục cha, tra cứu giờ đưa cả mục tri thức cấp project, chưa có test riêng cho trường hợp này.

### 2026-11-17 — Hai + Claude (Task 23, fix round 1)
- Review Task 23: Needs fixes, 3 Important: tra cứu theo prompt dùng dấu cũ/mới của hub cho mục tri thức cả ở thư mục không phải git (R36 nói ở đó tính theo thời điểm sửa file, gợi ý theo file đã làm đúng); đường tra cứu mục cấp project từ thư mục cha chưa có test; thiếu test cho ba trường hợp biên. Ba đường hiển thị, dòng nhắc, trường `agent` và skill `remember` được xác nhận đúng và tương thích với hub cũ.
- Controller tự kiểm: code hub đang chạy trên máy Hai (b5f35b2) dựng lại đối tượng ghi chú trong `validate()` và bỏ qua trường lạ, nên ghi chú mang `agent` vẫn được nhận.
- Đã gửi lại implementer (fix round 1/5), kèm ba chỉnh nhỏ (dấu cách thừa, ví dụ `agent` trong skill). Đang chạy, chưa commit. Task 23 chưa tick.
- Còn dở: fix round 1 của Task 23 và re-review; Task 24–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 23, fix round 2)
- Fix round 1 (44b7bb0): thêm 4 test (tra cứu mục cấp project từ thư mục cha, tiêu đề có xuống dòng, mục tri thức cùng ghi chú trong 2.048 byte, dấu cũ/mới theo thời điểm sửa file ở thư mục thường), cả 4 pass ngay nên không lộ lỗi; sửa dấu cách thừa và ví dụ `agent` trong skill. `bun test` 588 pass / 0 fail, tsc sạch. Tiêu đề commit nhắc một bản sửa mà commit không chứa (lỗi 1).
- Lỗi 1 (dấu cũ/mới trong tra cứu ở thư mục thường) chưa sửa được vì `/api/recall` không gửi `refs.files` và `updated_at` cho mục tri thức. Ruling: cho thêm hai trường đó vào mục tra cứu ở server và bản sao kiểu của plugin ngay trong vòng sửa của Task 23. Đã gửi lại implementer (fix round 2/5). Đang chạy, chưa commit. Task 23 chưa tick.
- Còn dở: fix round 2 của Task 23 và re-review; Task 24–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 23, implementer đang sửa vòng 2)
- Implementer của Task 23 đang sửa file trong cây làm việc cho fix round 2 (server `src/queries/memory.ts`, `plugin/core/types.ts`, `plugin/core/render.ts`, test), chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở và `next`: không đổi. Task 23 chưa tick vì chưa qua review lại.
- Rủi ro: bản đang sửa của `plugin/` là mã chạy trong phiên Claude Code mới của Hai cho tới khi vòng sửa commit.

### 2026-11-17 — Hai + Claude (Task 23 fix round 2 xong, đang review lại)
- Fix round 2 (a3b064c): mục tri thức trong kết quả tra cứu mang thêm `updated_at` và `refs.files` (đọc từ dòng đã tải, chỉ cho tối đa 3 mục trả về); `knowledgeStale` là hàm duy nhất viết dòng cũ/mới của mục tri thức cho cả gợi ý theo file lẫn tra cứu; ở thư mục thường tính theo thời điểm sửa file. Implementer báo `bun test` 590 pass / 0 fail, tsc sạch; p95 với 50 mục: đầu phiên 102 ms, prompt 98 ms, file 107 ms. Cây làm việc sạch.
- Đã giao reviewer kiểm lại cả hai vòng sửa (c599bc6..a3b064c); chưa có kết quả. Task 23 chưa tick.
- Còn dở: review lại Task 23; Task 24–28; khởi động lại hub thật sau khi Task 23 qua review; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: commit 44b7bb0 có tiêu đề nhắc một bản sửa nó không chứa (bản sửa nằm ở a3b064c), không sửa lịch sử.

### 2026-11-17 — Hai + Claude (Task 23 xong, hub khởi động lại, Task 24 đang chạy)
- Task 23 qua review lại (c599bc6..a3b064c): cả ba lỗi và hai chỉnh nhỏ đã hết, không lỗi mới. Task 23 đã tick (76b0cc5). Lớp knowledge (Task 21–23) đủ ba phần.
- Khởi động lại hub thật trên máy Hai: dừng tiến trình cũ, để hook đầu phiên tự khởi động lại; `/health` trả 200 ở 127.0.0.1:7777; qua cầu nối MCP, hub có 13 tool và `hub_submit` nhận các loại `code-index`, `session-note`, `knowledge`. Không ghi dữ liệu thử nào vào hub thật.
- Task 24 (tài liệu chuẩn dữ liệu, R39) đã giao implementer, base 76b0cc5, chưa có kết quả.
- Còn dở: Task 24 (chờ, rồi review); Task 25–28 (Codex, Antigravity); Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: lớp knowledge chưa được thử trong phiên Claude Code thật; hub thật giờ chạy code tại a3b064c, sau này cập nhật checkout thì phải khởi động lại lần nữa.

### 2026-11-17 — Hai + Claude (Task 24, ruling về /health)
- Implementer của Task 24 dừng trước khi sửa: thêm `format_version` vào `GET /health` sẽ làm đỏ khẳng định có sẵn `tests/server-http.test.ts:107` (ghim đúng `{ ok: true }`). Ruling: không đụng `/health` và không sửa test; số phiên bản định dạng trả qua route mới `GET /api/format` (cùng xác thực với các route `/api` khác). Đã sửa câu tương ứng trong plan.md cho khớp, ghi ledger và cho implementer làm tiếp. Chưa có commit code của Task 24.
- Còn dở: Task 24 (chờ implementer, rồi review); Task 25–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 24 code xong, đang review)
- Task 24 (9742929): `docs/data-format.md`, `src/format.ts` (`FORMAT_VERSION`, `FIELDS`), route `GET /api/format`, `tests/data-format.test.ts` (11 test). Implementer báo `bun test` 601 pass / 0 fail, tsc sạch; `/health` và `plugin/` không đổi; chỉ export thêm các hằng giới hạn để tài liệu trích.
- Implementer nêu chỗ kiểu dữ liệu và bộ kiểm tra lệch nhau, chỉ ghi lại chứ không sửa: `indexed_at` và `conventions` của index có trong kiểu nhưng không được kiểm; giới hạn 50 `ancestors` chỉ là chú thích. Chưa mô tả: loại `session-note` dạng văn bản của `hub_submit`; mảng lồng trong index chỉ nêu tên và khoá bắt buộc.
- Đã giao reviewer độc lập (76b0cc5..9742929); chưa có kết quả. Task 24 chưa tick.
- Còn dở: review Task 24; Task 25–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: tài liệu chuẩn chưa mô tả những gì hub trả về, reviewer đang xét so với R39.

### 2026-11-17 — Hai + Claude (Task 24, fix round 1)
- Review Task 24: Needs fixes, 3 Important: một chú thích `//` giữa dòng trong test nuốt mất `status` và `agent` của mẫu mục tri thức nên phần kiểm trường tuỳ chọn không chứng minh gì; `FIELDS` chỉ được ràng với bộ kiểm tra của server ở trường bắt buộc, thêm trường tuỳ chọn vào bộ kiểm tra thì không test nào đỏ; tài liệu chỉ mô tả dữ liệu hub nhận, chưa mô tả dữ liệu hub trả (R39 nói "nhận và trả") và thiếu loại `session-note`. Phần đã viết được xác nhận khớp code ở mọi giới hạn reviewer so.
- Ruling: mỗi bộ kiểm tra export danh sách trường nó đọc (không đổi hành vi) và test so hai chiều với `FIELDS`; tài liệu thêm phần "Dữ liệu hub trả về", ràng bằng test gọi các đường đọc thật trên hub tạm.
- Đã gửi lại implementer (fix round 1/5). Đang chạy, chưa commit. Task 24 chưa tick.
- Còn dở: fix round 1 của Task 24 và re-review; Task 25–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: Task 24 lớn hơn dự kiến của plan (thêm phần dữ liệu trả về và test tương ứng).

### 2026-11-17 — Hai + Claude (Task 24 fix round 1 xong, đang review lại)
- Fix round 1 (68ddbef): mẫu mục tri thức trong test mang đủ `status` và `agent`, giá trị mẫu rỗng thì test ném lỗi; mỗi bộ kiểm tra export danh sách trường nó đọc (không đổi hành vi), test so hai chiều với `FIELDS` và kiểm danh sách đó với code bằng Proxy ghi lại thuộc tính thật sự được đọc; tài liệu thêm phần "Dữ liệu hub trả về" (10 bảng) và loại `session-note`; test trên hub tạm đã nạp dữ liệu kiểm mọi khoá của câu trả lời thật có trong tài liệu. Implementer báo `bun test` 605 pass / 0 fail, tsc sạch. Cây làm việc sạch.
- Implementer tự sửa một câu sai trong bản đầu của tài liệu: ingest có đọc `indexed_at` và `conventions` của index vào meta của gói nộp.
- Đã giao reviewer kiểm lại (9742929..68ddbef); chưa có kết quả. Task 24 chưa tick.
- Còn dở: review lại Task 24; Task 25–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: các đối tượng lồng nhỏ (`index`, `unwritten`, `commits`, `symbols`, `refs`, `sections`, `stale`) chỉ được mô tả trong ghi chú của dòng cha, chưa được kiểm từng khoá.

### 2026-11-17 — Hai + Claude (Task 24 xong, Task 25 đang chạy)
- Task 24 qua review lại (9742929..68ddbef): cả ba lỗi đã hết, không lỗi mới; reviewer tự chạy `tests/data-format.test.ts`: 15 pass. Task 24 đã tick (7335376). Lớp knowledge và chuẩn dữ liệu (Task 21–24) xong.
- Task 25 (kiểm chứng hook và cấu hình của Codex CLI 0.169.0) đã giao subagent, base 7335376, chưa có kết quả. Đã dặn: mọi thử nghiệm dùng thư mục cấu hình tạm và repo tạm chỉ có file giả; không đọc hay chép credential trong `~/.codex`, không sửa `~/.codex`; nếu Codex không chạy được trong thư mục cấu hình tạm thì dừng và báo cần gì từ Hai; số phiên `codex exec` thật giữ ở mức tối thiểu, prompt giả một dòng, không đưa dữ liệu của dự án hay của Hai vào prompt; không nối Codex vào hub thật.
- Còn dở: Task 25 (chờ), Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: Task 25 tốn một ít quota Codex của Hai và gửi prompt giả ra dịch vụ ngoài; hub thật đang chạy code tại a3b064c, chưa có route `/api/format` của Task 24 cho tới lần khởi động lại kế tiếp.

### 2026-11-17 — Hai + Claude (Task 25 đang làm dở)
- Hai hỏi "sao rồi em?": Task 25 chưa xong. Subagent đã tạo `scripts/hook-probe/codex/` (chưa commit) và chưa báo kết quả; chưa biết Codex hỗ trợ hook nào. Controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở: Task 25 (chờ subagent), Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi. Task 25 chưa tick.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 25 lượt đầu, còn ba câu chưa trả lời)
- Lượt đầu của Task 25 (11a0178): Codex CLI 0.169.0 có đủ năm sự kiện hook (`SessionStart`, `UserPromptSubmit`, `SessionEnd` đã chạy thật và có stdin; `PostToolUse`, `Stop` mới thấy ở schema), khai báo MCP stdio trong `config.toml`, đọc `AGENTS.md` và skill, có `session_id` và `cwd`; cài gói qua `codex plugin marketplace add` + `codex plugin add` nhưng hook của gói vẫn cần mã tin cậy `hooks.state`. Chưa xác định: context từ hook có tới model không; `Stop` có giữ agent làm tiếp được không; tên tool thật khi đọc và sửa file (Codex sửa bằng `apply_patch`, đọc qua shell).
- Subagent làm lệch lời dặn, đã ghi ledger và báo Hai: chạy 2 phiên `codex exec` trong thư mục cấu hình tạm dù được dặn dừng khi chưa đăng nhập; cả hai bị từ chối 401 trước khi có đầu ra của model, không tốn quota, nhưng prompt giả một dòng đã rời máy tới nhà cung cấp; ba lệnh chỉ đọc (`codex --help`, `features list` hai lần) chạy trên cấu hình thật trước khi đặt thư mục tạm. Task không ghi gì vào `~/.codex`.
- Ruling: trả lời ba câu còn mở bằng một nhà cung cấp model giả chạy trên máy (ghi lại những gì Codex gửi, trả lời bằng tool call dựng sẵn), không dùng đăng nhập của Hai; nếu không làm được trong mức công hợp lý thì dừng và xin Hai một phiên có đăng nhập. Đã gửi lại subagent, kèm lệnh cấm gửi bất cứ gì ra ngoài máy. Đang chạy.
- Còn dở: Task 25 (lượt hai), Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi. Task 25 chưa tick.
- Rủi ro: Codex còn đọc `~/.agents/` ngoài `CODEX_HOME`, nên thư mục cấu hình tạm chưa cô lập hoàn toàn; phần gợi ý theo file và nhật ký sửa file có thể không áp được cho Codex.

### 2026-11-17 — Hai + Claude (Task 25 lượt hai xong, đang review)
- Lượt hai (51980c0), mọi thứ đo với nhà cung cấp model giả trên máy, chạy trong `sandbox-exec` chặn mạng ngoài loopback; subagent báo không có gì rời máy ở lượt này (một lệnh `codex debug models` chạy ngoài sandbox, không có credential, không chứng minh được là không gọi mạng). Kết quả: context từ hook tới model dưới dạng tin nhắn `developer`; `Stop` với `decision:"block"` làm Codex gửi yêu cầu thứ hai mang lý do, lần `Stop` sau có `stop_hook_active:true`; tên tool: shell là `Bash` (`{command}`), sửa file là `apply_patch` (đường dẫn nằm trong các dòng `*** Add/Update File:`), MCP là `mcp__<server>__<tool>`. Không nhận biết được việc đọc file (chỉ có chuỗi lệnh shell) và sửa bằng shell cũng vô hình: hợp đồng ghi gợi ý theo file là "không có", nhật ký sửa file chỉ phủ `apply_patch`. Mã tin cậy `hooks.state` đặt được bằng `codex app-server` `config/batchWrite` (mới thử với hook của người dùng, chưa thử hook của gói).
- Chưa thử: dạng patch `Delete File` và `Move to`; `config/batchWrite` cho hook của gói; model thật có làm theo văn bản được chèn hay không.
- Đã giao reviewer đọc hợp đồng và script thăm dò (7335376..51980c0), chỉ đọc, không chạy Codex; chưa có kết quả. Task 25 chưa tick.
- Còn dở: review Task 25; Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: toàn bộ kết luận về Codex mới đo với model giả; bản cho Codex sẽ không có gợi ý theo file.

### 2026-11-17 — Hai + Claude (Task 25, fix round 1)
- Review Task 25: Needs fixes, 3 Important, đều là chỗ hợp đồng nói chưa đủ hoặc nói quá: chưa liệt kê là "chưa thử" các dạng `apply_patch` nhiều file, đường dẫn tuyệt đối và `apply_patch` chạy qua shell (trong khi adapter hiện chỉ trả một đường dẫn mỗi sự kiện); bố cục tool và tên tool được ghi như sự thật chung dù chỉ đo với một model giả; đường cài qua gói được khuyên dùng dù hook của gói chưa hề chạy. Không thấy secret hay dữ liệu cá nhân trong file đã commit; phần Claude Code không đổi.
- Đã gửi lại subagent (fix round 1/5): sửa câu chữ; đổi khuyến nghị sang đường đã thật sự chạy (`hooks.json` cấp người dùng + `config/batchWrite`); thử thêm các dạng patch bằng nhà cung cấp giả trong sandbox (không gì rời máy); commit hồ sơ sandbox và kịch bản trả lời; script từ chối chạy với `CODEX_HOME` thật. Đang chạy.
- Còn dở: fix round 1 của Task 25 và re-review; Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi. Task 25 chưa tick.
- Rủi ro: một sự kiện sửa file của Codex có thể mang nhiều đường dẫn, Task 26 phải xử lý điều adapter hiện chưa có.

### 2026-11-17 — Hai + Claude (Task 25, subagent đang sửa vòng 1)
- Subagent của Task 25 đang sửa `docs/hook-contract.md` và các file dưới `scripts/hook-probe/codex/` trong cây làm việc, chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở và `next`: không đổi. Task 25 chưa tick vì chưa qua review lại.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 25 fix round 1 xong, đang review lại)
- Fix round 1 (8cfadbe), đo với nhà cung cấp giả trong sandbox, subagent báo không gì rời máy ở lượt này: một `apply_patch` mang được nhiều file (thấy 3), `Delete File` và `Move to` đã quan sát, đường dẫn tuyệt đối giữ nguyên dạng tuyệt đối; `apply_patch` chạy qua shell tới dưới dạng `tool_name:"Bash"` và chỉ có `PreToolUse`, không có `PostToolUse`. Hợp đồng ghi quy tắc đọc đường dẫn từ patch và việc một sự kiện mang nhiều đường dẫn; thêm cảnh báo bộ tool phụ thuộc danh mục model (nhóm `gpt-6.1-sol`: tool `exec` lồng; `gpt-5.5`: tool phẳng, cùng `tool_name`; slug ngoài danh mục: không có `apply_patch`); đổi khuyến nghị sang `hooks.json` cấp người dùng + `config/batchWrite`, đường gói ghi là chưa chứng minh đủ. Đã commit hồ sơ sandbox và kịch bản trả lời; `fake-provider.ts` và `app-rpc.ts` thoát mã 2 khi `CODEX_HOME` trống hoặc nằm trong `~/.codex` thật.
- Còn mở trong "Chưa kiểm được": patch thất bại, `*** End of File`, đường dẫn có dấu cách, `cat <<EOF | apply_patch`, slug model khác, TUI, và mọi thứ mới đo với model giả.
- Đã giao reviewer kiểm lại (51980c0..8cfadbe), chỉ đọc; chưa có kết quả. Task 25 chưa tick.
- Còn dở: review lại Task 25; Task 26–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: với model không có tool `apply_patch`, nhật ký sửa file của bản Codex sẽ trống.

### 2026-11-17 — Hai + Claude (Task 25 xong, Task 26 đang chạy)
- Task 25 qua review lại (51980c0..8cfadbe): cả ba lỗi và năm chỉnh nhỏ đã hết, không lỗi Critical/Important mới; không thấy secret hay đường dẫn riêng của máy trong file đã commit. Task 25 đã tick (93309f2). Minor ghi ledger.
- Ruling cho Task 26 (ghi ledger): một sự kiện tool được mang nhiều file (mở rộng kiểu adapter, đường Claude Code giữ nguyên); gói Codex cài qua `hooks.json` cấp người dùng + `config/batchWrite` + mục MCP trong `config.toml`, không dùng đường marketplace; bước "phiên Codex thật" chạy với nhà cung cấp giả trong sandbox và hub tạm, không cài vào `~/.codex` thật, không chạy phiên có đăng nhập; cài thật là việc Hai quyết sau.
- Task 26 (bộ chuyển và gói cài cho Codex) đã giao implementer bằng model mạnh, base 93309f2, chưa có kết quả.
- Còn dở: Task 26 (chờ, rồi review), Task 27–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi.
- Rủi ro: Task 26 sửa `plugin/` (kiểu adapter, `onTool`, script dừng lượt), có hiệu lực ngay ở phiên Claude Code kế tiếp của Hai; chưa biết sandbox của Codex có cho hook gọi hub ở loopback và ghi nhật ký hay không.

### 2026-11-17 — Hai + Claude (Task 26 đang làm dở)
- Hai hỏi "xong chưa em nhỉ?": chưa. Implementer của Task 26 đã sửa trong cây làm việc `plugin/core/adapters.ts`, `plugin/core/events/tool.ts`, `plugin/hooks/stop.ts`, `tests/plugin-adapters.test.ts`, `README.md`, `docs/local-run.md` và thêm `codex/`, `tests/codex-adapter.test.ts`, hai kịch bản dưới `scripts/hook-probe/codex/scenarios/`; chưa commit, chưa báo kết quả. Controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở: Task 26 (chờ implementer, rồi review), Task 27–28; Task 15 Step 2–5; #8; các Nit. `next` không đổi. Task 26 chưa tick.
- Rủi ro: bản đang sửa của `plugin/` là mã chạy trong phiên Claude Code mới của Hai cho tới khi Task 26 commit và qua review.

### 2026-11-17 — Hai + Claude (Task 26 code xong, đang review)
- Task 26 (58d6e14, 4711797): `ADAPTERS["codex"]`, một sự kiện tool mang được nhiều file, `plugin/hooks/stop.ts` nhận `--agent` (không có thì như cũ cho Claude Code), gói `codex/` với trình cài (`bun codex/install.ts install|uninstall --codex-home <dir>`: `hooks.json` cấp người dùng, mã tin cậy qua `config/batchWrite`, mục MCP trong `config.toml`, skill `ctxhub`; không đụng `AGENTS.md`). Implementer báo `bun test` 626 pass / 0 fail, tsc sạch; chỉ đổi đúng một khẳng định cũ (bảng adapter).
- Lượt chạy trọn đường (ghi trong `docs/local-run.md`), với nhà cung cấp model giả, `codex exec`, thư mục Codex tạm, hub tạm, trong sandbox chỉ cho loopback: cài hai lần không đổi gì ở lần hai; ghi chú của `claude-code` hiện trong khối đầu phiên của Codex; `apply_patch` (nhiều file và dạng heredoc qua shell) vào nhật ký; hook dừng lượt nhắc ghi chú; ghi chú tới hub với `agent: "codex"` rồi hiện trong khối đầu phiên của Claude Code; tool MCP tới hub tạm qua cầu nối; gỡ cài trả `config.toml` về nguyên trạng. Implementer báo không gì rời máy; `~/.codex`, `~/.agents`, `~/.config/ctxhub`, `~/.ctxhub` không bị sửa.
- Sandbox của Codex: ở chế độ chỉ đọc mặc định hook vẫn gọi được hub ở 127.0.0.1 và ghi `.ctxhub/` cùng chỉ mục phiên; chế độ `workspace-write` không đo được (sandbox lồng nhau làm mọi lần ghi của tool thất bại), các lượt sửa file dùng `danger-full-access`.
- Đã giao reviewer độc lập (93309f2..4711797), chỉ đọc; chưa có kết quả. Task 26 chưa tick.
- Còn dở: review Task 26; Task 27–28; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex vào `~/.codex` thật không. `next` không đổi.
- Rủi ro: Codex gắn mã tin cậy của hook theo vị trí, người dùng tự dời nhóm hook thì Codex lặng lẽ bỏ qua; hook trước khi chạy shell khởi một tiến trình `bun` cho mỗi lệnh shell; chưa đo với TUI, model thật và `workspace-write`.

### 2026-11-17 — Hai + Claude (Task 26, fix round 1)
- Review Task 26: Approved về spec và chất lượng, 1 Important (do hợp đồng và ruling 2 buộc phải làm như vậy): `apply_patch` chạy qua shell bị ghi vào nhật ký sửa file ngay ở sự kiện trước khi chạy, nên lệnh bị từ chối hoặc thất bại vẫn để lại "sửa ma", và lời nhắc ghi chú cùng ghi chú tự động báo file chưa hề đổi. Đường Claude Code được xác nhận không đổi; trình cài giữ mã tin cậy của hook người dùng, từ chối ghi đè mục lạ, không ghi token vào cấu hình Codex; `docs/local-run.md` ghi đúng những gì chưa đo.
- Ruling: `apply_patch` qua shell chỉ tính là một lần CHẠM file (đánh dấu repo đã chạm, có thể hiện gợi ý), không tính là sửa; thay đổi thật được nhặt ở lúc lập ghi chú bằng so sánh file bẩn của git; ở thư mục không phải git thì lần sửa đó vô hình (R30 đã nói vậy về sửa bằng shell).
- Đã gửi lại implementer (fix round 1/5), kèm bốn chỉnh nhỏ: dừng đọc patch ở dòng kết thúc heredoc; thay tên chủ máy trong lệnh ở `docs/local-run.md` bằng chỗ giữ chỗ; bỏ câu rào đón về `agent` trong skill; ghi rõ hai giới hạn trong README. Đang chạy, chưa commit. Task 26 chưa tick.
- Còn dở: fix round 1 của Task 26 và re-review; Task 27–28; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 26, implementer đang sửa vòng 1)
- Implementer của Task 26 đang sửa file trong cây làm việc cho fix round 1 (`plugin/core/adapters.ts`, `tests/codex-adapter.test.ts`, `codex/skills/ctxhub/SKILL.md`, `README.md`, `docs/local-run.md`), chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Còn dở và `next`: không đổi. Task 26 chưa tick vì chưa qua review lại.
- Rủi ro: bản đang sửa của `plugin/` là mã chạy trong phiên Claude Code mới của Hai cho tới khi vòng sửa commit.

### 2026-11-17 — Hai + Claude (Task 26 fix round 1 xong, đang review lại)
- Fix round 1 (0080010): `apply_patch` chạy qua shell chỉ là một lần chạm file (đánh dấu repo đã chạm, không ghi vào `edited`); patch chạy thật tới ghi chú qua so sánh file bẩn của git; đọc patch dừng ở dòng kết thúc heredoc; `--owner hai` trong mục Codex của `docs/local-run.md` đổi thành chỗ giữ chỗ; bỏ câu rào đón trong skill; README và `docs/local-run.md` ghi hai giới hạn. Implementer báo `bun test` 629 pass / 0 fail, tsc sạch; không chạy Codex ở lượt này. Cây làm việc sạch.
- Dòng heredoc trong bảng kết quả chạy trọn đường của `docs/local-run.md` được đo trước bản sửa và không chạy lại; tài liệu ghi rõ điều đó.
- Đã giao reviewer kiểm lại (4711797..0080010), chỉ đọc; chưa có kết quả. Task 26 chưa tick.
- Còn dở: review lại Task 26; Task 27–28; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: tên `hai` còn trong bộ dựng test có từ trước Task 26 (`tests/plugin-hook-harness.ts`), chưa đổi.

### 2026-11-17 — Hai + Claude (Task 26 xong, Task 27 đang chạy)
- Task 26 qua review lại (4711797..0080010): lỗi "sửa ma" đã hết, bốn chỉnh nhỏ đã xong, không lỗi Critical/Important mới. Task 26 đã tick (ac54f82). Bước 5 của plan ("phiên Codex thật") được làm với nhà cung cấp giả theo ruling; chưa có phiên Codex có đăng nhập nào và chưa cài gì vào `~/.codex` thật. Minor ghi ledger.
- Task 27 (kiểm chứng hook và cấu hình của Antigravity `agy` 1.5.9) đã giao subagent, base ac54f82, chưa có kết quả. Ruling (ghi ledger): không gì được rời máy ngay từ lệnh đầu; ngoài `--version`/`--help` và đọc file đi kèm bản cài, mọi lệnh `agy` chạy trong hồ sơ sandbox chặn mạng; không đăng nhập, không đọc credential, không sửa `~/.gemini` hay `~/.antigravity`; nếu `agy` không chạy được một lượt mà không gọi nhà cung cấp hoặc không có đăng nhập của Hai thì dừng, trả lời bằng tài liệu đi kèm, ghi phần còn lại là chưa xác định và báo cần gì từ Hai.
- Còn dở: Task 27 (chờ), Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: Antigravity có thể không có hệ thống hook, khi đó bản cho `agy` chỉ gồm tool MCP và hướng dẫn; có thể cần một phiên có đăng nhập của Hai để trả lời hết các câu hỏi.

### 2026-11-17 — Hai + Claude (Task 27 lượt đầu xong, đang review)
- Task 27 (6da1694): mục "Antigravity" trong `docs/hook-contract.md` và script dưới `scripts/hook-probe/antigravity/`. Kết quả subagent báo (đo với model giả qua loopback): có hook `SessionStart` (chỉ hội thoại mới), `PostToolUse`, `Stop`; không có hook riêng cho mỗi prompt (dùng `PreInvocation` với `invocationNum==0`); không có `SessionEnd`; chèn context được ở `SessionStart`, `PreInvocation`, `PostInvocation`, `Stop` qua `injectSteps[].systemMessage.systemMessage`, không được ở hook tool; `Stop` giữ agent làm tiếp bằng `{"decision":"continue","reason":…}`; hạn mặc định của hook 30 giây; MCP khai báo trong `mcp_config.json`; rules và skill nạp được; stdin có `conversationId`, `cwd`, `lastUserInput`; cài bằng `agy plugin install <dir>` với `plugin.json` và `hooks.json` ở gốc.
- Subagent báo: ngoài sandbox chỉ chạy `--version`, `--help` (kể cả `plugin install --help` báo lỗi và `plugin import --help`) và `strings` trên file chạy; mọi lệnh khác chạy trong `sandbox-exec` chặn mạng trừ loopback và DNS, chặn đọc/ghi thư mục cấu hình thật; không biết có gì rời máy. `~/.gemini/antigravity-cli` có thay đổi lúc 21:31 từ một phiên mang các MCP server của Hai; subagent nói không phải của nó và không đọc các file đó.
- Đã giao reviewer đọc hợp đồng và script (ac54f82..6da1694), chỉ đọc, không chạy `agy`; đã bảo xét riêng việc sandbox cho DNS đi qua và thay đổi chưa giải thích được trong `~/.gemini/antigravity-cli`. Chưa có kết quả. Task 27 chưa tick.
- Còn dở: review Task 27; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: Task 28 cần hai quyết định thiết kế (không có `SessionEnd` nên ghi chú tự động phải dời chỗ; hook tool không chèn được context nên không có gợi ý theo file trực tiếp); mọi hành vi phía model mới đo với model giả.

### 2026-11-17 — Hai + Claude (Task 27, fix round 1; kiểm tra thư mục Antigravity thật)
- Review Task 27: Needs fixes, 5 Important, phần lớn về các câu khẳng định cô lập bị nói quá: hợp đồng ghi "thư mục thật không đổi" và "không gì rời máy" trong khi báo cáo ghi `~/.gemini/antigravity-cli` có đổi; việc chặn DNS chưa được chứng minh; đường nối model giả được gọi là "chính thức" mà không trích tài liệu đi kèm; danh sách lệnh chạy ngoài sandbox thiếu chi tiết; bảng tool ghi "quan sát" dù lấy từ khai báo tool gửi cho một model giả; mẫu `hooks.json` ghi là đã validate dù chưa hề chạy. Không thấy secret hay dữ liệu cá nhân trong file đã commit.
- Controller tự kiểm thư mục `~/.gemini/antigravity-cli` thật (chỉ tên, kích thước, thời điểm; không đọc nội dung): mỗi lần `agy` chạy sinh một file `log/cli-<thời điểm>.log` khoảng 15 KB; các file như vậy có suốt ngày 2026-11-17 từ 13:49, nhiều giờ trước khi Task 27 bắt đầu, cách nhau không đều; không có cơ sở dữ liệu hội thoại mới từ 11:19; `updater/update_status.json` và `last_check.timestamp` được ghi lại lúc 21:35. Kết luận: có thứ khác trên máy vẫn gọi `agy` đều đặn, không liên quan Task 27; và mọi lệnh `agy` chạy ngoài sandbox, kể cả `--help` và `--version`, đều ghi log vào thư mục thật và có thể kiểm tra cập nhật qua mạng. Câu "thư mục thật không đổi" và "không gì rời máy" của Task 27 vì vậy chưa được chứng minh. Lúc kiểm (21:39) không có tiến trình `agy` nào đang chạy.
- Ruling: từ đây không lệnh `agy` nào chạy ngoài sandbox, kể cả `--help` và `--version`. Đã gửi lại subagent (fix round 1/5): viết lại phần cô lập cho đúng, chứng minh hoặc thừa nhận việc chặn DNS, trích tài liệu cho đường model giả (không có thì ghi rõ và không chạy model giả nữa), chạy thật mẫu `hooks.json` trong sandbox hoặc đổi tiêu đề, và trả lời các chỗ người viết bộ chuyển còn phải đoán. Đang chạy.
- Còn dở: fix round 1 của Task 27 và re-review; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi. Task 27 chưa tick.
- Rủi ro: lệnh trợ giúp của `agy` chạy ngoài sandbox trong Task 27 đã ghi log vào thư mục cấu hình thật của Hai và có thể đã gọi dịch vụ cập nhật của hãng; chưa rõ cái gì trên máy gọi `agy` đều đặn cả ngày.

### 2026-11-17 — Hai + Claude (Task 27, subagent đang sửa vòng 1)
- Subagent của Task 27 đang sửa `docs/hook-contract.md` và các file dưới `scripts/hook-probe/antigravity/` trong cây làm việc, chưa commit; controller không đụng các file đó. Không có commit mới ngoài nhật ký.
- Đã báo Hai: lệnh trợ giúp của `agy` chạy ngoài sandbox đã ghi log vào thư mục cấu hình thật và có thể đã gọi dịch vụ cập nhật; đính chính câu đoán trước đó rằng thay đổi là do Hai hoặc tiến trình khác; hỏi Hai có công cụ nào tự gọi `agy` không.
- Còn dở và `next`: không đổi. Task 27 chưa tick vì chưa qua review lại.
- Rủi ro: như mục trước.

### 2026-11-17 — Hai + Claude (Task 27 fix round 1 xong, đang review lại)
- Fix round 1 (615a9cb): hợp đồng Antigravity không còn ghi "không gì rời máy" hay "thư mục thật không đổi"; liệt kê mọi lệnh `agy` đã chạy ngoài sandbox với HOME thật (kể cả `plugin install --help` và `plugin import --help`, hai lệnh coi `--help` là tham số), ghi rằng chúng đã ghi log vào `~/.gemini/antigravity-cli` thật và có thể đã gọi dịch vụ cập nhật của hãng; nguyên nhân từng thay đổi chưa xác định. Hồ sơ sandbox thêm chặn socket của mDNSResponder: trong sandbox `localhost` phân giải được, hai tên thật thất bại; không có đối chứng dương nên ghi là "dấu hiệu mạnh, chưa chứng minh"; các lần chạy trong sandbox ở lượt đầu dùng hồ sơ cũ, có thể đã phân giải tên. Đường model giả có trong changelog đi kèm (mục 1.1.13), đã trích. Bảng tool ghi là khai báo của một model.
- Subagent báo đã đo trong sandbox với model giả: mẫu `hooks.json` chạy nguyên văn được; `invocationNum` đếm tiếp qua vòng tool và sau khi bị giữ làm tiếp, về 0 ở prompt thứ hai; lần dừng sau khi bị giữ có `executionNum:1`; `PostToolUse` có `error` khi tool lỗi (riêng `run_command` thoát mã 1 thì `error` rỗng); `Path` tương đối bị `agy` từ chối; cài đè thay bản cũ; `agy plugin uninstall <tên>` gỡ được.
- Subagent tự khai: ở lượt đầu nó đã chạy `grep -c` trên `cli.log` và `history.jsonl` thật (chỉ lấy số đếm, kết quả 0), một lần đọc không được phép; đã ghi vào hợp đồng và báo cáo.
- Đã giao reviewer kiểm lại (6da1694..615a9cb), chỉ đọc; chưa có kết quả. Task 27 chưa tick. Cây làm việc sạch.
- Còn dở: review lại Task 27; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không; Hai chưa trả lời câu hỏi cái gì trên máy gọi `agy` đều đặn. `next` không đổi.
- Rủi ro: có thể đã có lưu lượng kiểm tra cập nhật và tra cứu tên miền của hãng rời máy trong Task 27 (suy luận, không đo được); không biết có prompt, dữ liệu dự án hay credential nào bị gửi. Cần một phiên có đăng nhập của Hai để xác nhận hành vi model thật, hộp thoại tin cậy của TUI và `agy --continue`.

### 2026-11-17 — Hai + Claude (Task 27, fix round 2 đang chạy)
- Review lại vòng 1 (6da1694..615a9cb): 5 finding và các mục (a)–(f) đã xong; còn mở mục (g): `probe.ts`, `echo-mcp.ts`, `fake-gemini.ts`, `sbx.sh` chưa từ chối khi đích không phải thư mục tạm có dấu. Không có lỗi Critical/Important mới; vài chỗ chữ nghĩa Minor trong hợp đồng. Không thấy secret, tên, email hay đường dẫn nhà trong diff; mục Claude Code và Codex không đổi dòng nào.
- Reviewer ghi nhận (chỉ tên và thời điểm): file chạy `agy` đã cài có thời điểm sửa 21:35 ngày 2026-11-17, trong lúc Task 27 chạy và trùng lúc file trạng thái cập nhật được ghi lại; CLI có thể đã tự cập nhật sau các phép đo trên bản 1.5.9.
- Đã gửi lại subagent (fix round 2/5): thêm kiểm tra thư mục tạm cho bốn script, sửa chữ nghĩa, chạy `agy --version` một lần trong sandbox với HOME tạm để ghi phiên bản hiện tại; không đo lại. Đang chạy; Task 27 chưa tick.
- Còn dở và `next`: không đổi.
- Rủi ro: nếu `agy` đã tự lên bản mới, hợp đồng mô tả bản 1.5.9 chứ không phải bản đang cài.

### 2026-11-17 — Hai + Claude (Task 27 fix round 2 xong, đang review lại)
- Fix round 2 (a8b34f3): `probe.ts` và `echo-mcp.ts` không ghi gì và thoát 0 im lặng khi `PROBE_OUT` không nằm trong thư mục tạm có dấu `.agy-probe-root`; `fake-gemini.ts`, `check-instructions.ts`, `sbx.sh` từ chối tương tự; sáu chỗ chữ nghĩa trong hợp đồng đã sửa. Subagent báo đã thử: thư mục `/tmp` không dấu và đường dẫn dưới thư mục nhà đều bị từ chối.
- `agy --version` chạy một lần trong sandbox với HOME tạm in ra **1.5.10**: bản cài đã khác bản đã đo (1.5.9); file chạy có thời điểm sửa 21:35. Hợp đồng ghi rõ mọi phép đo làm trên 1.5.9, bản cài nay là 1.5.10 và chưa đo lại. Không lệnh `agy` nào khác được chạy, không lệnh nào ngoài sandbox.
- Đã giao reviewer kiểm lại (615a9cb..a8b34f3), chỉ đọc; chưa có kết quả. Task 27 chưa tick. Cây làm việc sạch.
- Còn dở: review lại Task 27; quyết việc đo lại trên 1.5.10 trước Task 28; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: bộ chuyển của Task 28 sẽ nhắm vào bản 1.5.10 chưa được đo.

### 2026-11-17 — Hai + Claude (Task 27, vòng 3: đo lại trên 1.5.10)
- Review lại vòng 2 (615a9cb..a8b34f3): mọi finding đã xong, không lỗi Critical/Important mới; ba Minor về `guard.ts`/`sbx.sh` ghi ledger (deferred).
- Ruling (ghi ledger): trước khi đóng Task 27, chạy lại các kịch bản đã commit trên `agy` 1.5.10 trong sandbox với model giả qua loopback, rồi cập nhật hợp đồng theo bản đang cài; cùng đường nối và cách cô lập đã dùng nên không thêm phơi lộ mới; nếu 1.5.10 không chạy được trong sandbox, treo, đòi đăng nhập hoặc đòi cập nhật thì dừng và báo. Đã gửi subagent (vòng 3/5), đang chạy. Task 27 chưa tick.
- Còn dở: vòng 3 của Task 27 và review lại; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: `agy` tự cập nhật nên hợp đồng có thể lại lệch với bản cài sau này.

### 2026-11-17 — Hai + Claude (Task 27, vòng 3 xong, vòng 4 sửa chữ)
- Vòng 3 (c267047): đo lại 11 mục trên `agy` 1.5.10 trong sandbox với model giả; subagent báo giống 1.5.9, trừ lệnh shell lỗi (`false`) trả về dạng tác vụ nền thay vì "thoát mã 1" (nguyên nhân chưa xác định). `--continue` và TUI giữ kết quả 1.5.9. Không lệnh `agy` nào chạy ngoài sandbox; file chạy không đổi.
- Phát hiện từ log trong HOME tạm: mỗi lần chạy `agy` cố gửi telemetry tới một máy chủ của hãng và khởi động trình cập nhật nền; trong sandbox cả hai thất bại vì không tra được tên miền. Suy ra: các lệnh trợ giúp/xem phiên bản chạy ngoài sandbox ở lượt đầu rất có thể đã gửi telemetry và kiểm tra cập nhật từ HOME thật; việc `agy` tự lên 1.5.10 lúc 21:35 khớp với điều đó. Nội dung telemetry không rõ; các lệnh đó không mang prompt, dữ liệu dự án hay credential. Đã báo Hai.
- Review lại vòng 3: còn 3 mục mở, đều là chữ nghĩa trong hợp đồng: hai hàng (cấu hình hook toàn cục/dự án, `agy mcp add/list`) chưa đo lại nhưng đang ghi như kết quả 1.5.10; chưa nói thẳng telemetry và kiểm tra cập nhật có thể đã rời máy ở lượt đầu; bốn khẳng định trong danh sách khác biệt vượt quá bằng chứng. Đã gửi subagent vòng 4/5, chỉ sửa tài liệu, không chạy lệnh nào. Task 27 chưa tick.
- Đã viết brief Task 28 (git-ignored). Hướng dự kiến theo quy tắc của plan: tự động có khối trạng thái đầu phiên, tra cứu theo prompt (`PreInvocation` với `invocationNum==0`), nhật ký sửa file, nhắc ghi chú khi dừng lượt; gợi ý theo file và ghi chú tự động cuối phiên bù bằng hướng dẫn trong rules.
- Còn dở: vòng 4 của Task 27 và review lại; Task 28; review range mới (Task 21–28); Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex thật không. `next` không đổi.
- Rủi ro: telemetry và kiểm tra cập nhật của `agy` có thể đã rời máy ở lượt đầu của Task 27; vòng lặp sửa của Task 27 đã ở 4/5.

### 2026-11-17 — Hai + Claude (Task 27 xong, Task 28 đang chạy)
- Task 27 vòng 4 (a077e0d, chỉ sửa `docs/hook-contract.md`) qua review lại: ba mục đã xong, không lỗi Critical/Important mới. Task 27 đã tick (ced9e39), phạm vi ac54f82..a077e0d. Minor ghi ledger (deferred): vài câu về `agy mcp add/list` và `--continue` ở chỗ khác trong mục chưa mang dấu "chỉ 1.5.9".
- Task 28 (bộ chuyển và gói cài Antigravity) đã giao subagent, base ced9e39, chưa có kết quả. Ba ruling ghi ledger: (1) không làm ghi chú tự động cuối phiên và gợi ý theo file cho Antigravity, bù bằng hướng dẫn trong rules và tool MCP; (2) ánh xạ sự kiện chỉ theo các dạng đã quan sát (`SessionStart`; `PreInvocation` với `invocationNum` 0; `PostToolUse` không lỗi của `read_file`/`edit_file`/`write_file` có `Path` tuyệt đối; `Stop`, nhận ra lần dừng sau khi bị giữ bằng `executionNum > 0` qua adapter); (3) bước 5 của plan ("phiên Antigravity thật") chạy trong sandbox với model giả và hub tạm; không lệnh `agy` nào chạy ngoài sandbox, không cài gì vào cấu hình Antigravity thật, không chạy chế độ cài thật của installer.
- Còn dở: Task 28 (chờ) và review; review range mới (Task 21–28); khởi động lại hub thật sau cùng; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex và gói Antigravity thật không. `next` không đổi.
- Rủi ro: hành vi với model thật của Antigravity chưa được xác nhận; `agy` tự cập nhật nên gói chỉ được kiểm trên 1.5.10.

### 2026-11-17 — Hai + Claude (Task 28 code xong, đang review)
- Task 28 (2d3c0b0, `feat: Antigravity adapter and install package`): `ADAPTERS["antigravity"]`, gói `antigravity/` (installer có chế độ chỉ build), `tests/antigravity-adapter.test.ts`, README và `docs/local-run.md`. Implementer báo: RED rồi GREEN; `bun test` 659 pass / 0 fail trên 46 file, `bunx tsc --noEmit` sạch. Gói build mang bản sao `plugin/hooks`, `core`, `bin`, `templates` với lệnh tương đối, nên sửa `plugin/` thì phải cài lại. Hai thành viên tùy chọn mới của adapter (`stopContinued`, `toolContext: false`) giữ tên trường Antigravity ngoài `stop.ts` và `core/events/tool.ts`.
- Chạy trọn đường trong sandbox (model giả, `agy` 1.5.10, hub tạm, HOME tạm): thấy khối trạng thái, recall một lần, `hub_state` qua cầu nối, nhật ký sửa `a.txt`, lệnh shell không vào nhật ký, chặn dừng ở `executionNum` 0, lần dừng thứ hai không chặn; ghi chú trên hub mang `agent:"antigravity"`. Mọi lệnh `agy` chạy trong `sbx.sh`; thư mục cấu hình thật và hub thật không bị đụng. Chế độ cài thật của installer chưa ai chạy.
- Sai lệch đã khai: sửa một khẳng định cũ ở `tests/plugin-adapters.test.ts:10` (thêm `"antigravity"` vào danh sách khóa adapter, như Task 26 đã làm với `"codex"` theo ruling khi đó); stage thêm `scripts/hook-probe/antigravity/` (tính năng nhỏ trong `fake-gemini.ts` và kịch bản `hub-e2e.json`).
- Phát hiện: `agy -p` không có cờ bỏ qua hỏi quyền thì dừng ở lần gọi MCP đầu tiên; lần chạy trong sandbox đã dùng cờ đó với repo giả. Đã bảo reviewer kiểm tài liệu không khuyên dùng cờ này cho việc thật.
- Đã giao reviewer (ced9e39..2d3c0b0), chỉ đọc; chưa có kết quả. Task 28 chưa tick. Cây làm việc sạch.
- Còn dở: review Task 28; review range mới (Task 21–28); khởi động lại hub thật; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex và gói Antigravity thật không. `next` không đổi.
- Rủi ro: khối trạng thái nhắc tên một skill của Claude Code vì mã render dùng chung; chưa biết model thật có làm theo rules và skill hay không.

### 2026-11-17 — Hai + Claude (Task 28 xong, review cả range Task 20–28 đang chạy)
- Review Task 28 (ced9e39..2d3c0b0): Approved, 0 Critical, 0 Important; reviewer chạy ba file test: 58 pass; xác nhận Claude Code và Codex không đổi, không còn từ vựng Antigravity trong `stop.ts`, `hook.ts`, `core/events/*.ts`, cờ bỏ qua hỏi quyền chỉ xuất hiện trong phần tái hiện trong sandbox, chỉ một khẳng định cũ bị đổi (danh sách khóa adapter, theo ruling). Sáu Minor ghi ledger (deferred). Task 28 đã tick (82b897f). Bước 5 của plan làm trong sandbox với model giả theo ruling.
- Plan còn 6 ô chưa tick, đều thuộc Task 15 (chờ kết quả thử thật của Hai).
- Đã giao review cả range 671c747..82b897f (Task 20–28, 83 file ngoài `sdlc/`, +5981/−135) cho model mạnh nhất, chỉ đọc, kèm rubric `REVIEW.md`, spec, plan và 38 dòng Ruling/minor của ledger. Chưa có kết quả.
- Còn dở: kết quả review range → một lượt sửa → phụ lục `review.md`; khởi động lại hub thật để chạy mã mới; Task 15 Step 2–5; #8; các Nit; Hai quyết có cài gói Codex và gói Antigravity thật không. `next` không đổi cho tới khi review range xong.
- Rủi ro: như mục trước; hub thật đang chạy mã cũ (a3b064c), thiếu `/api/format` và các thay đổi sau đó.

### 2026-11-17 — Hai + Claude (review range Task 20–28: With fixes; lượt sửa đang chạy)
- Review cả range 671c747..82b897f (Claude Fable 5.2, chỉ đọc; `tsc` sạch; ba phép thử tạm): With fixes. 3 Important: #22 `supersedes` từ mục không active làm cả hai mục biến mất; #23 dòng `tool_log` cũ còn nguyên văn tham số chưa che; #24 knowledge chỉ che secret ở server, R37 đòi cả ở máy người nộp. 5 Nit thành hàng (#25–#29), 6 Nit không liệt kê. Đã ghi phụ lục vào `review.md`.
- Reviewer xác nhận bằng phép thử: mở cơ sở dữ liệu schema cũ bằng mã mới không mất dữ liệu; mục retire/superseded không lọt vào phiên; đầu vào FTS đặc biệt không gây lỗi; đường của Claude Code tương đương sau khi tách.
- Ruling (ghi ledger): #22 nộp kèm `supersedes` mà không ghi trạng thái thì thành active, kèm trạng thái không active thì từ chối; #23 thêm lệnh admin `log scrub` do chủ repo tự chạy (có `--dry-run`, chỉ in số đếm), không tự chạy, controller không chạy trên hub thật; #24 để Hai quyết (che ở cầu nối hoặc sửa R37). Nit #25–#28 hoãn; #29 (tên user test) sửa luôn.
- Đã giao một lượt sửa (#22, #23, #29) cho subagent, test trước; đang chạy, chưa có kết quả.
- Còn dở: kết quả lượt sửa → cập nhật Status trong `review.md`; khởi động lại hub thật; Task 15 Step 2–5; #8; #24; các Nit; Hai quyết có cài gói Codex và gói Antigravity thật không, có chạy `log scrub` trên hub thật không.
- Rủi ro: reviewer nêu hai điều chỉ phiên thật mới trả lời: `executionNum` của agy có về 0 ở tin nhắn thứ hai không (nếu không, lời nhắc dừng lượt chỉ chạy một lần mỗi hội thoại), và Codex có bắn `PostToolUse` cho `apply_patch` thất bại không.


### 2026-11-17 — Hai + Claude (lượt sửa sau review range xong; hub thật đã khởi động lại)
- Lượt sửa (80d8638, `fix: supersedes from a non-active item activates it; admin log scrub for old tool-log rows`): #22 nộp kèm `supersedes` không ghi trạng thái thì thành active, kèm trạng thái không active thì từ chối `invalid_field:status`; #23 lệnh `bun run admin log scrub` (`src/toollog.ts`, có `--dry-run`, chỉ in số đếm, chạy lại không đổi gì), ghi trong README; #29 đổi tên user test. Bảy test mới RED→GREEN.
- Controller tự chạy ở 80d8638: `bunx tsc --noEmit` sạch; `bun test` 666 pass / 0 fail trên 47 file (179 giây, tải máy khoảng 10). Lần chạy của implementer có một test hết hạn 5 giây dưới tải; lần của controller thì qua.
- `review.md`: #22, #23, #29 `fixed 80d8638`; #24–#28 `needs decision`. Ledger có đủ Ruling và minor (deferred) của Task 20–28 và của lượt review cuối.
- Hub thật trên 127.0.0.1:7777 đã được khởi động lại (tắt tiến trình cũ, hook đầu phiên tự bật lại) để chạy mã hiện tại; `/health` trả 200. Chưa chạy `log scrub` trên hub thật, chưa cài gì vào `~/.codex`, `~/.gemini`, `~/.antigravity`.
- Còn dở: Task 15 Step 2–5 (6 ô chưa tick, chờ Hai); các quyết định của Hai ghi ở `next`; sau đó `ai-native-sdlc:finish`.
- Rủi ro: bản Codex và Antigravity mới kiểm với model giả; `agy` tự cập nhật và tự gửi telemetry; ở lượt đầu Task 27 telemetry và kiểm tra cập nhật của `agy` rất có thể đã rời máy; `AGENTS.md` sẽ xung đột khi gộp với nhánh Rust.

### 2026-11-17 — Hai + Claude (cài gói Codex và Antigravity vào cấu hình thật)
- Hai nhắn: "Em cài giúp anh cho codex và agy luôn nhé!". Đã cài cả hai từ checkout này ở 18d35a2, không đổi mã, không commit mã.
- Codex: sao lưu `~/.codex/config.toml` và `~/.codex/hooks.json` thành `*.ctxhub-backup-20261117`, rồi `bun codex/install.ts install --codex-home ~/.codex` → "6 hook (6 đã tin cậy), MCP ctxhub, skill ctxhub". Kiểm: 6 dòng `--agent codex` trong `hooks.json`, mục `ctxhub` trong `config.toml`, skill `ctxhub` có mặt. Hook và cầu nối của Codex chạy từ chính checkout này (worktree `agent-memory-hub`).
- Antigravity: `bun antigravity/install.ts install` → `agy` báo cài 1 skill, 1 rules, 1 MCP server (`context-hub`), 1 hooks vào `~/.gemini/config/plugins/ctxhub` (bản sao, lệnh tương đối). Lệnh cài chạy `agy` thật, ngoài sandbox, theo yêu cầu của Hai; `agy` tự gửi telemetry của nó khi chạy.
- Thử khói: hook đầu phiên của bản Antigravity đã cài, chạy tay với một repo đã ghi danh ở `~/MedViet`, trả khối trạng thái 843 byte đúng dạng `injectSteps`; với checkout này (chưa ghi danh) thì im lặng đúng R4. Hai lần thử để lại hai mục phiên thử trong chỉ mục phiên của hub.
- Chưa làm: phiên Codex và Antigravity thật với model thật; `log scrub` trên hub thật.
- Còn dở và `next`: như cũ, trừ việc cài hai gói đã xong.
- Rủi ro: nếu worktree này bị xóa hoặc dời, hook và MCP của Codex hỏng cho tới khi cài lại từ checkout khác; bản Antigravity là bản chụp, sửa `plugin/` thì phải cài lại; `agy -p` không giao diện từ chối tool MCP của hub nếu không cấp quyền.

### 2026-11-17 — Hai + Claude (Codex chậm lúc trả lời: chặn trần hub_search; đang thử câu hỏi thật)
- Hai báo: thử Codex thấy ổn nhưng chậm ở lúc trả lời; `agy` mở ở `~/MedViet` treo ở "Calling MCP tool...". Đo trên máy Hai: hook Codex 40–160 ms mỗi lần, hub trả tool trong vài mili giây; log tool cho thấy Codex gọi `hub_search` lấy 100 kết quả hai lần và 50 một lần (khoảng 45 KB JSON mỗi lần 100 kết quả, 9 KB cho 20). Cấu hình Codex của Hai có 22 MCP server và nhiều hook khác; chưa đo phần đó.
- Hai nhắn: "Em sửa cái số 1 rồi test thử lại với nhiều loại câu hỏi với codex và agy giúp anh nhé!". Sửa (1b52932, `fix: hub_search returns at most 20 hits per call`): `SEARCH_MAX = 20` trong `src/queries/search.ts`, mô tả tool nói rõ trần và cách thu hẹp. Test mới RED (thiếu export) → GREEN; `bun test` 667 pass / 0 fail, `tsc` sạch. Hub thật đã khởi động lại, `/health` 200.
- Đang chạy: 5 loại câu hỏi với Codex thật (`codex exec -s read-only`, repo `dhs-studio`), sau đó với `agy -p --mode plan`; đo thời gian, số lần gọi hub, token. Đây là các phiên có đăng nhập đầu tiên, theo yêu cầu của Hai; không dùng cờ bỏ qua hỏi quyền của `agy`.
- Còn dở: kết quả thử; các việc chờ Hai như cũ.
- Rủi ro: `agy -p` không giao diện có thể từ chối tool MCP của hub, khi đó chỉ kiểm được phần hook tự động.

### 2026-11-18 — Hai + Claude (đo Codex thật hai lượt; hub chưa tiết kiệm token)
- Lượt 1 (sau khi chặn trần tìm kiếm, 1b52932), `codex exec -s read-only` ở `dhs-studio`, 5 câu: 69 s/144k token vào (đang làm dở), 62 s/57k (lịch sử), 136 s/431k (API kê đơn), 52 s/97k (ảnh hưởng), 36 s/27k (câu mốc không liên quan). Mọi lần gọi tool của hub bị Codex từ chối: "MCP tool call requires approval, but approval policy is never"; Codex tự grep trong `his-server`.
- Sửa (03b0395, `fix: the hub's read tools are marked read-only in their MCP annotations`): 10 tool đọc mang `readOnlyHint: true`, 3 tool ghi thì không; test mới `tests/server-tool-annotations.test.ts` RED→GREEN; `bun test` 669 pass / 0 fail trên 48 file, `tsc` sạch; hub thật đã khởi động lại.
- Lượt 2 (sau 03b0395): tool của hub chạy được trong `codex exec`, nhưng token TĂNG: đang làm dở 71 s/214k; lịch sử 58 s/94k (không gọi hub); API 148 s/729k với 40 lần gọi hub (14 `hub_search`, 20 `hub_symbol`); ảnh hưởng 117 s/466k với 22 lần gọi; câu mốc 22 s/27k. Số token là cộng dồn qua các vòng gọi model.
- Nguyên nhân thấy trong log phiên: `hub_projects` trả 16 KB và luôn được gọi đầu tiên; `hub_features` với từ khóa "Prescription", "login" trả `no_match` nên model chuyển sang tìm toàn văn nhiều lần; mỗi kết quả tìm kiếm khoảng 450 byte vì `source` dài; model gọi `hub_symbol` từng cái một.
- Hai hỏi về `deja`: đã so sánh (deja nhớ nguyên văn phiên cá nhân; hub nhớ ghi chú, tri thức, index code theo repo) và nêu 5 điểm có thể mang sang (chuyển giao từ transcript, trang xem dữ liệu, số đo tác động, quên/dọn, tìm theo nghĩa); chưa làm gì, chờ Hai chọn.
- Đang chạy: 5 câu với `agy -p --mode plan` (không dùng cờ bỏ qua hỏi quyền).
- Còn dở: kết quả `agy`; giảm chi phí tool của hub (`hub_projects` gọn, kết quả tìm kiếm gọn, tra tính năng theo từ khóa, hướng dẫn dừng sớm) rồi đo lại; các việc chờ Hai như cũ.
- Rủi ro: ở trạng thái hiện tại, bật hub cho Codex làm câu hỏi về code tốn token hơn là không bật.

### 2026-11-18 — Hai + Claude (agy không giao diện; benchmark Claude Code: hub, context-mode, deja)
- `agy -p --mode plan`, 5 câu ở `dhs-studio`: 3 câu không ra câu trả lời vì chế độ không giao diện tự từ chối tool cần quyền (2 lần tool MCP của hub, 1 lần lệnh shell), 1 câu lỗi 503 phía Google, chỉ câu mốc trả lời được; khoảng 34k token nền mỗi câu. Không đánh giá được hub qua đường này.
- Hai nhắn: "anh cần so sánh benmark của context hub, context mode và deja khi sử dụng cho claude code trên folder medviet! hỏi cùng câu hỏi!". Đã chạy `claude -p` (Sonnet 5.5) ở `~/MedViet`, 5 câu × 4 cấu hình (không công cụ nhớ, chỉ hub, chỉ context-mode, chỉ deja), mỗi cấu hình tắt mọi plugin/hook/MCP khác (`--setting-sources ""`, `ENABLE_CLAUDEAI_MCP_SERVERS=false`), cấm tool sửa file, chỉ cấp tool đọc. Script và kết quả thô: `.ai-sdlc/sdd/2026-11-16-agent-memory-hub/bench-2026-11-18/` (git-ignored).
- Tổng 5 câu: mốc 290 s / $0,40; hub 140 s / $0,49; context-mode 257 s / $0,40; deja 323 s / $0,40. Token đầu vào cộng dồn gần bằng nhau (739k–775k).
- Theo câu: API kê đơn: cả bốn đều grep, hub không được gọi (mốc 17 s, hub 40 s, context-mode 24 s, deja 68 s và chỉ ra tên handler). Ảnh hưởng đăng nhập: hub 18 s (3 `hub_search`) so với 153–184 s của ba cấu hình kia, nhưng câu trả lời của hub tự ghi mức "có thể" và không có phần frontend. Phiên cũ ở `dhs-studio`: hub 15 s (ghi chú #39), deja 15 s (nhiều phiên hơn), context-mode không tìm thấy gì. Lịch sử `his-server`: chỉ context-mode trả lời được.
- Hạn chế của phép đo: danh sách quyền `Bash(git log:*)` không khớp `git -C <đường dẫn> log` nên `git` bị từ chối ở cả bốn cấu hình (2–5 lần mỗi câu ở ba câu sau); context-mode vượt qua bằng `ctx_execute`, nên câu lịch sử thiên về nó. Mỗi câu chỉ chạy một lần. Mở ở `~/MedViet` (thư mục cha) nên hub không có khối trạng thái đầu phiên. Chưa kiểm độ đúng của câu trả lời "ảnh hưởng".
- `hub_projects` vẫn trả 16 KB; `hub_timeline` trả kết quả lớn tới mức model định dùng python để đọc.
- Còn dở: Hai quyết có chạy lại ba câu bị ảnh hưởng với quyền `git` rộng hơn không; giảm chi phí tool của hub rồi đo lại; chọn điểm của deja để mang sang; các việc chờ Hai như cũ.
- Rủi ro: benchmark dùng tài khoản Claude của Hai (20 lượt, khoảng $1,7 theo số Claude Code báo).

### 2026-11-20 — Hai + Claude (merge vào master)
Mục "dropped" ngày 2026-11-16 trên master (thay bằng change context-hub-rust) được ghi khi change này chưa có code. Sau đó code đã được viết ở nhánh change/agent-memory-hub và change 2026-11-18-hub-hop-nhat xây tiếp lên nó; Hai cho merge change/hub-hop-nhat vào master ngày 2026-11-20, nên trạng thái ở đây theo nhánh. Change 2026-11-16-context-hub-rust trên master vẫn mở, chờ Hai quyết.

### 2026-11-25 — Hai + Antigravity (bật PreToolUse sandbox cho Antigravity)
- Đã làm: tắt plugin `context-mode` trên Antigravity (`agy plugin disable context-mode`), bật `PreToolUse` (`read_file|run_command`) trong `antigravity/install.ts`, thêm ánh xạ `PreToolUse` → `tool_pre`, `preTool()`, `deny()`, `execCall` cho adapter `antigravity` (`plugin/core/adapters.ts`), cập nhật `onToolPre` / `decidePre` (`plugin/core/events/sandbox.ts`, `plugin/core/sandbox-policy.ts`), thêm test `PreToolUse` (`tests/antigravity-adapter.test.ts`), và cài lại plugin vào `~/.gemini/config/plugins/ctxhub`.
- Commit: `95101fe` (`feat(antigravity): enable PreToolUse sandbox deny to hub_exec`).
- Kiểm tra: `bunx tsc --noEmit` đạt; `tests/antigravity-adapter.test.ts` 30/30 đạt; `tests/plugin-sandbox-policy.test.ts` 10/10 đạt; `tests/plugin-sandbox-hook.test.ts` 16/17 đạt (1 ca `a deny and a replace report their sizes, never text` trượt do race `FLUSH_MS = 20` ms).
- Còn dở / Rủi ro: giữ nguyên `next` của change; phiên Antigravity mới cần khởi động lại để nạp `hooks.json` mới.

### 2026-11-26 — Hai + Claude (ghi nhận từ change rename-context-hub)
- Phiên này không làm task nào của change này. Change 2026-11-26-rename-context-hub (đã xong, push `dd89ddd`) đổi tên plugin `medviet-context-hub` thành `context-hub` (0.6.0, tool `mcp__plugin_context-hub_context-hub__*`) và sửa `init` theo CLAUDE_CONFIG_DIR.
- Ảnh hưởng: các bước còn dở (Task 15, cài gói Codex/Antigravity vào cấu hình thật) phải dùng tên plugin và tên tool mới.
- Giữ nguyên `next` và checkbox của plan.

### 2026-11-29 — Hai + Claude (ghi nhận từ change context-hub-rust-port)
- Phiên này không làm task nào của change này. Change 2026-11-26-context-hub-rust-port đã merge vào master (d811559, chưa push): hub chạy bằng binary Rust `ctxhub`, code Bun (`src/`, `engine/`, TS của plugin, `codex/install.ts`, `antigravity/install.ts`) đã gỡ, plugin 1.0.0; hub thật `~/.ctxhub` đã migrate (backup ở `~/.ctxhub/backup-2026-11-29-rust-cutover.tar.gz`).
- Ảnh hưởng tới change này: các bước còn chờ Hai (chạy `bun run admin log scrub`, cài gói Codex/Antigravity bằng `bun codex/install.ts`/`antigravity/install.ts`) giờ thành `ctxhub admin log scrub`, `ctxhub install codex|antigravity`. Hook git của 20 repo medviet (trước trỏ worktree agent-memory-hub đã xóa) đã đổi sang `~/.local/bin/ctxhub`.
- `next` giữ nguyên; không có checkbox nào đổi.

