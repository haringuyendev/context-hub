# Review: Agent tự nhớ repo qua context hub
Range: 0769120..95d0a8b (Task 1–14; Task 15 chưa làm, nằm ngoài range). Reviewer: subagent độc lập (Claude Fable 5.2, model mạnh nhất có sẵn). Ngày: 2026-11-17. Pass và mức độ theo REVIEW.md.

Reviewer đọc mọi file nguồn mới tại HEAD và diff từng file đã sửa theo nhiều lượt, chạy `bun test` (438 pass, 0 fail) và `bunx tsc --noEmit` (sạch), chạy hai phép thử trên repo tạm. Chưa mở: `plugin/core/types.ts`, `plugin/templates/work-note.md`, `scripts/hook-probe/*`, `tests/fixtures/mini-web/*`, diff của plan.md và progress.md; phần lớn file test chỉ đối chiếu tên; `README.md`, `docs/local-run.md`, `docs/hook-contract.md` đọc một phần.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | `engine/enroll.ts:87-93`; `plugin/core/repo.ts:108` | Sau khi ghi danh, `.ctxhub/` không được loại khỏi git: lệnh ghi danh ghi `.ctxhub/repo.json` mà không đụng `info/exclude`, và plugin trả về sớm khi cache còn mới nên không gọi `ensureExcluded`. Phép thử: `git status` hiện `?? .ctxhub/` sau khi mở phiên. Trong 24 giờ đầu ở mỗi repo đã ghi danh, `git add -A` sẽ commit nhật ký phiên, ghi chú đang chờ và `repo.json`. Phải sửa trước Task 15. | open |
| 2 | Bugs | Important | `plugin/core/work.ts:27-35` | Commit kéo về bằng pull bị tính là việc của phiên (lọc theo email và ngày của người commit). Pull dạng merge: phiên không sửa gì vẫn bị yêu cầu ghi chú cho "0 file, 1 commit". `pull --rebase`: commit local cũ được phát lại và file của nó bị ghi là việc của phiên. Trái R7 và Review Focus 2. | open |
| 3 | Bugs | Important | `plugin/core/work.ts:27` | Đường dẫn có ký tự ngoài ASCII bị lưu ở dạng git trích dẫn (`"t\303\240i-li\341\273\207u.md"`), vì `git log --name-only` chạy không có `-z`. Tham chiếu của ghi chú, `hub_file` và phép đếm cũ/mới không bao giờ khớp với các file đó. | open |
| 4 | Bugs | Important | `plugin/hooks/stop.ts:110` | Ngân sách 1,7 giây của hook dừng lượt là mới và bao luôn yêu cầu ghi chú cho BA đã có từ trước. Ở repo chậm, cả hai yêu cầu biến mất im lặng, và `last_note_at` có thể đã được đặt, làm tắt yêu cầu ghi chú trong 30 phút. Chưa có test độ trễ cho Stop. | open |
| 5 | Security | Important | `plugin/core/repo.ts:110`; `engine/enroll.ts:69` | URL origin nguyên bản được gửi lên hub, trong query string của GET và trong body của POST. Remote dạng `https://oauth2:<PAT>@gitlab…` đưa credential git vào URL của hub (và vào log proxy khi hub lên VPS). Xảy ra ở mọi hook trong repo có origin mà chưa có cache mới. Phải sửa trước Task 15. | open |
| 6 | Security | Important | `engine/submit.ts:57` | Khi `CTXHUB_URL` không đặt (đường chạy của hook git), `server_url` lấy từ `ctxhub.json` hoặc `.ctxhub/repo.json` của repo, nên một repo chọn được nơi bearer token bị gửi tới. Reviewer ghi "Note, không chặn"; em xếp Important theo hậu quả: token của hub có thể bị gửi ra ngoài. | open |
| 7 | Compliance | Important | `plugin/core/events/tool.ts:46`; `plugin/core/render.ts:107-111` | Gợi ý theo file bật cả với file chỉ có commit mà không có `work-note` nào. R15 nói chỉ gợi ý khi có `work-note` tham chiếu file. Lần đọc đầu của bất kỳ file mới commit nào cũng chèn tới 1 KB, ngược với mục tiêu tiết kiệm token (R24). Test "file with no notes prints nothing" chỉ pass vì file của nó chưa được index. | open |
| 8 | Compliance | Important | `plugin/core/events/session-start.ts:88-99` | Ghi chú đã hiện trong khối đầu phiên không được ghi vào `journal.injected`, nên hook prompt có thể đưa lại đúng ghi chú đó. Trái ràng buộc "một mục đã đưa vào phiên thì không đưa lại". Reviewer để người quyết; em xếp Important vì nó tiêu token lặp ở mọi phiên. | open |
| 9 | Compliance | Important | ledger, ruling Task 13 thứ nhất | Ruling "repo không có origin được ghi danh theo tên trong `ctxhub.json`" mô tả hành vi không có trong code: `engine/enroll.ts:64` từ chối mọi repo không có origin. Ruling đó đã bị ruling thứ hai của Task 13 thay thế; cần ghi rõ trong ledger để không ai đọc nhầm. | open |
| 10 | Bugs | Nit | `plugin/hooks/hooks.json`; `plugin/core/adapters.ts:29` | `hooks.json` khớp cả `NotebookEdit` nhưng adapter không có tool đó, nên mỗi lần sửa notebook sinh một tiến trình vô ích. | open |
| 11 | Compliance | Nit | `plugin/core/render.ts:8` | Dòng "còn nữa" không nêu tên tool để lấy phần còn lại. | open |
| 12 | Bugs | Nit | `plugin/core/repo.ts:62`; `plugin/core/journal.ts:19` | `writeAtomic` bị chép hai nơi. | open |

Rà yêu cầu của reviewer: đạt — R1, R2, R3, R5, R6, R10, R13, R17–R23 (R23 chỉ kiểm khối đầu phiên; R17 không có một test riêng mang tên nó nhưng có test hub tắt và hub không trả lời). Đạt nhưng có lỗi nêu trên — R4 (#1), R8/R9 (#4), R11 (hook git ở repo không có `ctxhub.json` chưa kiểm), R14 (#8). Đạt một phần — R7 (#2, #3), R16 (kết quả ghi chú từ `hub_search` không kèm dấu cũ/mới). Lệch — R15 (#7). Chưa đánh giá — R12, R24 (thuộc Task 15). Task 1–14 đều có mặt.

Ruling trong ledger: xác nhận các ruling về `server_url` trong `repo.json` (kèm #6), `configDir` dùng chung, ba khẳng định test cũ được đổi và hai khẳng định thêm, fixture `files: []`, tên repo duy nhất trong project (hai origin trùng đoạn cuối sẽ đụng nhau), biến thể đ/d, thứ tự TDD, dòng đường dẫn file ghi chú trong khối đầu phiên, mục gác lại của Task 13, và việc review trước Task 15. Bác ruling Task 13 thứ nhất như đã ghi (#9). Nâng mức minor "`.ctxhub/` chưa được loại khỏi git" của Task 13 thành #1; các minor khác giữ nguyên.

Cần kiểm trong Task 15: thời gian của hook dừng lượt và `git status -uall` trên `his-server`; độ trễ hook trên dữ liệu thật (bảng `files` chưa có index theo đường dẫn, `pathHits` không có `LIMIT`, dữ liệu test độ trễ là 35 bản của một repo nhỏ); hook khi server đang bận ingest; checkout đứng sau hub (index bị thử lại mỗi lần mở phiên); chi phí token của gợi ý chỉ có commit; chất lượng tìm kiếm cho BA khi có thêm kết quả theo tên file; hook git ở repo không có `ctxhub.json`; hai phiên cùng lúc (outbox dùng chung, mỗi phiên bị tính commit của phiên kia).

## Declined to judge
- Tin cổng loopback: plugin gửi token cho bất cứ thứ gì trả lời `/health` ở cổng đã cấu hình. Chấp nhận được trên máy một người dùng; spec không nói về máy nhiều người dùng.
- `serve` chạy tay mặc định nghe ở `0.0.0.0`: có từ trước và do plan quy định; tự khởi động thì nghe ở 127.0.0.1.
- Phân quyền đọc ghi chú theo vai (BA đọc được `work-note`): spec chỉ giới hạn việc nộp.

## Verdict
Ready to merge: With fixes — Kiến trúc vững và có test tốt (ngân sách thời gian của hook, không mất ghi chú, tra cứu an toàn với ký tự đặc biệt, giới hạn byte, sao lưu và khôi phục). Phải sửa #1 và #5 trước khi Task 15 đụng repo thật, #2 và #3 trước khi merge, có quyết định về #7, và sửa ghi chép ở #9.
