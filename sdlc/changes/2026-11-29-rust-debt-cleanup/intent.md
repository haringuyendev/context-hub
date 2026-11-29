# Intent: Dọn nợ kỹ thuật nhỏ của bản Rust
Author: Hai (owner). Status: accepted (Hai, 2026-11-29). Source: idea (danh sách nợ kỹ thuật lập ngày 2026-11-29 từ review.md và perf-report.md của change 2026-11-26-context-hub-rust-port).

## Problem
Sau khi chuyển sang bản Rust còn một số chỗ nhỏ lệch hoặc dở, ghi ở phần "Sau fix-review" của review.md (rust-port) và dòng 7 còn chờ quyết:
1. Ba số phiên bản lệch nhau: plugin `1.0.0`, crate `0.1.0` (cũng là `ENGINE_VERSION` `rust-0.1.0`), `serverInfo` của `/mcp` ghi cứng `"0.2.0"`.
2. `ctxhub install antigravity` ghi `current_exe()` vào cấu hình Antigravity. Bản Codex đã sửa sang `~/.local/bin/ctxhub` ở c9b0c0b.
3. `sandbox_config` (bật/tắt hộp khi context-mode đang bật) và `hub_doctor` chỉ đọc `~/.claude/settings*.json`, bỏ qua `CLAUDE_SETTINGS_PATH` và `$CLAUDE_CONFIG_DIR/settings.json`. Luật Bash đã sửa đúng chỗ này ở 43183a6.
4. Test liên quan luật Bash đọc `CLAUDE_CONFIG_DIR` thật của người chạy thay vì thư mục tạm. Máy của Hai đang đặt biến này (profile Orca), nên kết quả test phụ thuộc vào máy chạy.
5. `spec.md` của rust-port (khoảng dòng 117 và 139) còn ghi format "2", trong khi R9 và code đã chốt "1".
6. `Dockerfile`, `docker-compose.yml`, `.env.example` chưa ai kiểm lại sau khi chuyển sang Rust, và bản Rust chưa từng được build trên Linux (R30, review.md "Declined to judge").

## Proposed outcome
- Chỉ còn một số phiên bản: crate lên `1.0.0` trùng plugin; `serverInfo`, `ENGINE_VERSION` và kiểm tra major đều lấy từ đó (Hai chọn phương án A ngày 2026-11-29).
- Cài Antigravity trỏ binary đã cài, giống Codex và hook git.
- Bật/tắt hộp và `hub_doctor` đọc cùng bộ file settings với luật Bash.
- Test cho ra cùng kết quả dù người chạy có đặt `CLAUDE_CONFIG_DIR` hay `CLAUDE_SETTINGS_PATH` hay không.
- Tài liệu spec rust-port khớp với code.
- Image Docker build và chạy được `ctxhub serve`, `/health` trả lời; Docker, compose và `.env.example` không còn nhắc tới bản Bun.

## Affected users and systems
- Hai (người dùng duy nhất của bản Rust) trên máy macOS, Claude Code, Codex, Antigravity.
- `hub/crates/*` (store, server, plugin, index), test Rust, test TS nhóm A (`tests/hub-synthetic.ts`), `Dockerfile`, `docker-compose.yml`, `.env.example`, spec rust-port.

## Current system
- Phiên bản: `hub/Cargo.toml:6` `0.1.0`; `ENGINE_VERSION` = `rust-` + phiên bản crate (`index/src/build.rs:50`); server từ chối index khác major (`store/src/submit.rs:156`); `server/src/mcp/mod.rs:30` ghi cứng `"0.2.0"`; cầu nối đã lấy từ crate (`plugin/src/bridge.rs:99`). Hằng số phiên bản ghi cứng trong test: `server/tests/mcp_transport.rs:21`, `store/tests/common/mod.rs:218`, `store/tests/ingest.rs:654`, `core/tests/format.rs:9`, `tests/hub-synthetic.ts:16`.
- Antigravity: `plugin/src/install/antigravity.rs:172` dùng `current_exe()`; `ctxhub_core::config::installed_binary` đã có sẵn (Codex và hook git dùng).
- Settings: `ctxhub_core::config::claude_user_settings_files` đã có (`core/src/config.rs:311`); `plugin/src/sandbox_config.rs:52` và `plugin/src/tools/ops.rs:165` chưa dùng.
- Test: `plugin/tests/common/sdk.rs` và `settings_lookup.rs` có xóa hoặc đặt `CLAUDE_CONFIG_DIR`; các test khác chạy binary với `HOME` tạm thì chưa kiểm hết.
- Docker: `Dockerfile` đã build bằng `rust:1.89-bookworm` (commit 838525d) và chạy `ctxhub serve`; chưa build thử. `.env.example` còn nhắc "hub-admin".
- Liên quan: change 2026-11-16-agent-memory-hub đã đóng dropped (56af2a5).

## Constraints
- Phiên bản là contract: nâng major làm server từ chối index tạo bằng binary `0.x`, và lần index đầu sau khi nâng sẽ phân tích lại toàn bộ (cache theo `ENGINE_VERSION`). Trên máy Hai, mọi hook git trỏ `~/.local/bin/ctxhub` nên đổi cùng lúc khi cài lại (giả định, kiểm lúc làm).
- Sửa hằng số phiên bản trong 5 test ở trên là đổi có chủ đích theo quyết định A của Hai, không phải sửa test cho xanh. Không đổi khẳng định nào khác.
- Không đụng hub thật `~/.ctxhub` khi test; cài lại binary (`ctxhub install plugin`) chỉ làm sau khi kiểm xong.
- Build Docker cần Docker trên máy (giả định là có).

## Open questions
- `hub_doctor` có nên báo luôn file settings nào đang được đọc không? (Giả định: không, chỉ đọc đúng bộ file.)
