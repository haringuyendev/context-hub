# Báo cáo hiệu năng: bản Bun (0.6.0) và bản Rust (1.0.0)

Đo theo R29 (spec.md). Theo quyết định của Hai (2026-11-27), số đo chỉ để báo cáo, không chặn việc chuyển bản; chỉ số nào chưa đạt được ghi nguyên nhân và việc tối ưu thêm thành change sau.

## Cách đo

- Máy: Intel Core i7-8569U (x86_64, 8 luồng), macOS. Máy dùng chung với nhiều phiên khác nên tải thay đổi: **load average 5 đến 8** lúc đo Bun (`perf-bun.json`), **4,9 đến 5,9** lúc đo Rust (`perf-rust.json`). Số tuyệt đối có nhiễu; so sánh Bun với Rust trên cùng dữ liệu là chính.
- Lệnh chung (khác nhau chỉ ở `--side`; bản Rust thêm `--symbol CancelPresHIS` để dùng đúng ký hiệu mà phép đo Bun đã dùng):
  `bun bench/compare.ts perf --side bun|rust --repo . --repo ~/MedViet/Backend/his-server --hub <bản sao hub> --out <json>`
- Dữ liệu (lệch nhỏ so với chỉ thị "bản sao mới": dùng lại đúng bản sao của lần đo Bun để hai bên đo trên cùng dữ liệu): cùng một bản sao nhất quán của hub thật (`sqlite3 -readonly .backup` của `~/.ctxhub/data/hub.sqlite` + `cp -R submissions`, db 524 MB, 70 `repo_state`). Harness copy lại vào thư mục tạm; bên Rust chạy `ctxhub admin migrate` trên bản copy đó trước (117 s). Hub thật, `~/.ctxhub`, `~/.claude` và repo his-server không bị ghi (his-server chỉ đọc).
- Repo index: `.` (worktree context_hub, **cây trước khi xóa code Bun**, để cả hai bên index cùng một cây) và his-server. Hub tool gọi vào project `medviet`, repo `his-server`, ký hiệu `CancelPresHIS`.
- Bản Bun đo xong trước khi gỡ (Task 33 Part A); bản Rust đo ngay sau đó, trước khi xóa. Mã Bun giờ nằm ở tag `v0.6.0-bun`; `bench/compare.ts` chạy phía Bun từ một checkout của tag đó khi đặt `CTXHUB_BUN_ROOT`. Nhờ vậy đo lại đối chiếu index his-server liền nhau (mục dưới).

## Bảng R29

| Chỉ số | Bun | Rust | Mục tiêu R29 | Đạt? |
|---|---|---|---|---|
| RSS server lúc rảnh (hub thật 524 MB) | 151,3 MB | 43,8 MB | ≤ 40 MB | Chưa (gần: 43,8; giảm 71% so với Bun) |
| RSS cầu nối lúc rảnh | 35,9 MB | 4,1 MB | ≤ 10 MB | Đạt |
| Hook p95, `plugin-latency` (35 repo, 100 ghi chú), build release, tải 7 đến 18 | Bun: không đo lại (ngưỡng test 300 ms) | session start 95, prompt 55, file 75, shell 20, sandbox pre 48 / post 60, file từ thư mục cha 83 ms | ≤ 60 ms mỗi loại | Chưa cho session start (95) và file (75); đạt cho prompt (55), shell (20), sandbox pre/post (48, 60 sát). Cả sáu loại nằm dưới 300 ms, nghĩa là test hiện có vẫn đạt khi máy bận |
| Hook p95 trên hub thật (524 MB, 70 repo), ms (p95; median) | session start 468 (266); prompt 249 (196); Read 539 (378); Edit 569 (414); Bash 103 (86); stop 117 (97) | session start 1438 (252); prompt 89 (72); Read 250 (196); Edit 178 (154); Bash 14 (13); stop 43 (40) | (không có mục tiêu riêng; R29 chỉ đặt cho hub 35 repo) | Chỉ để tham khảo: 5 trong 6 loại nhanh hơn Bun 2,2 đến 7,4 lần; session start p95 kém hơn do hook bị treo bởi ingest (Nguyên nhân 3), đã sửa: p95 300 ms sau sửa |
| `index --full` repo context_hub: thời gian | 3,3 s | 3,5 s (cây đo chung); 2,2 đến 2,8 s trên cây sau khi gỡ Bun (581 file, tải 17) | ≤ 3 s | Chưa trên cây đo chung với Bun; đạt trên cây sau chuyển bản |
| `index --full` repo context_hub: đỉnh RSS | 485 MB | 186 MB (159 đến 165 MB trên cây sau chuyển) | ≤ 200 MB | Đạt |
| `index --full` his-server: thời gian so với Bun | 21,4 s | 6,3 s = 29% | ≤ 40% | Đạt ở phép đo perf; chưa ổn định: đo liền nhau 3 lần (parity, cùng tải) cho 61%, 46%, 42% (Bun 14,7 / 16,6 / 16,7 s, Rust 9,0 / 7,6 / 7,0 s) |
| `index --full` his-server: đỉnh RSS | 1005 MB | 293 MB | (không có mục tiêu) | Giảm 71% |
| `hub` find p95 phía server (hub thật, his-server) | 1086,2 ms | 705,6 ms | ≤ 50 ms | Chưa (nhanh hơn Bun 35%) |
| `hub` symbol p95 | 21 ms | 63,9 ms | ≤ 50 ms | Chưa (chậm hơn Bun) |
| `hub` impact p95 | 46 ms | 83 ms | ≤ 50 ms | Chưa (chậm hơn Bun) |

Chỉ số phụ: Bun ghi 3568 / 1463 / 586 byte cho find / symbol / impact, Rust ghi 3632 / 1463 / 586 byte (`perf-rust.json`): symbol và impact trả đúng cùng số byte như Bun, find nhiều hơn 64 byte. (Bản báo cáo trước ghi nhầm 3009 / 1132: đó là số của lần đo Rust đầu, chọn ký hiệu khác.)
Parity his-server (Task 32): endpoints 517, handlers 132, entities 197, flows 3468 đều bằng nhau; symbols 14660 (Bun) và 14631 (Rust), calls 11596, routes 609; `parity: ok`. Cả ba lần đo liền nhau ở trên cũng `parity: ok`.

## Nguyên nhân các chỉ số chưa đạt

Chưa profile sâu; đây là cái đo được và suy luận có đánh dấu.

1. **RSS server 43,8 MB (mục tiêu 40).** Số đo ngay sau khi server sẵn sàng, chưa có truy vấn. Sau 270 lần gọi `hub` (3 vòng x 3 mode x 30) thì RSS lên 78 MB (bộ đệm trang SQLite và kết quả). Mục tiêu 40 MB đặt khi chưa đo; chênh 3,8 MB trên một tiến trình đã nhỏ hơn Bun 3,5 lần. Suy luận: bộ nhớ nền của SQLite (bộ đệm, statement đã chuẩn bị) và runtime; chưa kiểm.
2. **Hook p95 35 repo: session start 95 ms và file 75 ms (mục tiêu 60).** Đo lúc load average 7 đến 18 trên máy 8 luồng; `prompt` 55 ms và shell 20 ms đã đạt dù tải như vậy. Các hook này mỗi lần là một tiến trình mới gọi HTTP tới server; phần lớn thời gian là khởi động tiến trình và vòng HTTP, nên nhạy với tải. Cần đo lại trên máy rảnh để biết chắc.
3. **Hook session start p95 1438 ms trên hub thật (median 252): đã tìm ra nguyên nhân và sửa (commit 1f832fa).** Hook ở repo mà hub giữ commit cũ hơn HEAD sẽ chạy một việc nền `index run` rồi `index submit`; ingest bản nộp giữ **kết nối ghi duy nhất** của server nhiều giây (his-server trên hub 524 MB: khoảng 30 giây, trong đó `summary` 19,9 s, `relink_contracts` 3,9 s, `discovery` 3,1 s, `chunks` 1,2 s). `GET /api/handoff` (mỗi lần mở phiên) đọc qua chính kết nối ghi đó, và mọi lần gọi tool MCP ghi dòng `tool_log` và `usage` cũng qua nó, nên xếp hàng sau ingest; hook chờ tới ngân sách `BUDGET` = 1700 ms rồi bỏ cuộc (đó là hằng số 1713 ms). Chứng minh trên bản sao mới `hub-copy3` (copy nhất quán của ~/.ctxhub/data, đã `admin migrate`, không ghi gì dưới ~/.ctxhub), thăm dò mỗi 50 ms trong lúc một `index submit` his-server chạy 20 giây:
   - Trước sửa: `/api/handoff` bị chặn **20 137 ms**; `/mcp` `hub` symbol và `POST /api/session/records` bị chặn **27 247 ms**; `/api/state`, `/api/file` (đọc thuần) không bị (tối đa 78 ms).
   - Hook thật `SessionStart`, hub bản sao với commit của repo bị đặt cũ (để hook tự bật việc nền), 30 lần x 3 lần khởi động server mới, bản build trước sửa: p95 **1718, 1718, 1714 ms** (mỗi lần khởi động có 2 đến 3 lần dính đúng ngân sách 1700 ms).
   - Sau sửa, cùng kịch bản (việc nền chạy và nộp thật, 1 hoặc 2 lần ingest trong lúc đo): p95 **369, 430, 367 ms**, max 432 ms, không còn lần nào ở 1700 ms. Đo hub thật bằng harness perf: session start p95 **300 ms** (median 255), trước đó 1438 và 1715.
   Sửa: handoff và `get_session` đọc bằng kết nối đọc (chỉ lần dọn session mỗi giờ mới cần kết nối ghi, và `Store::open` đã đánh dấu là vừa dọn); `Store::write_or_defer` cho dòng log và usage (không bao giờ chờ, ghi khi kết nối ghi rảnh); `summary::recompute` đọc file chunk của tài liệu và ghi chú một lần thay vì quét mọi chunk cho mỗi tính năng và mỗi cụm (19,9 s xuống 0,2 s); nên ingest his-server còn khoảng 4 giây và submit 6 giây (trước đó 32 giây). Còn lại: `POST /api/session/records` là ghi thật nên vẫn chờ ingest (tối đa 4,9 s sau sửa; hook không chờ nó). Có `CTXHUB_REQ_LOG=1` để thấy thời gian từng request và từng pha ingest (chỉ tên và ms).
4. **index context_hub 3,5 s (mục tiêu 3).** Trên cây đo chung với Bun (còn nguyên mã TS, ~820 file) Rust chậm hơn Bun một chút (3,5 so với 3,3 s) vì repo nhỏ (suy luận, chưa profile): thời gian bị chi phối bởi phần chạy tuần tự (lịch sử git, dựng đồ thị) hơn là phân tích file. Trên cây sau khi gỡ mã Bun (581 file) đo được 2,2 đến 2,8 s dù máy tải 17, nên mục tiêu đạt trong thực tế sau chuyển bản.
5. **index his-server so với Bun: 29% đến 61% tùy lần đo (mục tiêu 40%).** Đo liền nhau 3 lần: tỉ lệ giảm dần từ 61% xuống 42% khi tải máy giảm, tức phụ thuộc mạnh vào tải. Một lần Rust cho `user` 10,6 s trên `real` 8,1 s (8 luồng), nghĩa là chỉ dùng khoảng 1,3 lõi: phần lớn thời gian vẫn chạy tuần tự (suy luận: bước gom và giải quyết đồ thị trên 14,6 nghìn ký hiệu, lịch sử git). Song song hóa các bước này là việc tối ưu tiếp theo.
6. **`hub` find / symbol / impact (mục tiêu 50 ms).** Trước sửa, đo ổn định (3 vòng x 30 lần): median / p95 find 577 đến 621 / 656 đến 717 ms, symbol 45 đến 54 / 47 đến 67 ms, impact 69 đến 73 / 77 đến 132 ms. symbol và impact trả đúng cùng số byte với Bun (1463 và 586; find chênh 64 byte: 3632 so với 3568), nên chênh thời gian không phải do làm nhiều việc hơn. **symbol: nguyên nhân tìm ra và đã sửa (1f832fa)**: bảng `node` (327 nghìn dòng) chỉ có chỉ mục duy nhất (rsk, kind, key); tìm theo tên, tên đầy đủ hay file là `SCAN node` (`EXPLAIN QUERY PLAN`). Thêm ba chỉ mục (rsk, kind, name), (rsk, kind, qualified), (rsk, file): symbol median 38 xuống 1 ms trên bản sao; harness perf sau sửa **symbol p95 1,6 ms** (đạt, trước 63,9). **impact (84,1 ms) và find (568 ms) vẫn chưa đạt**: thử chỉ mục không đổi được impact (57 xuống 57 ms) nên nó chậm ở chỗ khác (truy vấn đồ thị `graph_impact.rs` dùng `json_extract` trên `attrs` và duyệt cạnh, find gom nhiều nguồn); cần profile riêng, việc cho change sau.

## Sau vòng sửa (commit 1f832fa), Rust, harness perf, cùng tham số, load average 11,9 trước và 4,9 sau (`perf-rust-after-fix.json`)

| Chỉ số | Rust trước | Rust sau | Mục tiêu | Đạt? |
|---|---|---|---|---|
| Hook session start p95 (hub thật) | 1438 ms | 300 ms | (không có mục tiêu riêng) | Hết treo |
| `hub` symbol p95 | 63,9 ms | 1,6 ms | ≤ 50 ms | Đạt |
| `hub` impact p95 | 83 ms | 84,1 ms | ≤ 50 ms | Chưa |
| `hub` find p95 | 705,6 ms | 568 ms | ≤ 50 ms | Chưa |
| RSS server lúc rảnh | 43,8 MB | 47,3 MB | ≤ 40 MB | Chưa (chỉ mục mới thêm vài MB bộ đệm) |
| index context_hub | 3,5 s (cây chung) | 2,3 s, 163 MB (cây sau chuyển) | ≤ 3 s, ≤ 200 MB | Đạt |
| index his-server | 6,3 s, 293 MB | 5,6 s, 307 MB | ≤ 40% Bun | 26% của số Bun 21,4 s trong lần đo perf |

## Ghi chú

- Hai phép đo Rust đã chạy: lần đầu để harness tự chọn ký hiệu (chọn ký hiệu khác nên không so được với Bun với symbol/impact), lần hai dùng `--symbol CancelPresHIS`; bảng dùng lần hai. Số lần đầu nằm trong `perf-rust.json` (trường `note`).
- Bản build đo: x86_64 (máy Intel); chưa đo bản arm64.
- Hook p95 35 repo lấy từ `cargo test -p ctxhub-plugin --release --test latency -- --nocapture --test-threads=1`.