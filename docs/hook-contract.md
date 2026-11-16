# Hợp đồng hook Claude Code (đã kiểm chứng)

- `claude --version`: 2.1.325 (Claude Code)
- `bun --version`: 1.3.11
- Ngày đo: 2026-11-16, macOS (Darwin 24.6.0)
- Cách đo: plugin thử `scripts/hook-probe/` (xoá được sau này) ghi nguyên stdin của mỗi hook vào `$PROBE_OUT/<event>-<n>.json`. Chạy trong repo git tạm, không phải dự án thật:
  `PROBE_OUT=<dir> claude -p "<prompt>" --plugin-dir scripts/hook-probe --output-format json --permission-mode acceptEdits --allowedTools "Read Edit Write mcp__plugin_hook-probe_probe-echo__probe_echo"`
- Cờ `--plugin-dir <path>` tồn tại và nạp được plugin từ thư mục (chỉ cho phiên đó), nên không cần marketplace tạm.
- Lần chạy nạp luôn cả plugin và hook toàn cục của người dùng; mỗi mục chỉ được phán xét theo file stdin thu được và theo việc câu trả lời của model có chứa `PROBE-<EVENT>-7391`.
- Các trường chung trong stdin của mọi hook: `session_id`, `transcript_path`, `cwd`, `hook_event_name`, (từ UserPromptSubmit trở đi) `prompt_id`, `permission_mode`, `effort`.

| mục | kết quả | bằng chứng | luật áp dụng cho các task sau |
|---|---|---|---|
| 1. Context từ `SessionStart` tới được model | đạt | Hook trả `{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"PROBE-SESSIONSTART-7391"}}`; model liệt kê được `PROBE-SESSIONSTART-7391`. Stdin: `{session_id, transcript_path, cwd, hook_event_name, source:"startup"}` (không có `prompt`). | Dùng `hookSpecificOutput.additionalContext` để đưa brief vào đầu phiên. Dùng `cwd` trong stdin để suy ra dự án; `source` cho biết startup/resume/clear. |
| 2. Context từ `UserPromptSubmit` tới được model; tên trường chứa prompt | đạt; trường là `prompt` | Model liệt kê được `PROBE-USERPROMPTSUBMIT-7391`. Stdin có `"prompt":"<nguyên văn prompt>"` cùng `prompt_id`, `permission_mode`. | Đọc prompt ở `stdin.prompt`; trả `hookSpecificOutput.hookEventName:"UserPromptSubmit"` + `additionalContext`. |
| 3. Context từ `PostToolUse` tới được model | đạt | Model liệt kê được `PROBE-POSTTOOLUSE-7391` (5 lần: Read, ToolSearch, Edit, Write, tool MCP). Stdin: `tool_name`, `tool_input`, `tool_response`, `tool_use_id`, `duration_ms`. | Có thể dùng `PostToolUse` cho Task 11. Hook cũng chạy cho cả tool phụ như `ToolSearch`, nên phải lọc theo `tool_name`/matcher. |
| 4. Context từ `PreToolUse` tới được model | đạt | Model liệt kê được `PROBE-PRETOOLUSE-7391`. Stdin: `tool_name`, `tool_input`, `tool_use_id`, `effort` (chưa có `tool_response`). | `PreToolUse` dùng được như phương án thay thế; mục 3 đạt nên không cần thay. |
| 5. Tên tool và trường đường dẫn file của Read, Edit, Write | đạt | `Read`: `tool_input.file_path` (đường dẫn tuyệt đối). `Edit`: `tool_input.{file_path, old_string, new_string, replace_all}`. `Write`: `tool_input.{file_path, content}`. Tool MCP: `tool_name` dạng `mcp__plugin_<plugin>_<server>__<tool>` kèm `mcp_server:{name,source}`. | Matcher `Read\|Edit\|Write`; lấy đường dẫn ở `tool_input.file_path`, đã là tuyệt đối nên cần tự chuyển về đường dẫn tương đối theo `cwd`. Bỏ qua mọi tool khác. |
| 6. `Stop` chặn được một lần và lần sau có `stop_hook_active` | đạt | Lần 1 trả `{"decision":"block","reason":"PROBE-STOP-7391"}`: model tiếp tục và trả lời thêm một lượt có nhắc `PROBE-STOP-7391`. Stdin lần 1: `stop_hook_active:false`; lần 2: `stop_hook_active:true`. Stdin còn có `last_assistant_message`, `background_tasks`, `session_crons`. | Hook Stop chỉ chặn khi `stop_hook_active` là false, để tránh vòng lặp. Có thể đọc `last_assistant_message` để lấy nội dung ghi chú. |
| 7. `SessionEnd` có chạy; tiến trình bị dừng sau bao lâu | đạt (chạy), nhưng bị dừng rất sớm | Hook chạy với stdin `{session_id, transcript_path, cwd, hook_event_name, reason:"other"}`. Probe ghi tick mỗi 500 ms: chỉ có tick 1 (501 ms) và tick 2 (1003 ms); không có tick 3 (1500 ms) và không có `SessionEnd-done.txt`. stderr: `SessionEnd hook [...] failed: Hook cancelled`. Ngân sách khoảng 1 giây (dưới 1,5 giây), khi `timeout` không đặt. | Dưới 2 giây: Task 12 bắt buộc chạy phần nộp ở tiến trình tách rời (spawn detached, thoát ngay) và không dựa vào việc hook sống đến khi xong. Chưa thử đặt `timeout` riêng trong hooks.json. |
| 8. Server MCP stdio với `${CLAUDE_PLUGIN_ROOT}` nối được | đạt | `.mcp.json` ở gốc plugin: `{"mcpServers":{"probe-echo":{"command":"bun","args":["${CLAUDE_PLUGIN_ROOT}/echo-mcp.ts"]}}}`. `mcp.log` ghi `argv1=<gốc plugin>/echo-mcp.ts`, rồi nhận `initialize`, `notifications/initialized`, `tools/list`, `tools/call`; tool trả `echo: hi`. Tên tool cho model: `mcp__plugin_hook-probe_probe-echo__probe_echo`; server tên `plugin:hook-probe:probe-echo`. Tool MCP của plugin là tool hoãn (deferred): model phải nạp bằng ToolSearch trước khi gọi, nên `--allowedTools` phải dùng đúng tên đầy đủ này. Server cũng nhận request lạ `server/discover` và nên trả `result:{}`. Biến `CLAUDE_PLUGIN_ROOT` có cả trong tiến trình hook lẫn trong lệnh `command` của hooks.json. | Khai báo MCP của plugin hub ở `.mcp.json` dùng `${CLAUDE_PLUGIN_ROOT}`; không cần cờ thêm. Trong `hooks.json` dùng `${CLAUDE_PLUGIN_ROOT}` cho đường dẫn script. |
| 9. Trường token của `claude -p --output-format json`; chạy không có plugin và MCP của hub | đạt | JSON có `usage.{input_tokens, output_tokens, cache_creation_input_tokens, cache_read_input_tokens}` (+ `output_tokens_details.thinking_tokens`, `iterations[]`), `modelUsage.<model>.{inputTokens, outputTokens, cacheReadInputTokens, cacheCreationInputTokens, costUSD}`, `total_cost_usd`, `duration_ms`, `num_turns`, `is_error`, `result`, `session_id`, `terminal_reason`. Không có plugin hub: bỏ `--plugin-dir` (hook của plugin chỉ nạp qua cờ này; chưa đo riêng lần chạy không có cờ). Tắt MCP: `--strict-mcp-config` (đã thử cùng `--plugin-dir`: hook plugin vẫn chạy, nhưng `mcp.log` không được tạo nghĩa là MCP của plugin không khởi động). `--bare` bỏ hook nhưng đòi `ANTHROPIC_API_KEY`/apiKeyHelper (OAuth không dùng được): lần thử thoát mã 1 vì không có khoá, nên không dùng cho đo bằng tài khoản này. | Đếm token từ `usage.*` (cộng input + cache_creation + cache_read nếu cần tổng vào), chi phí từ `total_cost_usd`. Chạy đối chứng "không hub": bỏ `--plugin-dir` hub và thêm `--strict-mcp-config`. Hook và plugin toàn cục khác của người dùng vẫn nạp; chưa kiểm chứng cách tắt một plugin đã cài toàn cục. |

## Luật thay thế (Step 4)

- Mục 3 đạt: Task 11 dùng `PostToolUse`; không cần chuyển sang `PreToolUse`.
- Mục 4 cũng đạt, nên cả hai phương án đều khả dụng.
- Mục 7 cho khoảng 1 giây (dưới 2 giây): Task 12 bắt buộc chạy phần nộp ở tiến trình tách rời.
- Mục 8 đạt: không dừng.
- Không có mục nào buộc ghi `blocked_by`.

## Chưa kiểm chứng

- `SessionEnd` với `timeout` tự đặt trong hooks.json (chỉ đo khi không đặt).
- `SessionEnd.reason` ở các tình huống khác ngoài `-p` (đo được `other`).
- Tắt một plugin hub đã cài toàn cục (ngoài việc bỏ `--plugin-dir`).
- Giá trị `source` của SessionStart ngoài `startup`.
