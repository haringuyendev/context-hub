# Intent: nộp index không còn quét toàn bảng trong khóa ghi
Author: Hai (admin). Status: draft. Source: idea (Hai báo hub chậm, tool timeout, 2026-12-09).

## Problem
Hub thật (`~/.ctxhub/data/hub.sqlite`, 4,7 GB, 26 repo / 221 nhánh, 1,93 triệu node, 208k chunk) chậm, tool MCP thỉnh thoảng timeout. Lấy mẫu stack server: một lần nộp index giữ khóa ghi `Store::write` trong khi `relink_contracts` quét tuần tự bảng `node`; 10 luồng `enroll_repo`/`ingest_work_note` chờ khóa. Đo trên bản sao DB: nộp repo `context_hub` mất ~115 s (cache nguội ~10 phút), vượt timeout 120 s của client.

## Proposed outcome
- Nộp index một repo nhỏ xong trong vài giây; ghi chú, ghi danh, phiên không còn phải chờ hàng phút sau một lần nộp.
- Index `chunk(rsk)` và `node(rsk) WHERE kind = 'contract'`, tự có trên DB cũ khi mở.
- Lọc theo project bằng khoảng `rsk >= 'p|' AND rsk < 'p}'`; ghép contract bằng bảng băm, kết quả cạnh `contract_link` giữ nguyên.

## Affected users and systems
Mọi người dùng hub local (Claude Code, Codex, Antigravity qua plugin); `ctxhub-store` (ingest, feature_search, schema); server `POST /api/submit` và các tool ghi.

## Current system
- `relink_contracts` và `feature_search::project_states`/headings lọc `rsk LIKE 'p|%'`: LIKE không phân biệt hoa thường nên SQLite không dùng index → quét hết `node`/`chunk`.
- `chunk` không có index theo `rsk`: `replace_chunks` và `summary::chunk_files_by_feature` quét toàn bảng.
- `relink_contracts` ghép consumer × provider bậc hai (~8 s ở medviet, 13k contract).
- `rebuild_feature_search` đọc dữ liệu mọi nhánh của project (~30 s ở medviet) — ngoài phạm vi.

## Constraints
- Không đổi `user_version`; binary cũ vẫn mở được DB.
- Không đổi kết quả truy vấn hay cạnh contract.
- Không chạy thử trên `~/.ctxhub/data` thật; cài lên máy thật phải hỏi Hai trước (backup trước).

## Open questions
- Thu hẹp `rebuild_feature_search` và dọn nhánh cũ (221 nhánh) làm change riêng hay gộp?
- Lần mở đầu dựng index mất 1–2 phút trong khi `ensure_server` chỉ chờ 3 s: khởi động tay khi triển khai là đủ?
