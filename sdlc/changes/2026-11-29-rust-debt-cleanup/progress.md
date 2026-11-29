---
change: 2026-11-29-rust-debt-cleanup
title: Dọn nợ kỹ thuật nhỏ của bản Rust
owner: Hai
stage: done
next: — (xong)
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-29 }
  spec: { by: Hai, at: 2026-11-29 }
  plan: { by: Hai, at: 2026-11-29, method: inline }
  review: { by: Hai, at: 2026-11-29 }
links: {}
---
## Design
- **Phiên bản (A):** `hub/Cargo.toml` `version = "1.0.0"`. `server/src/mcp/mod.rs` bỏ hằng `"0.2.0"`, dùng `env!("CARGO_PKG_VERSION")` (cầu nối đã làm vậy). `ENGINE_VERSION` (`rust-1.0.0`) và kiểm tra major ở `submit.rs` giữ nguyên cách tính, tự theo crate. Hằng số phiên bản ghi cứng trong test đổi theo (5 chỗ đã biết, cộng chỗ nào `rg` tìm thêm), không đổi khẳng định khác.
- **Antigravity:** `install/antigravity.rs` dùng `ctxhub_core::config::installed_binary()` thay `current_exe()`, như `install/codex.rs`. `install/mod.rs:69` (lệnh `install plugin` chép chính binary đang chạy) giữ `current_exe()` vì đó là nguồn để chép.
- **Settings:** `sandbox_mode(cwd, env, home)` lấy file người dùng từ `claude_user_settings_files(|k| env.get(k), home)` (đã nhận `env` dạng map nên test truyền được), cộng file của dự án như cũ. `hub_doctor` tách hàm trong nhận thêm hàm đọc env; `doctor_tool_in(ctx, home)` giữ chữ ký, đọc env của tiến trình. Thứ tự và cách gộp file giống `bash_rule_for`.
- **Test độc lập với máy:** mọi chỗ test đặt `HOME` tạm thì cũng xóa `CLAUDE_CONFIG_DIR` và `CLAUDE_SETTINGS_PATH`: `.env_remove` cho tiến trình con (`plugin/tests/common/bridge.rs`, `server/tests/common/mod.rs`, `index/tests/cli_tool.rs`), `EnvGuard` hoặc tương đương cho test trong tiến trình (`bash_rules.rs`, `codex_install_binary.rs`, `tool_ops.rs` nếu có). Chỉ đổi phần dựng môi trường, không đổi khẳng định.
- **Spec rust-port:** sửa M1 (dòng ~117) và mục 4 Design (dòng ~139) sang format "1", trỏ ruling ở R9.
- **Docker:** build image từ `Dockerfile`, chạy với volume tạm và cổng ngẫu nhiên, gọi `/health` bằng script bun. Sửa nếu build hỏng. `.env.example` bỏ chữ "hub-admin".

## Plan
- [x] Task 1: Phiên bản 1.0.0 (Cargo.toml, mcp/mod.rs, hằng số trong test; Cargo.lock). Proof: test `mcp_transport` thấy `serverInfo.version == "1.0.0"`; `ENGINE_VERSION == "rust-1.0.0"`; test submit khác major vẫn bị 422.
- [x] Task 2: install antigravity trỏ installed_binary. Proof: test mới theo mẫu `codex_install_binary.rs` (có `~/.local/bin/ctxhub` thì cấu hình Antigravity trỏ vào đó).
- [x] Task 3: sandbox_config và hub_doctor đọc đủ file settings. Proof: test mới: context-mode bật trong `$CLAUDE_CONFIG_DIR/settings.json` thì hộp tắt; `hub_doctor` thấy luật allow trong `CLAUDE_SETTINGS_PATH`.
- [x] Task 4: Cô lập test khỏi CLAUDE_CONFIG_DIR/CLAUDE_SETTINGS_PATH của người chạy. Proof: `cargo test --workspace` chạy hai lần, một lần không đặt hai biến, một lần trỏ `CLAUDE_CONFIG_DIR` vào thư mục tạm có luật Bash deny `*` và context-mode bật; cùng kết quả.
- [x] Task 5: Sửa spec rust-port (format "1").
- [x] Task 6: Docker build + chạy + /health; `.env.example`.
- [x] Task 7: Kiểm cuối: build release, `cargo test --workspace`, clippy, `bun test` nhóm A; rồi `ctxhub install plugin` trên máy thật và kiểm `/health`, `ctxhub --version` = 1.0.0.
- [x] Task 8: Nhánh mặc định của repo `context-hub` trên hub là `main` trong khi repo dùng `master`. Tìm nguồn (dữ liệu lúc ghi danh hay `enroll` đoán sai) và sửa; sửa dữ liệu hub thật sau khi có cách đúng (lệnh admin hoặc ghi danh lại), có bản sao trước. Proof: test nếu lỗi ở code; `hub_state` không truyền branch trả `master`.
- [x] Task 9: Nộp phiên bản mới cho mục tri thức `plugin-name-context-hub`: thay `bun src/admin.ts init` bằng `ctxhub admin init`. Proof: `hub` get mục này thấy version 2 đang hiệu lực.

Cách làm: tự làm trong phiên này (các task nhỏ, cùng crate plugin), không chia subagent.

## Log

### 2026-11-29 — Hai + Claude (intent accepted)
- Lập danh sách nợ kỹ thuật bản Rust; Hai chọn làm mục 1–5, gộp thêm kiểm Docker (mục 6). Mục phiên bản: Hai chọn A (crate lên 1.0.0, sửa hằng số phiên bản trong 5 test).
- Change cỡ vừa: Design và Plan viết ngay trong progress.md, không tách spec.md/plan.md.
- Cùng ngày: đóng change 2026-11-16-agent-memory-hub là dropped (56af2a5).

### 2026-11-29 — Hai + Claude (plan accepted)
- Design + Plan (Task 1–7) viết trong progress.md. Từ ghi chú hub tìm thêm 2 việc; Hai duyệt kế hoạch và gộp thành Task 8 (nhánh mặc định main/master của repo context-hub trên hub) và Task 9 (mục tri thức còn ghi lệnh Bun).
- Còn chờ Hai: xác nhận ca multi_repo đổi khẳng định (từ rust-port).

### 2026-11-29 — Hai + Claude (build Task 1–9)
- Commit: 32f9ccc (phiên bản 1.0.0), a552fa2 (install antigravity), e9755e9 (sandbox/hub_doctor đọc đủ settings), 5e37901 (test bỏ CLAUDE_CONFIG_DIR của người chạy), f800324 (spec, .env.example), 040d447 (nhánh mặc định), 19da4ab (cargo fmt), 0474ddf (Docker rust 1.90).
- Task 4: chạy cargo test với CLAUDE_CONFIG_DIR/CLAUDE_SETTINGS_PATH gây nhiễu (deny Bash, context-mode bật): trước sửa khoảng 20 ca đỏ ở crate plugin; sau sửa plugin/server/store không còn ca đỏ.
- Task 6: Docker build hỏng thật: tree-sitter-language 0.1.9 cần rustc 1.90, Dockerfile và rust-version ghi 1.89. Sửa thành 1.90; image build được, container trả /health 200, `ctxhub 1.0.0`.
- Task 7: build release, clippy -D warnings sạch; `cargo test --workspace` 1665 pass / 0 fail / 6 ignored; `bun test` nhóm A 124 pass. Lưu ý: lúc chạy có một phiên khác (75d4acbe) đang sửa test và README trong cùng checkout (commit eadc05c, 1f40c1c và nhiều file chưa commit), nên số test gồm cả thay đổi chưa commit của phiên đó.
- Máy thật: `ctxhub admin backup` → ~/.ctxhub/backup-2026-11-29-before-1.0.0-real.tar.gz (lần đầu quên CTXHUB_DATA nên sao lưu nhầm ./data, đã xóa bản đó); `ctxhub install plugin`; dừng server 0.1.0, server 1.0.0 bật qua hook (/health 200); index context-hub 0474ddf đã được nhận với engine 1.0.0.
- Task 8: re-enroll context-hub (repos.default_branch = master); projects.default_branch của context-hub sửa bằng SQL (chưa có lệnh admin). hub_state không truyền branch trả master.
- Task 9: mục tri thức plugin-name-context-hub lên version 2 (lệnh `ctxhub admin init`).
- Phát hiện thêm, chưa làm: `select_states` dùng nhánh mặc định của project, không của repo (project medviet nhiều repo khác nhánh: his-server stable/main, web-emr production/...); chưa có lệnh admin đổi nhánh mặc định của project; USAGE của `ctxhub admin` còn in "hub-admin" (test admin_cli khẳng định); repo có `./data/hub.sqlite` (847 KB, 12:25) không rõ ai tạo.
- Còn chờ Hai: xác nhận ca multi_repo đổi khẳng định (từ rust-port).

### 2026-11-29 — Hai + Claude (review written)
- Review toàn change (claude-fable-5-2, một reviewer): With fixes. 2 Important (#1 `current_mode` bỏ CLAUDE_CONFIG_DIR/CLAUDE_SETTINGS_PATH nên hook thật không theo; #2 tiền đề Task 2 sai: gói Antigravity chép binary, không ghi đường dẫn), 5 Nit. Chi tiết ở review.md.
- master đã được phiên khác push tới dd87b75, gồm cả các commit Task 1–9 của change này.

### 2026-11-29 — Hai + Claude (fix-review)
- #1 fixed 50871dc (test hook mức tiến trình, RED→GREEN). Toàn bộ: clippy sạch, cargo test 1666 pass. #2 needs decision (đề xuất trả lại current_exe()). Nit #3–#7 để sau.
- #2: Hai chọn trả lại current_exe(); b541b27 bỏ phần code và test của a552fa2. Kiểm: clippy crate plugin sạch; antigravity_adapter 31, install_assets 1, codex_install_binary 2 pass.

### 2026-11-29 — Hai + Claude (finish)
- Làm thẳng trên master và đã push (238c21a), không có nhánh để merge; Hai yêu cầu đóng change.
- Kiểm trên worktree sạch tại HEAD: `cargo test --workspace` 1665 pass / 0 fail / 6 ignored (ít hơn 1 vì bỏ test của a552fa2); `bun test` nhóm A 124 pass.
- Rulings I made: projects.default_branch của context-hub sửa bằng SQL trên hub thật (có bản sao ~/.ctxhub/backup-2026-11-29-before-1.0.0-real.tar.gz); Task 4 chỉ đổi phần dựng môi trường test; `core/tests/format.rs` giữ "0.1.0" vì chỉ là hình dạng JSON.
- Minor để sau: Nit #3–#7 trong review.md (test hooks.rs chập chờn khi máy tải; tài liệu còn ghi Rust 1.89+; bản sao `sandbox_on` ở core/config.rs; hằng số phiên bản gõ tay; `remove_var` trần trong 2 file test). Nợ ngoài change: select_states dùng nhánh mặc định của project; thiếu lệnh admin đổi nhánh project; USAGE admin còn in hub-admin.
- Còn chờ Hai: xác nhận ca multi_repo (từ rust-port).
