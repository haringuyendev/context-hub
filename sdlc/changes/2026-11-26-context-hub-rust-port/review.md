# Review: Context Hub hiện tại viết lại bằng Rust

Range: 53dfe84..d27cc7d · Người review: Claude (claude-opus-5-5, một reviewer, đọc theo nhiều lượt) · Ngày: 2026-11-29
Báo cáo đầy đủ: `.ai-sdlc/sdd/2026-11-26-context-hub-rust-port/final-review.md` (git-ignored).

Reviewer chạy lại: `cargo test --workspace` 1647 pass / 0 fail / 6 ignored; clippy sạch; build release; `bun test` nhóm A 124 pass; his-server parity ok (R22, từ báo cáo).

## Findings

| # | Pass | Mức | File:line | Vấn đề | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Important | hub/crates/ctxhub/src/main.rs:73, hub/crates/store/src/db.rs:33-50, hub/crates/store/src/migrate.rs:203-215 | `ctxhub serve` mở được `hub.sqlite` của Bun chưa migrate: truy vấn code trả rỗng không lý do; lần ghi đầu tạo chunk/chunk_fts làm `admin migrate` sau đó hỏng ở `INSERT INTO chunk_fts` (trùng rowid); migrate không phát hiện server đang rảnh giữ file (Review Focus 1). Sửa: `serve` từ chối DB có user_version < SCHEMA_VERSION và chỉ tới `ctxhub admin migrate`; migrate dò /health và giữ `server.lock`; convert_chunks chỉ chèn FTS cho chunk vừa chèn | fixed b4b6cf9 |
| 2 | Bugs | Important | hub/crates/store/src/migrate.rs:185,259 → ingest.rs:985 → ingest_discovery.rs:134 | Chạy lại migrate sau khi lần trước hỏng giữa chừng: tập rsk đã chuyển discovery chỉ nằm trong bộ nhớ, nên lần chạy lại reingest với skip_discovery=false và `clear_discovery` xóa discovery graph đã nộp riêng (chỉ còn trong backup). Sửa: tính tập skip từ DB mỗi lần chạy; test chạy lại sau lỗi | fixed 27be88e |
| 3 | Security | Important | hub/crates/plugin/src/bash_rules.rs:88 (sandbox_policy.rs:285) | Luật Bash deny/ask chỉ đọc `$HOME/.claude/settings.json`, bỏ qua `CLAUDE_SETTINGS_PATH`/`$CLAUDE_CONFIG_DIR/settings.json` mà `admin init` dùng; khi đặt CLAUDE_CONFIG_DIR, lệnh bị deny có thể bị chuyển sang `hub_exec` (có từ bản Bun) | fixed 43183a6 |
| 4 | Security | Nit | hub/crates/plugin/src/install/codex.rs:557 | `install codex` ghi `current_exe()` vào cấu hình Codex; nên ưu tiên `~/.local/bin/ctxhub` như `setup::hook_binary` để bản build worktree không bị ghi vào `~/.codex` | fixed c9b0c0b |
| 5 | Compliance | Nit | sdlc/changes/2026-11-26-context-hub-rust-port/plan.md (Review Focus 5) | Dòng Review Focus nói kết quả hết giờ "ghi 'hết giờ'"; cả Bun lẫn Rust chỉ trả exit 124 và giết nhóm tiến trình — sửa dòng plan | fixed f0f26de |
| 6 | Compliance | Nit | sdlc/changes/2026-11-26-context-hub-rust-port/spec.md (R9) | R9 vẫn ghi `/api/format` báo "2"; code giữ "1" theo ruling Hai đã chấp nhận — sửa spec | fixed f0f26de |
| 7 | Compliance | Nit | hub/Cargo.toml, hub/crates/server/src/mcp/mod.rs:30, plugin/.claude-plugin/plugin.json | Ba phiên bản lệch: plugin 1.0.0, crate 0.1.0 (ENGINE_VERSION, cổng major), serverInfo "0.2.0" — chọn một nguồn | needs decision: chọn một nguồn phiên bản (plugin 1.0.0, crate 0.1.0 dùng làm ENGINE_VERSION/cổng major, serverInfo "0.2.0") |

## Declined to judge
- Chỉ tiêu R29 (RSS server, p95 find/impact): chỉ báo cáo, không chặn, theo quyết định của Hai.
- `desktop/` và 3 ca desktop-bridge đang ignore: ngoài phạm vi spec.
- Chất lượng bộ trích của crate index ngoài test và số parity his-server: chưa đọc từng dòng.
- Khả năng build Linux (R30): code dùng `std::os::unix`/`killpg`, chưa build thử.
- Hook p95 so mục tiêu 60 ms trên máy rảnh: máy đang tải, Hai quyết.
- Test giới hạn thời gian ở `--release` (ledger 54/82/173/178): reviewer chưa chạy lại.

## Verdict
**With fixes.** Bản port rộng, trung thành ở các bề mặt bảo mật và xanh ở mọi cổng kiểm; còn ba lỗi khoanh vùng được (server mở hub Bun chưa migrate, chạy lại migrate xóa discovery graph, luật Bash bỏ qua CLAUDE_CONFIG_DIR) phải sửa trước khi migrate `~/.ctxhub` thật lúc finish.

Ghi chú cho finish (từ khuyến nghị của reviewer): làm liền một lần, không mở phiên Claude Code xen giữa — merge, `cargo build --release`, `ctxhub install plugin`, dừng server Bun, `ctxhub admin backup` + `admin migrate`, cài lại plugin, kiểm bản cache có `bin/ctxhub`, rồi `enroll --git-hooks`. Ca `multi_repo` đổi khẳng định (ledger 177) cần Hai xác nhận.
## Sau fix-review
Một lượt sửa (00ea0cc..f0f26de) và một re-review phạm vi sửa (opus): cả 6 dòng đã xử lý không còn lỗi Critical/Important mới. Còn lại (Minor, ghi để làm sau):
- Test luật Bash đọc `$CLAUDE_CONFIG_DIR` thật của người chạy (chưa có luật Bash nên chưa đỏ).
- `admin migrate` từ chối khi `server_url` trỏ tới hub từ xa đang chạy; migrate tạo thư mục cấu hình nếu chưa có.
- spec.md phần Design (~dòng 139) còn ghi format "2"; `sandbox_config`/`hub_doctor` chỉ đọc `~/.claude`; `install antigravity` còn ghi `current_exe()`; crate plugin giờ phụ thuộc ctxhub-store (chỉ dùng ở đường bật server, mở DB read-only).
