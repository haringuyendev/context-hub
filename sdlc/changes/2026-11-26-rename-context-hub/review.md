# Review: Đổi tên plugin medviet-context-hub thành context-hub
Range: d898b67..a971b81 (14d4661 đổi tên; a971b81 sửa init theo CLAUDE_CONFIG_DIR, chạy lại được). Reviewer: Claude (tự review trong phiên làm, chưa chạy ai-native-sdlc:review). Ngày: 2026-11-26. Pass và mức độ theo REVIEW.md.

## Findings
| # | Pass | Mức | File:line | Vấn đề và vì sao quan trọng | Status |
|---|---|---|---|---|---|
| 1 | Bugs | Nit | plugin/core/sandbox-policy.ts:9 | Plugin chạy từ checkout nên hook đã gợi ý tên tool mới (`mcp__plugin_context-hub_…__hub_exec`). Máy còn cài plugin tên cũ thì tool tên mới chưa tồn tại, cho đến khi cài lại. Chỉ xảy ra lúc chuyển tên. | won't fix: hướng dẫn cài lại ở progress.md next |
| 2 | Compliance | Nit | tests/plugin-hooks.test.ts:483 | Khẳng định phiên bản trong test đổi 0.5.0 → 0.6.0, và các test tên tool đổi sang tên mới. Hai đã đồng ý đổi khẳng định tên (intent); riêng việc tăng phiên bản là quyết định trong Design của progress.md. | Hai xác nhận 0.6.0 (2026-11-26) |

## Declined to judge
- Không đổi tên project `medviet` và các tài liệu trong `sdlc/changes/`: ngoài phạm vi theo intent.
- 6 ca đỏ của `bun test` (độ trễ, hiệu năng, race FLUSH_MS) có sẵn từ trước: chạy lại 6 file đó, bản đổi đạt 110/110, bản gốc đỏ 3 ca.

## Verdict
Ready to merge: Yes — Hai đã xác nhận 0.6.0; còn cài lại plugin trên máy thật (không phải sửa code).
