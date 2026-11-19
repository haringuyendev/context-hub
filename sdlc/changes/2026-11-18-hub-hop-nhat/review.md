# Review: Context Hub hợp nhất (lát 0–4)

## Lát 0–1 (điểm dừng Task 18, 2026-11-19)
Phạm vi: df49272..db00271. Reviewer độc lập (model mạnh nhất), theo REVIEW.md, spec R1–R18, plan.
- Important I1: `hub_feature` (không section) vượt trần 4.096 byte khi tính năng có nhiều tên gọi hoặc nhánh (đo 5.248 byte) — đã sửa ở db00271 (giữ 5 mới nhất + tổng; `pageObject` cắt phần nền khi gần chạm trần). Re-review: ADDRESSED.
- Minor M1: `versions` của mục tri thức không cắt được; câu truy vấn dài lặp lại trong `more.args` — đã sửa ở db00271 (10 phiên bản mới nhất + tổng; `hub_search` từ chối truy vấn > 500 ký tự, `hub_features` cắt bản lặp còn 500). Re-review: ADDRESSED; còn một Minor: trang 2 của `hub_features` với truy vấn > 500 ký tự dùng bản đã cắt.
- Minor M2–M4 (hoãn): hình dạng câu trả lời mảng trần/`{items, more}` khác nhau giữa trang; con trỏ theo tiến trình, `ref` không kiểm quyền (như `source` cũ); token hub của bộ đo có quyền ghi.
- Kiểm: chỉ ba file test cũ bị đổi, mọi khẳng định đổi đều nằm trong danh sách được phép; plugin/codex/antigravity/desktop không đọc hình dạng cũ.
- Test: 830 pass / 5 skip / 0 fail; `bunx tsc --noEmit` sạch.
Kết luận lát: sẵn sàng cho lát 3. Phần đo mốc (Task 18 Step 1–4) chờ anh Hai cho phép khởi động lại hub thật.

## Lát 3 (điểm dừng Task 28, 2026-11-19)

**Kết luận: cần sửa** (1 Important, 6 Minor, không Critical). Reviewer: Opus, khoảng commit 493c7a6..9f7505e (Task 19–27).

- **S3-I1 · Important** · `src/mcp.ts` nhánh rơi về của `hub_impact`: khi không có đồ thị, câu trả lời theo tên không báo "chưa có đồ thị", không có `epistemic`, không có `staleness`; agent có thể kết luận "ít nơi gọi, an toàn" (R24 cấm). → Đã sửa (6aea5dd): thêm `graph: "absent"`, `reason`, `epistemic` cận dưới, `staleness`.
- **S3-M1 · Minor** · R25 `staleness` trên mọi câu trả lời code: phần lớn thuộc Task 36 (tool `hub` nhận `head`). → Ghi vào brief Task 36.
- **S3-M2 · Minor** · `graph-impact.ts:44-45` `head` là tổ tiên của commit đã index (máy chưa pull) trả `diverged`. → Hoãn tới review cuối (spec chỉ có 4 giá trị).
- **S3-M3 · Minor** · lý do "lời gọi chưa phân giải" bật cho mọi câu trả lời khi repo có bất kỳ dòng `g_unresolved` (his-server 5.905). → Sửa cùng S3-I1: chỉ bật khi khớp đích.
- **S3-M4 · Minor** · impact đi cả cạnh `calls` độ tin thấp, `Reached` không mang `confidence`, cạnh đoán làm phồng `risk`. → Hoãn (cờ `resolution: "by-name"` đang che).
- **S3-M5 · Minor** · `findFlows` trả `more.tool = "find_flows"` (tool chưa có). → Ghi vào brief Task 36.
- **S3-M6 · Minor** · trần 50 MB áp trên bản gzip (1,9 MB ở his-server, dư khoảng 25 lần); rủi ro thật là server không giới hạn kích thước sau giải nén. → Hoãn (có từ trước).

Đã kiểm: tsc sạch; 128 test lát 3 pass; interface engine → index → ingest → query khớp; verb viết hoa và `normalizeRoute` thống nhất; chỉ lần nộp mới nhất mỗi repo–nhánh; đồ thị qua bộ che secret; không lưu mã nguồn (R19); `engine` không import `src`; chỉ thêm gói `tree-sitter-typescript` 0.23.2; mỗi R19–R27 có test (R23 qua tool chờ Task 36).

## Lát 2 (điểm dừng Task 35, 2026-11-19)

**Kết luận: cần sửa** (1 Important, 4 Minor). Reviewer: Opus, Task 29–35 kèm nối matcher.

- **S2-I1 · Important** · `src/db.ts:261`, `src/sessions.ts:155`: xóa sổ phiên 365 ngày chỉ chạy khi mở DB hoặc khi có bản ghi mới; hub nhàn rỗi giữ bản ghi quá hạn và vẫn đọc được (R29). → Đã sửa (bd729df): xóa khi đọc và theo hẹn giờ mỗi giờ.
- **S2-M1 · Minor** · `src/candidates.ts`: ứng viên pending/rejected giữ lời người dùng quá 365 ngày. → Sửa cùng I1.
- **S2-M2 · Minor** · `candidate UNIQUE(record_id)`: id bản ghi có thể dùng lại sau khi xóa hết. → Hoãn tới review cuối.
- **S2-M3 · Minor** · `plugin/core/session-log.ts` `trimQueue`: hàng đợi 1 MiB bỏ bản ghi cũ không ghi log. → Sửa.
- **S2-M4 · Minor** · `src/db.ts:224`: dựng lại bảng knowledge dựa vào chuỗi CHECK đúng nguyên văn; khác khoảng trắng thì lặp mỗi lần mở. → Sửa (thêm kiểm, chấp nhận khoảng trắng).

Đã kiểm: danh tính bản ghi khớp hook → file theo lô → gộp dưới khóa → outbox → server (agent, session, epoch, seq); secret không vào SQLite/log/gói chuyển giao (RF6); hub tắt không chặn hook, hàng đợi có trần, gửi bù một lần (RF7); khung kín (RF8); chỉ dev/admin; migration an toàn; plugin chỉ import plugin; p95 lúc máy rảnh ≤163 ms.

## Lát 4 (điểm dừng Task 42, 2026-11-19)

**Kết luận: đã sửa xong** (2 Critical, 4 Important, 2 Minor ban đầu). Reviewer: Opus, Task 36–41.

- **S4-C1 · Critical** · `hub` mang readOnlyHint false vì có mode note nên agent chạy không người trực không gọi được. → Hai quyết: bỏ mode note, `hub` chỉ đọc (b57786c).
- **S4-C2 · Critical** · note của `hub` ghi nguyên văn vào tool_log. → Sửa (1193b18), rồi mode note bị bỏ.
- **S4-I1 · Important** · tool_log ghi nguyên văn câu hỏi. → Hai cho đổi khẳng định cũ; mọi q/query/text chỉ ghi kích thước (b57786c).
- **S4-I2 · Important** · `hub` find với đường dẫn file không trả dữ liệu như hub_file. → Sửa (1193b18).
- **S4-I3 · Important** · gợi ý sửa lỗi đưa ra bất kỳ lệnh nào. → Danh sách cho phép build/test/setup, chặn $( ), backtick, redirect, pipe vào shell, make chỉ build/setup (1193b18, bc35619, 1fb9f9e).
- **S4-I4 · Important** · bộ đo chỉ đúng câu "làm tiếp" ở lượt đầu. → Seed trước mỗi lượt với epoch mới (1193b18).
- **S4-M1 · Minor** · gợi ý file gọi 2 lần mạng song song. → Hoãn tới review cuối.
- **S4-M2 · Minor** · recall theo id không cắt bản ghi. → Sửa (1193b18).

Kiểm: full suite 1151 pass / 0 fail, tsc sạch (load 2,9).

## Findings
Review cuối toàn nhánh chưa chạy. Finding theo lát nằm ở các mục "Lát 0–1" và "Lát 3" phía trên; minor hoãn và ruling ở ledger `.ai-sdlc/sdd/2026-11-18-hub-hop-nhat/ledger.md`.

## Declined to judge
Chưa có (điền khi review cuối toàn nhánh).

## Verdict
Đang build: lát 0–1, 3, 2 và 4 đã qua điểm dừng (S3-I1 đã sửa ở 6aea5dd). Kết luận toàn nhánh chờ review cuối sau Task 43.
