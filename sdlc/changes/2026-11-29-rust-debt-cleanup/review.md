# Review: Dọn nợ kỹ thuật nhỏ của bản Rust

Range: db7bd0d..d0709db (chỉ commit của change: 32f9ccc a552fa2 e9755e9 5e37901 f800324 040d447 19da4ab 0474ddf d0709db; bỏ eadc05c, 1f40c1c của phiên khác) · Người review: Claude (claude-fable-5-2, một reviewer) · Ngày: 2026-11-29

Reviewer chạy lại trên worktree sạch: `cargo test --workspace` 1665 pass / 0 fail / 6 ignored.

## Findings

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | hub/crates/plugin/src/sandbox_config.rs:73-79 | `current_mode` chỉ đưa `CTXHUB_SANDBOX` vào map env, nên `sandbox_mode` không thấy `CLAUDE_CONFIG_DIR`/`CLAUDE_SETTINGS_PATH`: hook thật (events/sandbox.rs:39, :86) vẫn chặn khi context-mode bật trong `$CLAUDE_CONFIG_DIR/settings.json`; reviewer chạy binary 1.0.0 xác nhận. Test mới gọi `sandbox_mode` trực tiếp nên không bắt được. Sửa: `current_mode` chuyển hai biến; thêm ca mức tiến trình ở sandbox_hook.rs | fixed 50871dc |
| 2 | Bugs | Important | hub/crates/plugin/src/install/antigravity.rs:170-179, install/mod.rs:98,108 | Tiền đề của Task 2 sai: `build_plugin` chép nội dung binary vào gói, `hooks.json`/`mcp_config.json` dùng `./ctxhub` tương đối, nên `current_exe()` không làm lộ đường dẫn worktree. Đổi sang `installed_binary` lại có thể đóng gói `~/.local/bin/ctxhub` cũ cùng hooks/rules/PLUGIN_VERSION của binary mới (gói lệch phiên bản, không báo) | fixed b541b27 (Hai chọn trả lại current_exe(); bỏ code và test của a552fa2) |
| 3 | Compliance | Nit | hub/crates/plugin/tests (Task 4 Proof) | Chạy với biến gây nhiễu: 2 ca `plugin/tests/hooks.rs` đỏ một lần, chạy lại 39/39 xanh; đọc là chập chờn khi máy tải, chưa có thông điệp lỗi | open (Nit, để sau) |
| 4 | Compliance | Nit | README.md:34, README.vi.md:34, docs/usage.vi.md:8, hub/Cargo.toml:9 | Tài liệu còn ghi Rust 1.89+; chú thích Cargo.toml không còn khớp 1.90 | open (Nit, để sau) |
| 5 | Compliance | Nit | hub/crates/core/src/config.rs:375 | Bản sao `sandbox_on` (chỉ test core dùng) vẫn chỉ đọc ~/.claude/settings.json | open (Nit, để sau) |
| 6 | Compliance | Nit | core/tests/format.rs:9, plugin/src/install/antigravity.rs:17, desktop/manifest.json:5, index/tests/build.rs:562 | Hằng số phiên bản còn gõ tay (format.rs "0.1.0" chỉ là hình dạng JSON; PLUGIN_VERSION; desktop 0.1.0; test ghim "1.0.0") | open (Nit, để sau) |
| 7 | Compliance | Nit | plugin/tests/bash_rules.rs:20-21, sandbox_policy.rs:21-22 | `remove_var` trần trong setup, không khóa/khôi phục như EnvGuard | open (Nit, để sau) |

## Declined to judge
- Task 8 (sửa dữ liệu) và Task 9 (mục tri thức): làm trên hub thật, không nằm trong diff.
- Docker build, chạy container, /health 200: chỉ có log, reviewer không build lại image.
- clippy, build release, `bun test` nhóm A tại d0709db: reviewer không chạy lại.
- Xác nhận ca `multi_repo`: thuộc change rust-port.
- eadc05c, 1f40c1c và file chưa commit: loại theo chỉ dẫn; master đã đi tới dd87b75 (phiên khác) trong lúc review.
- Client 0.x gặp server 1.0.0 (422): contract có chủ đích theo quyết định A.

## Verdict
**With fixes.** Phần phiên bản, hub_doctor, nhánh mặc định, cô lập test và Docker đúng và xanh trên worktree sạch; nhưng nửa sandbox của Task 3 không có tác dụng trong hook thật vì `current_mode` bỏ hai biến, và tiền đề của Task 2 sai, cần Hai chốt nguồn binary cho Antigravity.

## Sau fix-review
- #1 sửa ở 50871dc: `current_mode` chuyển `CTXHUB_SANDBOX`, `CLAUDE_CONFIG_DIR`, `CLAUDE_SETTINGS_PATH` vào `sandbox_mode`; ca mới ở sandbox_hook.rs chạy hook thật, đỏ trước khi sửa, xanh sau khi sửa.
- Kiểm: clippy -D warnings sạch, `cargo fmt --check` sạch, `cargo test --workspace` 1666 pass / 0 fail / 6 ignored.
- #2 chờ Hai; Nit #3–#7 để sau.
- #2: Hai chọn trả lại `current_exe()` (2026-11-29); sửa ở b541b27. Mục 2 của intent dựa trên tiền đề sai: `install antigravity` chưa từng ghi đường dẫn binary vào cấu hình.
