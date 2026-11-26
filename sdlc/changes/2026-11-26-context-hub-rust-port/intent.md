# Intent: Context Hub bản Rust: viết lại bản hiện tại, index mọi ngôn ngữ, một đồ thị chung
Author: Hai (owner). Status: accepted (Hai, 2026-11-26). Source: idea.

## Problem
Anh Hai muốn "viết lại hub hiện tại dạng rust để tối ưu hóa về hiệu năng (ram, cpu) và tốc độ chạy hơn", là "phiên bản context_hub hiện tại nhưng dùng rust".

Số đo trên máy anh Hai ngày 2026-11-26 (ps, RSS):
- `src/server.ts`: khoảng 79 MB; lúc đó còn một tiến trình server thứ hai khoảng 22 MB chạy song song.
- `plugin/bin/mcp-bridge.ts`: khoảng 18 MB mỗi tiến trình, 6 tiến trình (mỗi phiên agent một cái), cộng lại khoảng 110 MB.
- Riêng việc khởi động bun (`bun -e 0`) mất 40–60 ms. Hook chạy ở 8 sự kiện của mỗi phiên, lần nào cũng trả khoản này.

Index hiện chỉ hiểu C# và TypeScript. Repo viết bằng ngôn ngữ khác chỉ được lấy danh sách file và các file markdown, không có symbol hay quan hệ gọi hàm. Anh Hai muốn index "được mọi loại" như gitnexus và graphify, và muốn kết hợp cách làm của hai công cụ này "theo hướng hợp lý hơn để tăng tốc độ tìm kiếm cũng như tổng hợp thông tin". Anh Hai nói rõ là chỉ tham khảo cách làm, không sao chép mã, và kết hợp lại để mạnh hơn từng công cụ.

## Proposed outcome
- Có bản Rust thay được bản Bun cho mọi chức năng đang có: server (REST, `/mcp`, 15 tool, `fast_search`, `hub` 8 mode), lệnh admin, `ctxhub-index` (C#, TypeScript, generic, tài liệu, discovery graph, che secret), plugin (hook 8 sự kiện, cầu nối MCP stdio, tự bật server, output sandbox và các tool `hub_*`), cùng gói cài cho Codex và Antigravity.
- Contract bên ngoài giữ nguyên: đường dẫn và định dạng REST/MCP, tên tool, định dạng `index.json.gz`, dữ liệu dưới `CTXHUB_DATA` và `CTXHUB_CONFIG_DIR`, `config.json`/`token`, `ctxhub.json`, biến môi trường. Người dùng chuyển sang bản mới mà không phải nộp lại dữ liệu hay đổi cấu hình.
- Giảm được RAM, CPU và độ trễ so với bản Bun. Đo bằng cùng một cách trước và sau: RSS lúc rảnh của server và cầu nối, độ trễ hook p95, thời gian index một repo thật. Con số mục tiêu chốt ở spec, sau khi đo baseline.
- Index được mọi ngôn ngữ có grammar tree-sitter: định nghĩa, tham chiếu, import và lời gọi hàm theo một mô hình chung. Các bộ trích theo framework (ASP.NET, his-server, Nest, Next, Express…) vẫn còn, chạy chồng lên tầng chung. Repo C#/TS được kết quả ít nhất như hiện nay.
- Code, cụm cộng đồng, tính năng, tài liệu và ghi chú nằm trong một đồ thị chung, thay cho đồ thị code và discovery graph tách riêng như bây giờ. Tìm kiếm và các câu hỏi impact/flow/overview trả lời nhanh hơn bản hiện tại. Khi index, hub tính sẵn phần tổng hợp theo cụm và theo tính năng.
- Index tăng dần: đổi vài file thì không phải index lại cả repo.
- Vẫn nhận `graph.json` của Graphify như hiện nay, để nạp phần tri thức ngoài code.
- Khi bản Rust đạt đủ chức năng thì nó thay bản Bun. Code Bun bị gỡ ở cuối change.

## Affected users and systems
- Anh Hai, dùng cho cá nhân: owner, người dùng chính, người vận hành. Anh Hai nói bản Rust "không có dự tính dùng cho medviet mà tập trung dùng cho cá nhân".
- Các agent anh Hai dùng: Claude Code (plugin `context-hub` 0.6.0), Codex, Antigravity.
- Toàn bộ repo: `src/` (~8.100 dòng), `engine/` (~5.000 dòng), `plugin/` (~5.400 dòng), `codex/`, `antigravity/`, cùng 113 file test.
- Change `2026-11-16-context-hub-rust` (spec v1.1: Postgres, tenancy, proposal; 0/100 task, chưa có code): anh Hai bảo bỏ, chuyển sang `dropped` cùng commit duyệt intent này.

## Current system
- Runtime Bun + TypeScript, không có bước build. Dependency: `hono`, `@modelcontextprotocol/sdk`, `web-tree-sitter` + grammar C#/TypeScript (WASM), `mammoth` (docx), `unpdf` (pdf), `zod` (`package.json`).
- Kiến trúc và các ràng buộc hành vi mô tả ở `AGENTS.md`: bảng `fs_*`, token lưu dạng hash, sandbox (`hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge`), luật Bash deny/ask, `fetch_allow`, `init` ghi `permissions.allow`.
- `hub_exec` chạy script JavaScript/TypeScript của người dùng, có sẵn đối tượng `hub.*`. Hiện bun đảm nhận việc chạy các script này.
- Plugin hiện chỉ có file `.ts` và chạy bằng bun có sẵn trên máy; không có binary, không có bước phát hành theo nền tảng.
- Thư mục `hub/` đang trống (chưa track).
- `engine/walk.ts:6` chỉ nhận đuôi `.cs`, `.sql`, `.md`, `.repx`, `.ts`, `.tsx`. Bộ trích riêng cho từng framework nằm ở `engine/extract/*` và `engine/graph/entry-*.ts`. Ngôn ngữ khác đi qua `engine/generic.ts`, chỉ lấy danh sách file và chunk markdown.
- `engine/graph/discovery.ts` dựng discovery graph bằng Louvain viết bằng TS, hoặc nạp `graph.json` v1 của Graphify (`normalizeGraphifyJson`).
- Ý tưởng của GitNexus (impact theo tầng, mức rủi ro, flow) đã được tham khảo ở change `2026-11-18-hub-hop-nhat` (lát 3, R19–R27).
- Trên máy có `graphify` 0.9.108 (Apache-2.0, dùng tree-sitter cho nhiều ngôn ngữ, phân cụm Leiden) và `gitnexus` 1.6.12 (PolyForm-Noncommercial-1.0.0).
- Test là `bun test`. `tests/plugin-latency.test.ts` giữ p95 hook dưới 300 ms.

## Constraints
- Giữ nguyên hành vi và contract nêu ở Proposed outcome; các quy ước trong `AGENTS.md` vẫn áp dụng (dữ liệu chỉ dưới `CTXHUB_DATA`, token chỉ lưu hash, log không ghi nội dung, không tích hợp hệ thống ngoài).
- Tham khảo cách làm của Graphify và GitNexus, không chép mã của hai công cụ. Bản Rust dùng cho cá nhân, phi thương mại.
- Test hiện có là thước đo hành vi. Test đỏ thì sửa code, không sửa hay xóa test.
- Rust stable (máy có `cargo` 1.94.1). Giả định: vẫn dùng SQLite như hiện tại, không đổi sang Postgres.
- Giả định: build cho macOS (arm64 và x64) trước; Linux và Windows thì spec quyết.

## Open questions
- `hub_exec` chạy script JS/TS thì bản Rust dùng gì? Giả định: gọi bun hoặc node nếu máy có, để giữ hành vi hiện tại.
- Binary của plugin đến tay người dùng bằng cách nào (đi kèm plugin, tải lần đầu, hay build tại máy)?
- Các phần bench (`tests/bench-*`) và `desktop/` có nằm trong phạm vi port không? Giả định: chỉ port phần chạy thật; bench giữ bằng TS để đo cả hai bản.
- Ngôn ngữ nào được ưu tiên có đủ bộ trích ngay ở mốc đầu? Giả định: C#, TypeScript/JavaScript, cùng những ngôn ngữ của các repo anh Hai đã ghi danh.
- Có làm và phát hành theo từng phần không (ví dụ plugin trước, vì đó là chỗ tốn RAM và độ trễ nhất), hay chỉ đổi một lần khi đủ chức năng? Giả định: change này giao trọn bộ, còn thứ tự mốc thì spec chốt.
