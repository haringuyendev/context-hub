---
change: 2026-11-29-rust-debt-cleanup
title: Dọn nợ kỹ thuật nhỏ của bản Rust
owner: Hai
stage: build
next: build Task 1–9 → kiểm cuối → review
blocked_by:
test_lock: false
approvals:
  intent: { by: Hai, at: 2026-11-29 }
  spec: { by: Hai, at: 2026-11-29 }
  plan: { by: Hai, at: 2026-11-29, method: inline }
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
- [ ] Task 1: Phiên bản 1.0.0 (Cargo.toml, mcp/mod.rs, hằng số trong test; Cargo.lock). Proof: test `mcp_transport` thấy `serverInfo.version == "1.0.0"`; `ENGINE_VERSION == "rust-1.0.0"`; test submit khác major vẫn bị 422.
- [ ] Task 2: install antigravity trỏ installed_binary. Proof: test mới theo mẫu `codex_install_binary.rs` (có `~/.local/bin/ctxhub` thì cấu hình Antigravity trỏ vào đó).
- [ ] Task 3: sandbox_config và hub_doctor đọc đủ file settings. Proof: test mới: context-mode bật trong `$CLAUDE_CONFIG_DIR/settings.json` thì hộp tắt; `hub_doctor` thấy luật allow trong `CLAUDE_SETTINGS_PATH`.
- [ ] Task 4: Cô lập test khỏi CLAUDE_CONFIG_DIR/CLAUDE_SETTINGS_PATH của người chạy. Proof: `cargo test --workspace` chạy hai lần, một lần không đặt hai biến, một lần trỏ `CLAUDE_CONFIG_DIR` vào thư mục tạm có luật Bash deny `*` và context-mode bật; cùng kết quả.
- [ ] Task 5: Sửa spec rust-port (format "1").
- [ ] Task 6: Docker build + chạy + /health; `.env.example`.
- [ ] Task 7: Kiểm cuối: build release, `cargo test --workspace`, clippy, `bun test` nhóm A; rồi `ctxhub install plugin` trên máy thật và kiểm `/health`, `ctxhub --version` = 1.0.0.
- [ ] Task 8: Nhánh mặc định của repo `context-hub` trên hub là `main` trong khi repo dùng `master`. Tìm nguồn (dữ liệu lúc ghi danh hay `enroll` đoán sai) và sửa; sửa dữ liệu hub thật sau khi có cách đúng (lệnh admin hoặc ghi danh lại), có bản sao trước. Proof: test nếu lỗi ở code; `hub_state` không truyền branch trả `master`.
- [ ] Task 9: Nộp phiên bản mới cho mục tri thức `plugin-name-context-hub`: thay `bun src/admin.ts init` bằng `ctxhub admin init`. Proof: `hub` get mục này thấy version 2 đang hiệu lực.

Cách làm: tự làm trong phiên này (các task nhỏ, cùng crate plugin), không chia subagent.

## Log

### 2026-11-29 — Hai + Claude (intent accepted)
- Lập danh sách nợ kỹ thuật bản Rust; Hai chọn làm mục 1–5, gộp thêm kiểm Docker (mục 6). Mục phiên bản: Hai chọn A (crate lên 1.0.0, sửa hằng số phiên bản trong 5 test).
- Change cỡ vừa: Design và Plan viết ngay trong progress.md, không tách spec.md/plan.md.
- Cùng ngày: đóng change 2026-11-16-agent-memory-hub là dropped (56af2a5).

### 2026-11-29 — Hai + Claude (plan accepted)
- Design + Plan (Task 1–7) viết trong progress.md. Từ ghi chú hub tìm thêm 2 việc; Hai duyệt kế hoạch và gộp thành Task 8 (nhánh mặc định main/master của repo context-hub trên hub) và Task 9 (mục tri thức còn ghi lệnh Bun).
- Còn chờ Hai: xác nhận ca multi_repo đổi khẳng định (từ rust-port).
