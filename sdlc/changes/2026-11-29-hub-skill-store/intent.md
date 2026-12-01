# Intent: Hub quản lý skill (kho skill trên hub)
Author: Hai (owner). Status: accepted (Hai, 2026-11-29). Source: idea.

## Problem
Skill đang nằm rải rác theo từng client: mỗi agent (Claude Code, Codex, Antigravity) có thư mục skill riêng, cài và cập nhật bằng tay ở từng nơi. Skill của context_hub cũng phải đóng gói lại cho từng client và phát hành lại plugin mỗi lần sửa. Hai muốn: "user chỉ cần cài 1 plugin là context_hub thôi, còn lại hub sẽ lo vụ skills, resource, tools", "skill sẽ cài trên hub và do hub quản lý", agent "cần gì thì gọi hub là xong".

## Proposed outcome
- Skill được cài lên hub và hub quản lý (thêm, cập nhật, gỡ, xem danh sách); không cài skill riêng vào từng client nữa.
- Mọi agent đã cài plugin context-hub tự thấy và dùng được skill trên hub, kể cả skill mới thêm, không cần cài lại plugin hay khởi động lại hub.
- Agent chỉ tốn ngữ cảnh cho tên và mô tả skill; nội dung skill chỉ tải khi cần.
- Skill của chính context_hub (ask, doctor, index, note, remember, stats; skill ctxhub của Codex và Antigravity) cũng do hub phục vụ, dùng chung một nguồn.

Tiêu chí thành công:
- Cài một skill lên hub một lần thì dùng được ngay trên Claude Code, Codex và Antigravity của máy đó.
- Sửa skill trên hub thì agent thấy bản mới ở phiên sau mà không đụng tới plugin.
- Hub tắt hoặc không kết nối được thì agent vẫn dùng được skill đã nhận trước đó (giả định, xem Open questions).

## Affected users and systems
- Dev, BA, admin dùng agent qua plugin context-hub.
- `crates/server` (`/mcp`), `crates/store` (lưu skill), `crates/plugin` (bridge, `install/`), `plugin/skills/`, `codex/`, `antigravity/`, `ctxhub admin`.

## Current system
- `/mcp` là JSON-RPC tự viết trong `hub/crates/server/src/mcp/mod.rs` (không dùng `rmcp`); `initialize` chỉ khai `capabilities: { tools }`; có `tools/list`, `tools/call`; chưa có resources, prompts hay skills.
- Skill của context_hub đóng cứng theo client: `plugin/skills/` (6 skill cho Claude Code), `codex/skills/ctxhub`, `antigravity/skills/ctxhub` + `antigravity/rules/AGENTS.md`; Codex nhúng vào binary qua `include_str!` (`crates/plugin/src/install/codex.rs`) và ghi ra `~/.codex/skills/ctxhub/SKILL.md` khi `ctxhub install codex`.
- Store chưa có bảng hay khái niệm skill.
- `instructions` theo vai đã gửi khi `initialize` (`mcp/instructions.rs`).
- Bên ngoài: extension `io.modelcontextprotocol/skills` (SEP-2640, Final) phục vụ skill qua Resources (`skills/list`, `skills/get`, `resources/read`, URI `skill://`, manifest sha256); Claude Code có ở dạng public beta, VS Code 1.147+ có, Codex và Antigravity mới ở mức prototype.

## Constraints
- Không tích hợp hệ thống ngoài trong code (AGENTS.md); skill được nộp/cài vào hub, hub không tự kéo từ GitLab, Jira...
- Nội dung skill là chỉ dẫn cho agent, coi như không tin cậy; ai ghi được skill lên hub là điều khiển được agent, nên quyền cài skill phải giới hạn (giả định: chỉ admin).
- Dữ liệu skill chỉ nằm dưới `CTXHUB_DATA`; token chỉ lưu dạng hash; log không ghi nội dung skill.
- Hook vẫn giữ p95 dưới 300 ms; hook và bridge không mở SQLite khi không cần.
- Hook, sandbox (`hub_exec`, kho output) và bridge vẫn phải nằm ở plugin trên máy dev.
- Client chưa hỗ trợ skills over MCP vẫn phải dùng được skill trên hub.

## Open questions
- Phạm vi skill: mọi skill (cả skill riêng của người dùng như ~50 skill trong `~/.claude/skills`) hay chỉ skill của nhóm/context_hub? (giả định: mọi skill)
- Ai được cài/gỡ skill: chỉ admin, hay dev cũng cài skill cá nhân? Skill có lọc theo vai (ba/dev/admin) hay theo repo không? (giả định: admin cài, lọc theo vai)
- Nguồn cài: thư mục local, file nén, hay cả git URL (người dùng tự kéo về rồi nộp)?
- Có cần version và quay lại bản cũ không?
- Khi hub tắt: dùng bản đã lưu trên máy (cache) hay báo không có skill?
- "Resources" và "tools" trong ý tưởng: giai đoạn này chỉ làm skill, còn đưa index/ghi chú/tri thức thành MCP resource và gom MCP khác qua hub để change sau? (giả định: chỉ skill; gom MCP bên thứ ba không làm vì trái quy ước không tích hợp hệ thống ngoài)
- Có gỡ skill khỏi thư mục `plugin/skills`, `codex/`, `antigravity/` sau khi hub phục vụ được không, hay giữ song song một thời gian?
