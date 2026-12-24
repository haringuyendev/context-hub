# Intent: Thư mục dữ liệu ở cấp người dùng, dùng được từ mọi thư mục
Author: Hai (owner). Status: accepted (Hai, 2026-12-23, qua yêu cầu và bốn câu trả lời dưới đây). Source: idea.

## Problem
- Trạng thái theo repo (`repo.json`, index, cache, nhật ký phiên, hàng đợi) nằm trong `<repo>/.ctxhub`, nên mỗi repo có thêm một thư mục lạ.
- Thư mục chưa ghi danh với hub không có nhật ký phiên, và `hub_resume` ở đó luôn báo chưa có sổ phiên. Tra cứu hub thì đã chạy được từ mọi thư mục.

## Proposed outcome
- Mọi trạng thái nằm ở `~/.ctxhub/projects/<hash>/`, giống `~/.context-mode/projects/<hash>/` của context-mode 2.x.
- Thư mục bất kỳ có nhật ký phiên và `hub_resume`, không cần ghi danh. Dữ liệu này chỉ ở trên máy.

## Quyết định của Hai (2026-12-23)
- Phạm vi: mọi thư mục, kể cả thư mục chưa ghi danh.
- Dữ liệu cũ: chép sang chỗ mới, bản cũ để nguyên.
- Nhánh gốc: `origin/master`.
- Test cũ: được cập nhật đường dẫn và thiết lập thư mục tạm, giữ nguyên các kiểm tra khác.

## Affected users and systems
- Người dùng Context Hub trên Claude Code, Codex và Antigravity.
- `hub/crates/core` (đường dẫn), `index`, `plugin` (hook, bridge), bộ test Rust và TS, tài liệu.

## Constraints
- Không mất dữ liệu đang có trong `<repo>/.ctxhub`.
- Hook giữ p95 dưới 300 ms.
- Test không được ghi vào `~/.ctxhub` thật.

## Open questions
- Không còn câu hỏi về phạm vi; các điểm chờ duyệt nằm ở spec.md, mục Flagged concerns.

## Non-goals
- Không tự ghi danh thư mục lên hub.
- Không dời `~/.config/ctxhub` (config, token, sandbox) hay `~/.ctxhub/data` (DB).
