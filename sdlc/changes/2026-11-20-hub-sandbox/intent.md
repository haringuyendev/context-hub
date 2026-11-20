# Intent: Hộp cách ly output trong Context Hub (thay context-mode)
Author: Hai (chủ repo). Status: accepted (Hai, 2026-11-20). Source: idea.

## Problem
- Lời anh Hai (2026-11-20): "Sao cái này không tích hợp luôn vào context-hub đi em nhỉ?" (về việc giữ output lớn ngoài ngữ cảnh: log dài, output test, file JSON lớn).
- Hiện phải cài thêm context-mode chỉ để làm việc đó. Intent của change 2026-11-18-hub-hop-nhat đã đặt mục tiêu "hub có khả năng giảm token như context-mode" và "không cần phải cài context mode hay deja nữa"; change đó chỉ làm được phần câu trả lời của chính hub gọn trong 4 KB.
- Benchmark 2026-11-20 trên máy anh Hai: Claude Code chỉ bật hub tốn $0,77 cho 5 câu, bật thêm context-mode tốn $0,85; Codex chỉ bật hub 114,7k token, bật thêm deja và gitnexus 159,2k token. Nhiều công cụ cùng lúc làm agent tra lan man hơn.

## Proposed outcome
- Context Hub tự làm được việc của context-mode: lệnh hay đọc file ra output lớn được chạy trong hộp cách ly, toàn bộ output cất vào kho cục bộ, agent chỉ nhận phần cần, và tìm lại được phần còn lại sau mà không chạy lại.
- Anh Hai tắt được context-mode mà không tốn ngữ cảnh hơn.
- Lần này chỉ làm cho Claude Code (anh Hai, 2026-11-20: "Làm cho Claude code trước thôi!"). Codex và Antigravity để change sau.
- Nơi cất (anh Hai, 2026-11-20: "Kho output nếu cần thiết thì đặt trên máy dev, cái nào không cần thiết thì mới đặt ở server"): output gốc và chỉ mục tìm lại nằm trên máy dev, tự dọn theo phiên hoặc sau vài ngày; output thô không bao giờ lên server. Server chỉ nhận số đo (kích thước gốc và kích thước agent nhận, vào bảng usage) và kết luận ngắn đã che secret qua sổ phiên. Hệ quả chấp nhận: máy hay agent khác không tra lại output thô; dùng lại lâu dài vẫn qua sổ phiên, ghi chú, tri thức.
- Hook chặn lệnh như context-mode (anh Hai chọn 2026-11-20: "Chặn như context-mode"): lệnh shell hay đọc file có thể ra output lớn bị chặn và chỉ sang tool cách ly.

Giả định của Claude (chưa phải lời anh Hai):
- "Thành công" đo bằng bộ đo `bench/` có sẵn: cấu hình chỉ hub (bản mới) không tốn hơn cấu hình hub + context-mode hiện tại, trên cùng bộ câu.

## Affected users and systems
- Người dùng: anh Hai, trên máy của mình.
- Agent: Claude Code. Codex và Antigravity ngoài phạm vi lần này.
- Hệ thống: plugin `plugin/` (hook, cầu nối MCP), server Context Hub (`src/`).

## Current system
- Hub v0.2.0 (master, 2026-11-20): mọi tool đọc trả tối đa 4.096 byte (`get`/`recall` 8.192), lật trang bằng `more` (`src/reply.ts`); không đụng tới output của các lệnh khác.
- Hook của plugin không chặn hay sửa lệnh của agent (luật trong AGENTS.md "Hook không bao giờ chặn hay sửa lệnh của agent"); bộ đo có `bench/guard-git.ts` chặn lệnh nhưng chỉ trong benchmark.
- Tool `hub` là chỉ đọc (readOnlyHint true) để agent chạy không người trực gọi được; một tool chạy lệnh không chỉ đọc.
- context-mode 2.2.0 đang cài cho Claude Code; gitnexus đã tắt 2026-11-20.

## Constraints
- Viết lại từ đầu, không chép mã context-mode: Context Hub hướng tới mã nguồn mở có giấy phép riêng.
- Luật AGENTS.md "hook không chặn hay sửa lệnh" phải được sửa có chủ đích trong change này (anh Hai đã chọn chặn).
- Output cất vào kho đi qua bộ che secret; không lấy gì từ `.env`, chứng chỉ, file khóa; log chỉ ghi kích thước.
- Hook vẫn phải nhanh (p95 dưới 300 ms) và không làm hỏng phiên khi lỗi.
- Tool chạy lệnh tách khỏi `hub` (để `hub` vẫn chỉ đọc).

## Open questions
- Chặn những lệnh nào: mọi Bash/Read/Grep có thể ra output lớn, hay theo ngưỡng kích thước?
- Có cần công tắc tắt chặn theo repo hoặc theo phiên không?
