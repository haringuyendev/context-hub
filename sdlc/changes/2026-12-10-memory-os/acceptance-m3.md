# Nghiệm thu M3: J1–J3 với Claude Code thật

Ngày 2026-12-11, macOS (Darwin 24.6.0), Claude Code 2.1.345 đã đăng nhập. Memory OS ở `9ee0cec` (nhánh `change/memory-os-m3`), bản release build trên máy này.

## Kiểm tra trước

| Lệnh | Kết quả |
| --- | --- |
| `cargo build --release` | exit 0 |
| `cargo test --workspace` | exit 0, 114 pass, 0 fail |
| `cargo clippy --workspace --all-targets -- -D warnings` | exit 0 |

## Cách dựng

- `MOS_HOME` tạm, `mos admin init --user hai`, `mos serve` cổng mặc định 47400.
- `mos install claude --profile agent-A` và `--profile agent-B`, mỗi lần với `CLAUDE_CONFIG_DIR` tạm riêng. Installer cấp principal và token riêng cho mỗi profile, ghi 4 hook và mục MCP `memory-os`.
- Các phiên chạy bằng `claude -p` với đăng nhập thật, nạp file installer sinh ra qua `--settings` và `--mcp-config --strict-mcp-config`, cùng `--setting-sources ""`, nên không có hook hay MCP nào của người dùng. Phiên thử xác nhận chỉ hook của Memory OS chạy và có đủ 12 tool `memory_*`.
- Giới hạn: file cấu hình của installer không được kiểm ở vị trí thật (`~/.claude`). Checksum `settings.json` thật không đổi; `.claude.json` thật chỉ đổi do Claude Code tự cập nhật, không có mục nào của Memory OS.
- Repo thử là `x` (git init), nên hook ánh xạ ra namespace `projects/x`.

## Kết quả

| Journey | Bước | Kết quả |
| --- | --- | --- |
| J1 | Phiên A gọi `memory_remember` vào `projects/x`, type decision, có keywords, entities, source | `outcome=created`, `revision=1`, `status=active`, id `01a2659e-a1f4-…` |
| J1 | Tắt server (TERM, `/health/live` không kết nối được), bật lại, phiên A gọi `memory_get` | `revision=1`, `status=active`, đúng title |
| J2 | Phiên B (principal khác A) gọi `memory_search` "quyet dinh database" trong `projects/x` | Trả về memory của J1, kèm nguồn `repo:x/README.md` |
| J3 | Phiên B mới, không có tool đọc memory (search/get/context/browse… bị chặn), hỏi dự án dùng database gì | Hook SessionStart và UserPromptSubmit nạp memory trong `<memory_data>` có citation; agent trả lời "SQLite (chế độ WAL)", dẫn `[mem:01a2659e-a1f4-…@1]` |
| J3 | Agent sửa `README.md` bằng Edit | PostToolUse:Edit đánh dấu phiên; Stop trả `decision: block` nhắc `memory_record_episode` trong `projects/x`; agent gọi tool, lần Stop thứ hai cho kết thúc |
| J3 | Phiên A mới | SessionStart nạp cả decision và episode vừa ghi |

## Nhận xét

- J3 bước 2 trong spec nêu "summary namespace". Context đầu phiên chỉ có các memory (decision, episode), không có dòng tóm tắt namespace riêng. Không chặn nghiệm thu. Kết luận sau khi đọc code: `context()` đã đặt summary namespace lên đầu khi đã có; summary do agent ghi (R7) và trong lần thử chưa ai ghi. Test `context_starts_with_the_namespace_summary_once_an_agent_writes_one` giữ hành vi này (dcbd835).
- Lần chạy J3 đầu bị hỏng do bài thử chặn cả Read nên Edit không chạy được; lỗi của cách dựng, đã chạy lại với Read được phép (README chỉ có `# x`, không chứa thông tin database).

## Verdict

J1–J3 đạt với hai phiên Claude Code thật và hai token riêng. Task 4 Step 1 của `plan-m3.md` xong.
