# Review: Agent tự nhớ repo qua context hub
Range: 0769120..95d0a8b (Task 1–14; Task 15 chưa làm, nằm ngoài range). Reviewer: subagent độc lập (Claude Fable 5.2, model mạnh nhất có sẵn). Ngày: 2026-11-17. Pass và mức độ theo REVIEW.md.

Reviewer đọc mọi file nguồn mới tại HEAD và diff từng file đã sửa theo nhiều lượt, chạy `bun test` (438 pass, 0 fail) và `bunx tsc --noEmit` (sạch), chạy hai phép thử trên repo tạm. Chưa mở: `plugin/core/types.ts`, `plugin/templates/work-note.md`, `scripts/hook-probe/*`, `tests/fixtures/mini-web/*`, diff của plan.md và progress.md; phần lớn file test chỉ đối chiếu tên; `README.md`, `docs/local-run.md`, `docs/hook-contract.md` đọc một phần.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | `engine/enroll.ts:87-93`; `plugin/core/repo.ts:108` | Sau khi ghi danh, `.ctxhub/` không được loại khỏi git: lệnh ghi danh ghi `.ctxhub/repo.json` mà không đụng `info/exclude`, và plugin trả về sớm khi cache còn mới nên không gọi `ensureExcluded`. Phép thử: `git status` hiện `?? .ctxhub/` sau khi mở phiên. Trong 24 giờ đầu ở mỗi repo đã ghi danh, `git add -A` sẽ commit nhật ký phiên, ghi chú đang chờ và `repo.json`. Phải sửa trước Task 15. | fixed 1c4c61c |
| 2 | Bugs | Important | `plugin/core/work.ts:27-35` | Commit kéo về bằng pull bị tính là việc của phiên (lọc theo email và ngày của người commit). Pull dạng merge: phiên không sửa gì vẫn bị yêu cầu ghi chú cho "0 file, 1 commit". `pull --rebase`: commit local cũ được phát lại và file của nó bị ghi là việc của phiên. Trái R7 và Review Focus 2. | fixed 1c4c61c |
| 3 | Bugs | Important | `plugin/core/work.ts:27` | Đường dẫn có ký tự ngoài ASCII bị lưu ở dạng git trích dẫn (`"t\303\240i-li\341\273\207u.md"`), vì `git log --name-only` chạy không có `-z`. Tham chiếu của ghi chú, `hub_file` và phép đếm cũ/mới không bao giờ khớp với các file đó. | fixed 1c4c61c |
| 4 | Bugs | Important | `plugin/hooks/stop.ts:110` | Ngân sách 1,7 giây của hook dừng lượt là mới và bao luôn yêu cầu ghi chú cho BA đã có từ trước. Ở repo chậm, cả hai yêu cầu biến mất im lặng, và `last_note_at` có thể đã được đặt, làm tắt yêu cầu ghi chú trong 30 phút. Chưa có test độ trễ cho Stop. | needs decision: đo trong Task 15 |
| 5 | Security | Important | `plugin/core/repo.ts:110`; `engine/enroll.ts:69` | URL origin nguyên bản được gửi lên hub, trong query string của GET và trong body của POST. Remote dạng `https://oauth2:<PAT>@gitlab…` đưa credential git vào URL của hub (và vào log proxy khi hub lên VPS). Xảy ra ở mọi hook trong repo có origin mà chưa có cache mới. Phải sửa trước Task 15. | fixed 1c4c61c |
| 6 | Security | Important | `engine/submit.ts:57` | Khi `CTXHUB_URL` không đặt (đường chạy của hook git), `server_url` lấy từ `ctxhub.json` hoặc `.ctxhub/repo.json` của repo, nên một repo chọn được nơi bearer token bị gửi tới. Reviewer ghi "Note, không chặn"; em xếp Important theo hậu quả: token của hub có thể bị gửi ra ngoài. | fixed 1c4c61c |
| 7 | Compliance | Important | `plugin/core/events/tool.ts:46`; `plugin/core/render.ts:107-111` | Gợi ý theo file bật cả với file chỉ có commit mà không có `work-note` nào. R15 nói chỉ gợi ý khi có `work-note` tham chiếu file. Lần đọc đầu của bất kỳ file mới commit nào cũng chèn tới 1 KB, ngược với mục tiêu tiết kiệm token (R24). Test "file with no notes prints nothing" chỉ pass vì file của nó chưa được index. | fixed 1c4c61c |
| 8 | Compliance | Important | `plugin/core/events/session-start.ts:88-99` | Ghi chú đã hiện trong khối đầu phiên không được ghi vào `journal.injected`, nên hook prompt có thể đưa lại đúng ghi chú đó. Trái ràng buộc "một mục đã đưa vào phiên thì không đưa lại". Reviewer để người quyết; em xếp Important vì nó tiêu token lặp ở mọi phiên. | needs decision: sửa thì phải đổi khẳng định ở tests/plugin-server.test.ts:192 |
| 9 | Compliance | Important | ledger, ruling Task 13 thứ nhất | Ruling "repo không có origin được ghi danh theo tên trong `ctxhub.json`" mô tả hành vi không có trong code: `engine/enroll.ts:64` từ chối mọi repo không có origin. Ruling đó đã bị ruling thứ hai của Task 13 thay thế; cần ghi rõ trong ledger để không ai đọc nhầm. | fixed (ghi chép ledger, không đổi code) |
| 10 | Bugs | Nit | `plugin/hooks/hooks.json`; `plugin/core/adapters.ts:29` | `hooks.json` khớp cả `NotebookEdit` nhưng adapter không có tool đó, nên mỗi lần sửa notebook sinh một tiến trình vô ích. | needs decision |
| 11 | Compliance | Nit | `plugin/core/render.ts:8` | Dòng "còn nữa" không nêu tên tool để lấy phần còn lại. | needs decision |
| 12 | Bugs | Nit | `plugin/core/repo.ts:62`; `plugin/core/journal.ts:19` | `writeAtomic` bị chép hai nơi. | needs decision |

Rà yêu cầu của reviewer: đạt — R1, R2, R3, R5, R6, R10, R13, R17–R23 (R23 chỉ kiểm khối đầu phiên; R17 không có một test riêng mang tên nó nhưng có test hub tắt và hub không trả lời). Đạt nhưng có lỗi nêu trên — R4 (#1), R8/R9 (#4), R11 (hook git ở repo không có `ctxhub.json` chưa kiểm), R14 (#8). Đạt một phần — R7 (#2, #3), R16 (kết quả ghi chú từ `hub_search` không kèm dấu cũ/mới). Lệch — R15 (#7). Chưa đánh giá — R12, R24 (thuộc Task 15). Task 1–14 đều có mặt.

Ruling trong ledger: xác nhận các ruling về `server_url` trong `repo.json` (kèm #6), `configDir` dùng chung, ba khẳng định test cũ được đổi và hai khẳng định thêm, fixture `files: []`, tên repo duy nhất trong project (hai origin trùng đoạn cuối sẽ đụng nhau), biến thể đ/d, thứ tự TDD, dòng đường dẫn file ghi chú trong khối đầu phiên, mục gác lại của Task 13, và việc review trước Task 15. Bác ruling Task 13 thứ nhất như đã ghi (#9). Nâng mức minor "`.ctxhub/` chưa được loại khỏi git" của Task 13 thành #1; các minor khác giữ nguyên.

Cần kiểm trong Task 15: thời gian của hook dừng lượt và `git status -uall` trên `his-server`; độ trễ hook trên dữ liệu thật (bảng `files` chưa có index theo đường dẫn, `pathHits` không có `LIMIT`, dữ liệu test độ trễ là 35 bản của một repo nhỏ); hook khi server đang bận ingest; checkout đứng sau hub (index bị thử lại mỗi lần mở phiên); chi phí token của gợi ý chỉ có commit; chất lượng tìm kiếm cho BA khi có thêm kết quả theo tên file; hook git ở repo không có `ctxhub.json`; hai phiên cùng lúc (outbox dùng chung, mỗi phiên bị tính commit của phiên kia).

Lượt sửa (1c4c61c, 2026-11-17): một subagent sửa #1, #2, #3, #5, #6, #7, mỗi finding có test đỏ rồi xanh; một lần review lại xác nhận cả sáu đã hết, không có lỗi Critical/Important mới. `bun test` 449 pass / 0 fail, `bunx tsc --noEmit` sạch. #8 đã thử sửa rồi hoàn lại vì làm đỏ `tests/plugin-server.test.ts:192` (test đó kỳ vọng prompt đưa lại ghi chú đã hiện ở đầu phiên); bản sửa cần Hai cho đổi khẳng định đó. Review lại nêu 3 điểm nhỏ của chính phần sửa: repo từng ghi danh với mật khẩu chứa `@` giữ khoá cũ có mảnh credential và không khớp lại (chưa có bước dọn); merge do agent tự làm và commit amend trong phiên không còn được tính là việc của phiên; biểu thức cắt credential bị chép hai nơi. Phát hiện thêm ngoài phạm vi: `engine/git.ts:79,97` (bộ index) lưu đường dẫn ngoài ASCII ở dạng trích dẫn.

## Declined to judge
- Tin cổng loopback: plugin gửi token cho bất cứ thứ gì trả lời `/health` ở cổng đã cấu hình. Chấp nhận được trên máy một người dùng; spec không nói về máy nhiều người dùng.
- `serve` chạy tay mặc định nghe ở `0.0.0.0`: có từ trước và do plan quy định; tự khởi động thì nghe ở 127.0.0.1.
- Phân quyền đọc ghi chú theo vai (BA đọc được `work-note`): spec chỉ giới hạn việc nộp.

## Verdict
Ready to merge: With fixes — Kiến trúc vững và có test tốt (ngân sách thời gian của hook, không mất ghi chú, tra cứu an toàn với ký tự đặc biệt, giới hạn byte, sao lưu và khôi phục). Phải sửa #1 và #5 trước khi Task 15 đụng repo thật, #2 và #3 trước khi merge, có quyết định về #7, và sửa ghi chép ở #9.

# Review bổ sung: Task 16–19 (R25–R31)
Range: 1ecf64b..7234c65. Reviewer: subagent độc lập (Claude Fable 5.2, model mạnh nhất có sẵn). Ngày: 2026-11-17. Pass và mức độ theo REVIEW.md.

Reviewer đọc mọi hunk code và test của package theo bốn lượt, chạy `bun test` (514 pass, 0 fail) và `bunx tsc --noEmit` (sạch) với thư mục cấu hình và dữ liệu tạm, chạy một phép thử trên thư mục tạm. Chưa mở: hunk plan.md/progress.md, `engine/setup.ts`, `src/mcp.ts`, `src/admin.ts` (chỉ một dòng), thân `src/notes.ts`, `plugin/core/server.ts`, `plugin/core/adapters.ts`, `plugin/hooks/hooks.json`, phần lớn `tests/plugin-hook-harness.ts`, `docs/local-run.md` ngoài hunk.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 13 | Bugs | Important | `engine/git.ts:68`; `engine/build.ts:131` | Index của repo git lấy tên từ git (đoạn cuối của origin, không có thì tên thư mục), không lấy tên đã ghi danh. Dùng `--name`, hoặc `--move` sang thư mục khác tên, hoặc repo theo đường dẫn có thêm remote khác tên, thì index rơi vào một repo ma: repo đã ghi danh mãi ghi "index: chưa có" và job index nền chạy lại ở mỗi lần mở phiên và mỗi lần chạm đầu. Chưa có test nào index sau `--name`. | fixed 671c747 |
| 14 | Bugs | Important | `src/repos.ts:87,99-100` | Repo ghi danh theo đường dẫn mà sau đó có remote thì không chuyển được: ghi danh lại bị `repo_name_taken`, thêm `--move` bị `repo_has_origin`. Plugin chỉ chạy được chừng nào `.ctxhub/repo.json` còn; sau `git clean -fdx`, sang máy mới hay ở bản clone khác, trí nhớ của repo bị kẹt sau một cái tên không ai ghi danh lại được. Máy anh Hai có 4 backend thuộc loại này. Chiều ngược lại (repo có origin bị mất remote) cũng kẹt như vậy. (Nâng từ minor hoãn của Task 16.) | fixed 671c747 |
| 15 | Bugs | Important | `src/queries/memory.ts:173-187` (code cũ, lộ ra do `plugin/core/events/stop.ts`) | Hai checkout của cùng một origin trong một phiên che ghi chú của nhau: `repoState` giữ một ghi chú có lời cho mỗi `session_id`, mà phiên ở thư mục cha giờ nộp mỗi checkout một ghi chú cùng `session_id`. Ghi chú viết cho nhánh `feat-b` không bao giờ hiện trong khối trạng thái của checkout đó (vẫn tìm được qua gợi ý theo file và tìm kiếm). | fixed 671c747 |
| 16 | Compliance | Important | `engine/enroll.ts:131-133` | Worktree hoặc bản sao của một repo không có remote nhận khoá đường dẫn riêng, thành một repo khác trong hub, và cùng `--name` thì bị từ chối. R2 (các checkout dùng chung ghi chú) vì vậy không đúng với 4 backend không có remote, dù R29 nói mọi tính năng áp dụng đủ. Đây là hệ quả của cách định danh trong R29, không phải lỗi code. Hai lựa chọn: định danh theo đường dẫn của worktree chính (`git-common-dir`), hoặc chấp nhận và ghi rõ trong README. | needs decision: đang làm thành Task 20 theo khuyến nghị (định danh theo worktree chính); Hai chưa nêu rõ lựa chọn |
| 17 | Bugs | Nit | `plugin/hooks/stop.ts:7` | Chú thích ghi việc nộp bị giới hạn 5 repo; thực tế chỉ lời nhắc bị giới hạn. | needs decision |
| 18 | Bugs | Nit | `tests/engine-enroll.test.ts:82` | Khẳng định còn lại giờ vô nghĩa vì chuỗi "no-origin" chứa "origin". | needs decision |
| 19 | Bugs | Nit | `engine/folder.ts:25` | Giới hạn 20.000 file được lấp theo thứ tự sắp xếp, nên `.venv/`, `.aws/` và tương tự đứng trước và có thể chiếm hết chỗ của file thật. | needs decision |
| 20 | Bugs | Nit | `engine/enroll.ts:121` | `enroll --all ~/MedViet` giờ báo lỗi cho chính thư mục cha chưa có commit và thoát mã 1. | needs decision |
| 21 | Compliance | Nit | `plugin/core/session-index.ts` | Khối trạng thái hiện một lần cho mỗi thư mục gốc, không phải mỗi repo, nên hai checkout của một origin tốn hai khối. | needs decision |

Nit vượt cap: 2 (không ghi thành dòng).

Lượt sửa (671c747, 2026-11-17): một subagent sửa #13, #14, #15, mỗi finding có test đỏ rồi xanh; một lần review lại xác nhận cả ba đã hết, không có lỗi Critical/Important mới. `bun test` 521 pass / 0 fail, `bunx tsc --noEmit` sạch; không đổi schema. Một test cũ được đổi theo ruling cho #14: "move is refused for a repo that has an origin". Review lại nêu 2 điểm nhỏ của chính phần sửa: dev nào của project cũng gắn lại được mọi repo của project đó sang một định danh chưa dùng (trước chỉ áp cho repo theo đường dẫn); một checkout đổi nhánh giữa phiên giờ sinh mỗi nhánh một ghi chú. Ngoài phạm vi: index đã dựng dưới tên sai trước khi sửa không được dọn.

Rà yêu cầu của reviewer: đạt — R25, R26, R28, R30, R31 (test của R31 yếu: kiểm ghi chú do chính test nộp). R27 đạt, có các điểm lệch chủ ý được chấp nhận: thứ tự nhắc là "chưa từng nhắc trước" thay cho "việc mới nhất trước"; `sessionRepos` thay bằng `stopWork`/`touchedRepos`; tra cứu lọc theo repo đã chạm (chặt hơn plan); repo chỉ có commit ngoài repo mở phiên chờ ghi chú cuối phiên. R29 đạt trừ #13, #14, #16. Mọi test nêu tên trong Task 16–19 có mặt và pass. R1–R24 không thụt lùi (R4, R9, R17 giữ); R2 và R11 chỉ bị ảnh hưởng qua #13–#16. Khẳng định test cũ bị đổi: đúng những chỗ đã có ruling, đều ở `tests/engine-enroll.test.ts`.

Ruling trong ledger (từ dòng "Amendment 2026-11-17"): xác nhận hết; riêng câu hỏi "có nên giới hạn `/api/recall` theo repo ở phía server" trả lời là nên, không chặn merge. Hai finding còn mở của review trước: #4 nặng hơn một chút (cùng 1,7 giây giờ gánh tới 5 repo và việc thu ghi chú không giới hạn; đã giảm nhẹ bằng in trước rồi gửi sau); #8 cùng loại nhưng rộng hơn (khối trạng thái ở lần chạm đầu cũng không ghi vào `journal.injected`).

Cần kiểm trong Task 15 (thêm): thời gian hook dừng lượt với 5 repo thật; cuối phiên với khoảng 30 thư mục gốc; tên file lưu ở dạng Unicode tách dấu (một file có thể bị liệt kê hai lần); phiên đầu sau khi khởi động máy (hub chưa lên thì repo mở phiên không có khối trạng thái); tool chạy song song làm mất một mục của chỉ mục phiên; chi phí token của một khối trạng thái cho mỗi checkout đã chạm; chi phí mỗi prompt ở `~/MedViet` (4 tiến trình git và một lần gọi hub).

## Declined to judge
- Chính `~/MedViet` không ghi danh được (chưa có commit, và có `.git` nên không phải thư mục thường): spec chọn báo lỗi, R26 lo cho phiên mở ở đó.
- Sửa bằng lệnh shell trong repo chưa từng chạm qua tool không được ghi: R25 định nghĩa chạm là qua tool file.
- File bị phiên khác làm bẩn sau lần chạm đầu bị tính cho phiên này: nghĩa của R7, không đổi ở range này.
- `CTXHUB_WORKDIR` đặt toàn cục làm mọi thư mục gốc dùng chung một cache: nghĩa của biến có từ trước.
- Dev nào cũng `--move` được repo theo đường dẫn trong project: spec không có quyền sở hữu theo repo.

## Verdict
Ready to merge: With fixes — Thiết kế "repo đi theo file", quy tắc sở hữu và việc dựng lại hook dừng lượt đều vững và có test tốt. Nhưng `--name`/`--move` làm index nằm sai tên repo, repo theo đường dẫn kẹt khi có remote, và ghi chú cùng phiên của hai checkout cùng repo che nhau, đều rơi đúng vào cách bố trí thư mục của anh Hai. Sửa #13–#15 kèm test trước khi merge; #16 cần anh Hai quyết.

# Review bổ sung: Task 20–28 (lớp knowledge, chuẩn dữ liệu, Codex, Antigravity)

Range: 671c747..82b897f · Reviewer: Claude Fable 5.2 (subagent, chỉ đọc) · 2026-11-17

Đã đọc đủ: `src/knowledge.ts`, diff của `src/` và `plugin/`, hai installer, rubric, spec R25–R40. Đọc mẫu: thân test, tài liệu, script thử. Đã chạy: `bunx tsc --noEmit` (sạch) và ba phép thử tạm trên cơ sở dữ liệu tạm (chuỗi supersede, đầu vào FTS, mở cơ sở dữ liệu dựng bằng mã ở 671c747, giới hạn byte). Không chạy bộ test đầy đủ, không chạy `codex`/`agy`/installer.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 22 | Bugs | Important | `src/knowledge.ts:158-161` | Mục đã bị thay thế hoặc đã retire được nộp lại kèm `supersedes` vẫn giữ trạng thái cũ, trong khi mục đích bị đánh dấu superseded: cả hai biến mất khỏi mọi phiên, lệnh trả `{created:false}` không báo lỗi. | fixed 80d8638 |
| 23 | Security | Important | `src/mcp.ts:41-43,65-73` | Log tool chỉ được sửa cho dòng mới; các dòng `tool_log` cũ còn giữ nguyên văn tham số (phần ghi chú, tóm tắt index, ghi chú tài liệu) chưa che secret, và bản sao lưu (`VACUUM INTO`) chép theo. | fixed 80d8638 (lệnh `bun run admin log scrub`; chủ repo tự chạy trên hub thật, chưa chạy) |
| 24 | Compliance | Important | `plugin/bin/mcp-bridge.ts` | R37 yêu cầu che secret "ở máy người nộp và ở server"; knowledge chỉ được che ở server. Với hub ở xa, nội dung chưa che rời máy. Hub trên loopback thì không lộ. | needs decision |
| 25 | Bugs | Nit | `plugin/core/render.ts:192-194` | Ba mục knowledge có tiêu đề tiếng Việt dài trên một file: gợi ý chỉ còn một mục (hoặc chỉ tiêu đề và "còn nữa"), trong khi file đã bị đánh dấu là đã gợi ý. | needs decision |
| 26 | Compliance | Nit | `plugin/core/events/stop.ts:27` | Lời nhắc dừng lượt ghi "xem skill remember"; Codex và Antigravity mang skill tên `ctxhub`. Cùng loại với "skill note" trong `render.ts:128`. | needs decision |
| 27 | Bugs | Nit | `src/notes.ts:38-47` | `agent` như `"Claude Code"` hoặc `""` làm cả ghi chú bị từ chối 422 dù trường chỉ để tham khảo; mô tả tool không nêu mẫu hợp lệ. | needs decision |
| 28 | Bugs | Nit | `src/knowledge.ts:135-136` | Tiêu đề không có chữ Latin hay số và không kèm key bị báo `invalid_field:key` dù người gọi không gửi key. | needs decision |
| 29 | Compliance | Nit | `tests/server-knowledge.test.ts:24,549,577` | Test mới tạo user tên trùng tên chủ repo. | fixed 80d8638 |

Còn 6 Nit không liệt kê thành hàng (vượt giới hạn của rubric).

Thiếu test: `supersedes` từ mục không active; ký tự đặc biệt FTS với kind `knowledge`; gợi ý file mà mục đầu không vừa.

Điểm mạnh được xác nhận bằng phép thử: mở cơ sở dữ liệu schema cũ bằng mã mới giữ nguyên `submissions`, `work_notes`, `chunks` (chỉ thêm cột `agent`); mục retire/superseded/phiên bản cũ không lọt vào khối trạng thái, gợi ý file hay recall; đầu vào FTS có `"`, `*`, `:`, `(`, `NEAR(` và chuỗi 100 KB không gây lỗi; đường tool và stop của Claude Code tương đương sau khi tách nhiều file; recall tệ nhất 1.970 byte.

Phân loại ledger: mọi Ruling của Task 20–28 đứng vững, trừ "rewrite giữ trạng thái" khi có `supersedes` (#22) và dòng log tool cũ (#23, nâng lên Important). Các minor (deferred) đúng mức Nit; ba mục không còn áp dụng vì đã được sửa trong range.

## Declined to judge
- Mọi thứ chỉ một phiên Codex hoặc Antigravity thật, có đăng nhập, mới cho thấy; cả hai installer mới chạy với bản thay thế.
- `executionNum` của agy có về 0 ở tin nhắn thứ hai của một hội thoại không: mọi quan sát là một lượt. Nếu không về 0, lời nhắc dừng lượt không bao giờ chạy lại và agy không có ghi chú cuối phiên.
- Codex có bắn `PostToolUse` cho `apply_patch` thất bại không (hợp đồng ghi chưa thử); nếu có, `adapters.ts:82` ghi một lần sửa ma.
- Hai tiến trình ghi cùng lúc: không đặt `busy_timeout`; server là một tiến trình đồng bộ và có ràng buộc UNIQUE.
- Chi phí `staleOf` (`src/knowledge.ts:306-310`) trên index hàng nghìn commit: chưa đo.
- `src/queries/search.ts:47` không giới hạn số từ: truy vấn 102 KB mất 9,5 giây trong `search()`; phần dựng truy vấn không đổi trong range này.
- `docs/data-format.md` so với mã ngoài những gì test đã khẳng định; bộ test đầy đủ (không chạy).

## Verdict
Ready to merge: With fixes — Lớp knowledge, việc nâng cấp cơ sở dữ liệu và các adapter đứng vững khi thử, nhưng khai `supersedes` từ một mục không active âm thầm loại cả hai mục khỏi mọi phiên. Văn bản chưa che còn trong `tool_log` cũ và việc thiếu che ở phía máy người nộp cần quyết định của chủ repo.
