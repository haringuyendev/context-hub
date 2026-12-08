# Intent: Sửa cụm lỗi P0–P2 sau rà soát, đồng bộ schema MCP và vệ sinh repo
Author: Hai (owner). Status: accepted (Hai, 2026-12-08). Source: idea (rà soát toàn diện Context Hub ngày 2026-12-08 trên commit 9d43bde).

## Problem
Rà soát trực tiếp runtime, MCP tools và mã nguồn ngày 2026-12-08 phát hiện các lỗi thực tế ảnh hưởng tới trải nghiệm dùng Context Hub trên ba agent (đặc biệt là Antigravity) và độ đầy đủ của dữ liệu trả về:

1. **[P0] Bẫy kép Output Sandbox và `ctxhub bridge` trên Antigravity:**
   - Bản cài Antigravity chạy `./ctxhub bridge` với thư mục hiện hành là thư mục cài plugin (`~/.gemini/config/plugins/ctxhub/`) thay vì thư mục dự án đang mở. Mọi lệnh `hub_exec`, `hub_batch`, `hub_index` truyền `cwd` của dự án đều bị từ chối với lỗi `"cwd phải nằm trong thư mục dự án"`, và các lượt gọi ngược lên hub từ tool cục bộ cũng nhận nhầm thư mục gốc.
   - Công tắc tự tắt Output Sandbox khi `context-mode` đang bật chỉ đọc `~/.claude/settings*.json`, nên trên Antigravity dù `context-mode` đang hoạt động, hook `PreToolUse` vẫn chặn lệnh build/test và ép agent gọi sang `hub_exec` đang bị lỗi `cwd`.
2. **[P1] Truy vấn theo đường dẫn file bị phình `refs.files` làm mất dữ liệu trong trần 4.096 byte:**
   - Khi gọi `hub` mode `find` với đường dẫn file (hoặc `hub_file`) trên một file từng xuất hiện trong phiên sửa nhiều file (ví dụ ghi chú `#1047` chạm 79 file ~3,2 KB riêng danh sách đường dẫn, hay phiên `#561` chạm 617 file), phản hồi bị `truncated: true` ngay ở ghi chú đầu tiên: phần chữ của ghi chú bị cắt rỗng và toàn bộ `knowledge`, `commits`, `features`, `symbols` của file đó biến mất khỏi trang đầu.
3. **[P1] Nhận diện tên/đường dẫn file trong `hub` mode `find` thiếu nhiều ngôn ngữ indexer đã hỗ trợ:**
   - Danh sách đuôi file nguồn trong `hub` mode `find` thiếu `.rs`, `.toml`, `.c`, `.cpp`, `.h`, `.rb`, `.php`, `.kt`, `.swift`, `.sh`; truy vấn tên file trần như `hub_tool.rs` không được nhận diện là file.
4. **[P1] Mọi endpoint của các framework ngoài C# đều có số dòng `:0`:**
   - Route trích từ 15 framework ngoài ASP.NET (Axum, Actix, Express, FastAPI, Nest, Spring, Django, Flask...) khi hiển thị trong `hub` mode `feature` / `hub_feature` đều mang dòng `:0` (ví dụ 16/16 endpoint của tính năng `mcp-api` hiện `api.rs:0`, `app.rs:0`) kèm `ref` trỏ dòng `0`.
5. **[P2] Sai lệch số liệu `hub_stats` và phạm vi kiểm tra của `hub_doctor`:**
   - `hub_find_output` tính dung lượng gốc (`source`) bằng tổng độ dài các đoạn trích đã cắt, trong khi dung lượng trả về (`served`) tính toàn bộ JSON gồm cả khối `code`, khiến `hub_stats` báo `gốc < agent nhận` (số thực trên máy: 20 lượt, `gốc 41696 B, agent nhận 48538 B, giữ lại 0%`); chữ `"giữ lại"` cũng dễ gây hiểu ngược với `"tiết kiệm"`.
   - `hub_doctor` chỉ đọc cấu hình của Claude Code (`~/.claude/settings*.json`), không phản ánh đúng trạng thái cài đặt của Antigravity và Codex.
6. **Lệch schema/mô tả MCP và rác trong repo:**
   - Mô tả tham số `mode` trong JSON Schema của tool `hub` thiếu `feature | overview`; mô tả gói plugin Antigravity còn ghi `"13 tool MCP"` (thực tế bridge phục vụ 24 tool: 15 server + 9 cục bộ); các tool cũ (`hub_features`, `hub_state`, `hub_file`) bắt buộc `project` trong khi hướng dẫn chung chỉ nhắc `"Truyền repo nếu đã biết"`.
   - `plugin/.DS_Store` bị theo dõi trong git và `.gitignore` thiếu `.DS_Store` (từng chặn `git pull` ở ghi chú `#1079`); còn sót 2 thư mục rỗng từ bản TS (`engine/`, `plugin/core/`); `sdlc/changes/2026-11-26-fast-search/progress.md` thiếu YAML frontmatter `stage: done` nên bảng SDLC vẫn báo đang mở, và 2 file `progress.md` đã xong (`2026-12-04-graph-explorer`, `2026-12-04-agent-search-routing`) chưa được chốt sạch.

## Proposed outcome
- Trên Antigravity (cũng như Claude Code và Codex), `hub_exec`, `hub_batch`, `hub_index` chạy được bình thường trong thư mục dự án người dùng đang làm việc; khi `context-mode` đang bật trên agent tương ứng thì Output Sandbox tự đứng ngoài đúng như tài liệu.
- Gọi `hub` mode `find` với đường dẫn/tên file (gồm cả `.rs`, `.toml` và các ngôn ngữ indexer đã hỗ trợ) hoặc `hub_file` luôn trả được nội dung chữ của ghi chú, `knowledge` và thông tin cốt lõi của file ngay trong trang đầu 4.096 byte, không bị danh sách file của phiên lớn chèn mất.
- Endpoint của mọi framework khi xem qua `hub` mode `feature` / `hub_feature` đều trỏ tới số dòng hợp lệ (≥ 1) trong mã nguồn thay vì `:0`.
- `hub_stats` phản ánh đúng dung lượng gốc so với dung lượng agent nhận và dùng nhãn rõ nghĩa; `hub_doctor` kiểm tra phù hợp với các agent đã cài trên máy.
- JSON Schema và mô tả của các tool MCP khớp hoàn toàn với hành vi thật và hướng dẫn chung (`instructions`).
- Cây git sạch `.DS_Store` và thư mục rỗng cũ; bảng trạng thái SDLC chỉ còn đúng các change thực sự đang mở.

## Affected users and systems
- Người dùng và các agent (Claude Code, Codex CLI, Antigravity CLI) chạy Context Hub.
- `hub/crates/plugin` (`bridge`, `local_tools`, `sandbox_config`, `tools/find`, `tools/ops`, `install/antigravity`).
- `hub/crates/index` (trích xuất vị trí dòng của route các framework) và `hub/crates/store` (`ingest`, `queries/memory`).
- `hub/crates/server` (`mcp/tools`, `mcp/hub_tool`, `mcp/args` và fixture kiểm tra `tools/list`).
- Cấu hình repo gốc (`.gitignore`, dọn `plugin/.DS_Store`, thư mục rỗng cũ, các file `sdlc/changes/*/progress.md`).

## Constraints
- Giữ tương thích ngược định dạng `index.json.gz`: server mới vẫn nạp được các bản index v1 đã nộp trước đó mà không lỗi; DB thật không phải xóa hay tạo lại từ đầu.
- Giữ nguyên trần kích thước trả lời của các tool MCP (4.096 / 6.144 / 8.192 byte), trần kích thước `instructions` và độ trễ hook p95 < 300 ms (`hub/crates/plugin/tests/latency.rs`).
- Không sửa hay nới lỏng khẳng định của test cũ để ép xanh (ngoại trừ các fixture kiểm kê đúng nguyên văn schema/mô tả MCP được chủ đích cập nhật trong change này).
- Không gộp bài toán xếp hạng FTS5 tổng quát, tối ưu độ trễ 23 repo hay tinh chỉnh thuật toán phân cụm Louvain của `fast_search`: phần xếp hạng & tốc độ FTS5 tiếp tục ở change `2026-11-29-hub-find-ranking`.
- Không đụng tới dữ liệu runtime thật (`~/.ctxhub`) trong quá trình chạy test; chỉ cài lại binary cho các agent sau khi build, test và clippy đều đạt.

## Open questions
- (Giả định) Với `ctxhub bridge` khi được khởi động từ thư mục cài plugin của Antigravity (nơi tiến trình con không nhận `cwd` của workspace lúc spawn): spec sẽ chọn cơ chế xác định phạm vi thư mục dự án an toàn mà vẫn giữ ràng buộc không cho `hub_exec` chạy bừa ngoài dự án đang làm.
- (Giả định) Với các tool cũ (`hub_features`, `hub_state`, `hub_file`): cho phép `project` trở thành tùy chọn khi `repo` truyền vào xác định duy nhất một project (giống `hub` và `fast_search`), thay vì sửa `instructions` bắt agent luôn phải truyền cả hai.
- (Giả định) Hai file `progress.md` đang sửa dở ngoài working tree (`2026-12-04-agent-search-routing`, `2026-12-04-graph-explorer`) và `2026-11-26-fast-search/progress.md` sẽ được chốt trạng thái `done` trong cùng đợt vệ sinh repo này. Anh xác nhận giúp em có dọn luôn các nhánh/worktree cũ đã merge (`.claude/worktrees/graph-explorer`, `agent-search`) hay giữ nguyên?
