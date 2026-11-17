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

# Hợp đồng hook Codex CLI 0.169.0 (đã kiểm chứng một phần)

- `codex --version`: codex-cli 0.169.0 (cài qua nvm, gói npm `@openai/codex`, binary Rust `darwin-x64`)
- `bun --version`: 1.3.11
- Ngày đo: 2026-11-17, macOS (Darwin 24.6.0)
- Gói cài không có tài liệu hay schema đi kèm (chỉ `README.md` cài đặt). Nguồn bằng chứng, xếp theo độ tin cậy:
  - **[quan sát]** thấy chạy thật trên máy này: `codex exec`, `codex debug prompt-input`, `codex app-server` qua stdio, `codex mcp|plugin`, với thư mục cấu hình tạm.
  - **[schema]** JSON Schema nhúng trong binary (`codex app-server generate-json-schema`, và các schema `*.command.input/output` của hook lấy bằng `strings` trên binary). Nói binary "khai báo", chưa chứng minh hook chạy đúng như vậy.
  - **[chưa xác định]** không đo được.
- `CODEX_HOME` có hiệu lực: `codex doctor`, `codex app-server` (trường `codexHome` trong phản hồi `initialize`) và `codex exec` đều đọc/ghi thư mục tạm. Mọi thử nghiệm dưới đây dùng `CODEX_HOME=<thư mục tạm>`, repo git tạm chỉ có file giả, và probe ở `scripts/hook-probe/codex/` (`probe.ts` ghi stdin vào `$PROBE_OUT/<event>-<n>.json`, `echo-mcp.ts` là MCP stdio giả, `app-rpc.ts` gọi một request JSON-RPC tới `codex app-server` không cần model).
- **Không đăng nhập được trong thư mục tạm** (`codex login status`: "Not logged in"), và theo luật của task không dùng đăng nhập thật. Hai lần `codex exec` (prompt giả một dòng) đều bị `401 Unauthorized` trước khi model trả lời gì. Vì vậy không đo được bất cứ thứ gì cần phản hồi của model: hook `Stop`, `PostToolUse`, `PreToolUse`, và việc văn bản hook có tới model hay không. Hook `SessionStart`, `UserPromptSubmit`, `SessionEnd` thì chạy thật trước khi lỗi xảy ra nên có stdin thật.
- `codex` còn đọc một số thư mục ngoài `CODEX_HOME` (ví dụ `~/.agents/` cho skill và marketplace của người dùng), nên `CODEX_HOME` không cô lập hoàn toàn.

| mục | kết quả | bằng chứng | hệ quả cho Task 26 |
|---|---|---|---|
| 1. Hook đầu phiên / mỗi prompt / sau tool đọc-sửa file / dừng lượt / kết thúc phiên; cấu hình ở đâu; định dạng stdin | **có đủ năm**; thấy chạy thật: `SessionStart`, `UserPromptSubmit`, `SessionEnd`. `PostToolUse`, `Stop` chỉ ở mức schema. Tên tool trong `tool_name` [chưa xác định] | [quan sát] `hooks/list` (app-server) đọc được 5 hook trong `<CODEX_HOME>/hooks.json`; `codex exec --dangerously-bypass-hook-trust` chạy `SessionStart`, `UserPromptSubmit`, `SessionEnd` và ghi stdin (xem "Hình dạng stdin"). [schema] `HookEventName` = `preModelRequest, postModelRequest, preToolUse, permissionRequest, postToolUse, preCompact, postCompact, sessionStart, sessionEnd, userPromptSubmit, subagentStart, subagentStop, stop, interrupt`. Cấu hình đọc từ 4 nơi, [quan sát] qua `hooks/list`: `<CODEX_HOME>/hooks.json` (nguồn `user`), bảng `[[hooks.<Sự kiện>]]` trong `<CODEX_HOME>/config.toml` (nguồn `user`), `hooks/hooks.json` của plugin (nguồn `plugin`), `<repo>/.codex/hooks.json` (bị tắt tới khi repo được tin cậy). Nạp cùng lúc `hooks.json` và `config.toml` của một lớp thì có cảnh báo "prefer a single representation". **Hook chưa được tin cậy bị bỏ qua**: lần `exec` không bypass chỉ có hook đã `trusted` chạy (`SessionStart-1.json` duy nhất), hook `untrusted` thì không. Bypass bằng cờ `--dangerously-bypass-hook-trust` (chỉ cho `exec`/phiên, "DANGEROUS"). Với Codex, cuộc gọi tool sửa file là `apply_patch` còn đọc file đi qua shell/`exec` (tool trong `prompt-input` chỉ có `exec`, `wait`, `request_user_input*`, `sleep`, và nhóm `collaboration`), nên hook gợi ý file và nhật ký sửa của Claude Code (`Read\|Edit\|Write`) khó ánh xạ: phải đo tên tool thật khi có đăng nhập. | `AgentAdapter` cho Codex: `eventOf` ánh xạ `hook_event_name` 1-1 cho `SessionStart`, `UserPromptSubmit`, `PostToolUse`, `Stop`, `SessionEnd`. Phải có bước cài hook + cấp tin cậy (mục 8). Phần `tool` (gợi ý khi đọc, nhật ký sửa) để lại tới khi biết `tool_name`/`tool_input` của `apply_patch` và shell. |
| 2. Hook nào đưa văn bản vào ngữ cảnh model, định dạng stdout | **chưa xác định** (chỉ có schema) | [schema] stdout JSON `{"hookSpecificOutput":{"hookEventName":"<SessionStart\|UserPromptSubmit\|PostToolUse\|PreToolUse>","additionalContext":"<chuỗi>"}}` hợp lệ cho `SessionStart`, `UserPromptSubmit`, `PostToolUse`, `PreToolUse`, `SubagentStart`; `Stop`, `SessionEnd`, `PreCompact`, `PostCompact` không có `hookSpecificOutput` (binary có chuỗi "this event cannot emit additionalContext"). Có ngưỡng `additionalContextLimit` (mặc định 2.500 token, `0` tắt): quá ngưỡng thì văn bản được ghi ra đĩa và model chỉ thấy bản xem trước kèm hướng dẫn lấy lại. Không có phiên model nên chưa thấy được model đọc `PROBE-*-7391`. | Dùng cùng dạng stdout như bản Claude Code cho 4 sự kiện trên; nhưng **chưa được coi là đã kiểm chứng**. Khối trạng thái đầu phiên nên ngắn hơn 2.500 token hoặc chấp nhận bị cắt. Phải đo lại khi có đăng nhập. |
| 3. Hook dừng lượt có giữ agent làm tiếp được không | **chưa xác định** (chỉ có schema) | [schema] `stop.command.input` có `stop_hook_active` (bắt buộc) và `last_assistant_message`; `stop.command.output` nhận `{"decision":"block","reason":"..."}` ("reason" bắt buộc khi `block`, ghi trong mô tả schema), ngoài ra `continue`, `stopReason`, `suppressOutput`, `systemMessage`. Chưa thấy model làm tiếp. Dự phòng đã khai báo: khoá cấu hình `notify` (có trong danh sách khoá của binary) gọi chương trình ngoài khi hết lượt, payload kebab-case (theo chuỗi trong binary): `type:"agent-turn-complete"`, `thread-id`, `turn-id`, `cwd`, `client`, `input-messages`, `last-assistant-message`; `notify` không giữ được agent. | Giả định hợp đồng giống Claude Code (chặn khi `stop_hook_active` false). Phải kiểm bằng một phiên thật trước khi dựa vào. |
| 4. Thời gian tối đa mỗi hook | **đạt** (đã đo ở mức cấu hình; một phần ở mức hành vi) | [quan sát] `hooks/list`: không đặt `timeout` thì `timeoutSec` = 600 cho mọi sự kiện trừ `SessionEnd` = **1**. Đặt `"timeout": 7` thì `timeoutSec` = 7. Đặt `"timeout": 5` cho `SessionEnd` thì `timeoutSec` = 3 kèm cảnh báo `clamping SessionEnd hook timeout to 3s` (cũng hiện trong dòng JSONL của `exec`). Hành vi: ở lần `exec` đầu, probe `SessionEnd` (mặc định 1 s) ghi được tick 500 ms và không ghi được tick 1000 ms, tức bị cắt khoảng 1 s như bản Claude Code. Giới hạn 3 s đo ở mức cấu hình, không đo hành vi (hook bị bỏ qua vì chưa tin cậy ở lần chạy sau). | Giữ thiết kế Task 12: nộp ghi chú cuối phiên ở tiến trình tách rời, thoát ngay; có thể đặt `timeout` tối đa 3 cho `SessionEnd`. Các hook khác 600 s là dư, tự đặt `timeout` ngắn (vài giây) để không treo lượt. |
| 5. Khai báo MCP server stdio | **đạt** | [quan sát] `codex mcp add hubprobe --env PROBE_OUT=<dir> -- bun <script>` ghi vào `<CODEX_HOME>/config.toml` bảng `[mcp_servers.hubprobe]` (`command`, `args`, bảng con `env`). `codex mcp list/get` đọc lại được. `mcpServerStatus/list` (app-server): `serverInfo.name:"probe-echo"`, `tools.probe_echo`; `mcp.log` của server giả ghi `initialize`, `notifications/initialized`, `tools/list`, `resources/templates/list`, `resources/list`. Thư mục làm việc của server = thư mục làm việc của phiên. Tool gọi `mcpServer/tool/call` có trong schema, chưa gọi. Phía model có thấy và gọi được tool hay không: [chưa xác định]. Server MCP của plugin khai báo ở `.mcp.json` trong gốc plugin: `${PLUGIN_ROOT}` KHÔNG được thay trong `args` của MCP (server thoát ngay: "connection closed: initialize response"); đường dẫn tuyệt đối chạy; đặt `"cwd":"."` thì cwd là gốc plugin và `./echo-mcp.ts` chạy. | `plugin/bin/mcp-bridge.ts` đã đọc địa chỉ/token từ thư mục cấu hình nên chỉ cần `command="bun"`, `args=["<đường dẫn tuyệt đối tới mcp-bridge.ts>"]`. Gói plugin cho Codex dùng `.mcp.json` với `"cwd":"."` (hoặc `[mcp_servers.<tên>]` do trình cài ghi đường dẫn tuyệt đối). Tên tool model thấy (có tiền tố `mcp__...` hay không) [chưa xác định]. |
| 6. File hướng dẫn, skill, prompt | **đạt** cho AGENTS.md và skill; prompt tuỳ chỉnh không nạp | [quan sát] `codex debug prompt-input` (không cần đăng nhập, không gọi model) in ra danh sách đầu vào model thấy: `<CODEX_HOME>/AGENTS.md` rồi `--- project-doc ---` rồi `<repo>/AGENTS.md`, đều trong một khối `# AGENTS.md instructions for <cwd>` (vai `user`). Skill (mô tả hiện trong danh sách skill, vai `developer`) nạp từ `<CODEX_HOME>/skills/<tên>/SKILL.md`, `<repo>/.agents/skills/<tên>/SKILL.md` và từ plugin `skills/`. `<CODEX_HOME>/prompts/pp.md` thì không xuất hiện trong đầu vào model (mục `prompts` không được nạp như văn bản; có thể là lệnh slash, chưa thử). Khoá cấu hình liên quan trong binary: `project_doc_max_bytes`, `project_doc_fallback_filenames`; chuỗi `AGENTS.override.md` có trong binary, chưa thử. | Hướng dẫn cho agent đặt ở `AGENTS.md` (repo, tên chuẩn) và/hoặc skill `SKILL.md`; không cần hook để có chỉ dẫn tĩnh. Không phụ thuộc prompt tuỳ chỉnh. |
| 7. `session_id` và thư mục làm việc trong dữ liệu hook | **đạt** | [quan sát] Stdin thật của cả ba hook có `session_id` (cùng một UUID với `thread_id` trong sự kiện `thread.started` của `exec`) và `cwd`; còn có `transcript_path`, `model`, `permission_mode`. `turn_id` có ở `UserPromptSubmit` (và theo schema ở `PreToolUse`/`PostToolUse`/`Stop`) nhưng không có ở `SessionStart`/`SessionEnd`. `cwd` là đường dẫn đã giải symlink (`/private/tmp/...` khi truyền `/tmp/...`). | Cùng tên trường với Claude Code (`session_id`, `cwd`, `prompt`); `sessionId`/`cwd`/`prompt` của adapter dùng lại được. Chuẩn hoá `cwd` bằng `realpath` khi so với đường dẫn người dùng nhập. |
| 8. Cài gói cho Codex không sửa tay cấu hình của người dùng | **đạt một phần**: plugin cài được bằng lệnh, nhưng hook của plugin vẫn phải được cấp tin cậy | [quan sát] `codex plugin marketplace add <thư mục>` (nguồn local, có `.agents/plugins/marketplace.json`) rồi `codex plugin add <plugin>@<marketplace>` cài vào `<CODEX_HOME>/plugins/cache/<marketplace>/<plugin>/<phiên bản>/`, và Codex tự ghi `[marketplaces.*]` và `[plugins."<plugin>@<marketplace>"] enabled = true` vào `config.toml`. Plugin có `.codex-plugin/plugin.json` (`name`, `version`, `description`, `skills`, `hooks`, `mcpServers`): skill của plugin xuất hiện trong `prompt-input`; hook của plugin hiện trong `hooks/list` với nguồn `plugin`, `${PLUGIN_ROOT}` được thay thành thư mục cache; MCP của plugin chạy (xem mục 5). Sau `plugin add`, hook plugin ở trạng thái `untrusted`. Cấp tin cậy = ghi `[hooks.state."<key>"] trusted_hash = "<currentHash>"` vào `config.toml` (hook người dùng: dùng `currentHash` nguyên văn → `trusted`; hook plugin: `currentHash` có dạng `<a>/<b>`, ghi `trusted_hash = "<a>"` và `trusted_content_hash = "<b>"` → `trusted`; ghi cả chuỗi `<a>/<b>` vào `trusted_hash` thì ra `modified`). Giao diện TUI cũng có bước duyệt hook. Repo cần `[projects."<đường dẫn>"] trust_level = "trusted"` (hoặc `codex exec --trust`) thì hook/MCP cấp dự án `.codex/` mới chạy. Bản ghi tin cậy khi cài qua TUI hoặc cách khác ngoài ghi tay: [chưa xác định]. | Phương án cài chính: gói plugin Codex (`.codex-plugin/plugin.json` + `hooks/hooks.json` + `.mcp.json` + `skills/`) và một lệnh `codex plugin marketplace add` + `codex plugin add`; hướng dẫn người dùng duyệt hook trong TUI (hoặc ghi `hooks.state` qua `config/batchWrite` của app-server — chưa thử). Không dùng `--dangerously-bypass-hook-trust` cho người dùng thật. |

## Hình dạng stdin (chỉ tên trường, giá trị giả)

Thấy thật ([quan sát], `codex exec`, `--dangerously-bypass-hook-trust`):

- `SessionStart`: `{session_id, transcript_path, cwd, hook_event_name:"SessionStart", model, permission_mode:"bypassPermissions", source:"startup"}`. Không có `prompt`, không có `turn_id`.
- `UserPromptSubmit`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"UserPromptSubmit", model, permission_mode, prompt:"<nguyên văn>"}`.
- `SessionEnd`: `{session_id, transcript_path, cwd, hook_event_name:"SessionEnd", reason:"other"}` (schema chỉ liệt kê `other`).

Chỉ ở mức [schema] (chưa thấy chạy):

- `PostToolUse`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"PostToolUse", model, permission_mode, tool_name, tool_input, tool_response, tool_use_id}` (+ `agent_id`, `agent_type` tuỳ chọn).
- `PreToolUse`: như trên nhưng không có `tool_response`.
- `Stop`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"Stop", model, permission_mode, stop_hook_active, last_assistant_message}`.
- `SessionStart.source` ∈ `startup|resume|clear|compact|fork`; `permission_mode` ∈ `default|acceptEdits|plan|dontAsk|bypassPermissions`; `transcript_path` có thể là `null`.

Stdout (schema): `{continue, stopReason, suppressOutput, systemMessage}` dùng chung; `decision:"block"` + `reason` cho `Stop`, `UserPromptSubmit`, `PostToolUse`, `SubagentStop`; `PreToolUse` dùng `hookSpecificOutput.permissionDecision` (`allow|deny|ask`) + `permissionDecisionReason`, hoặc `decision` (`approve|block`).

## Cấu hình mẫu (đã được `hooks/list` và `mcp list` chấp nhận)

`<CODEX_HOME>/hooks.json` (cùng hình dạng với Claude Code; `timeout` tính bằng giây):

```json
{
  "hooks": {
    "SessionStart": [{ "hooks": [{ "type": "command", "command": "bun <đường dẫn>/probe.ts SessionStart", "timeout": 7 }] }],
    "PostToolUse": [{ "matcher": "apply_patch|Edit|Write|Read", "hooks": [{ "type": "command", "command": "bun <đường dẫn>/probe.ts PostToolUse" }] }]
  }
}
```

Tương đương trong `config.toml`: `[[hooks.UserPromptSubmit]]` rồi `[[hooks.UserPromptSubmit.hooks]]` với `type = "command"`, `command = "..."`, `timeout = 3`.

Cấp tin cậy (`config.toml`):

```toml
[hooks.state."<key hook từ hooks/list>"]
trusted_hash = "<currentHash>"
# hook plugin: currentHash = "<a>/<b>"
# trusted_hash = "<a>"
# trusted_content_hash = "<b>"

[projects."<đường dẫn repo>"]
trust_level = "trusted"
```

MCP stdio:

```toml
[mcp_servers.hub]
command = "bun"
args = ["<đường dẫn tuyệt đối>/mcp-bridge.ts"]
[mcp_servers.hub.env]
EXAMPLE = "value"
```

(hoặc `codex mcp add hub -- bun <đường dẫn>/mcp-bridge.ts`). Plugin `.mcp.json`: `{"mcpServers":{"hub":{"command":"bun","args":["./mcp-bridge.ts"],"cwd":"."}}}`.

Plugin (`<gốc>/.agents/plugins/marketplace.json` và `<gốc>/plugins/<tên>/.codex-plugin/plugin.json`):

```json
{ "name": "<marketplace>", "plugins": [{ "name": "<tên>", "source": { "source": "local", "path": "./plugins/<tên>" }, "policy": { "installation": "AVAILABLE" }, "category": "Productivity" }] }
```

```json
{ "name": "<tên>", "version": "0.0.1", "description": "...", "skills": "./skills/", "hooks": "./hooks/hooks.json", "mcpServers": "./.mcp.json" }
```

## Codex có / Codex không có (so với plugin Claude Code)

Codex có (khai báo hoặc quan sát; ghi rõ mức):

- Hook đầu phiên (`SessionStart`) [quan sát], cho phép trả `additionalContext` [schema]: khối trạng thái đầu phiên khả thi, chưa chứng minh model đọc được.
- Hook mỗi prompt (`UserPromptSubmit`) với trường `prompt` [quan sát], `additionalContext` [schema]: recall mỗi prompt khả thi.
- Hook `Stop` với `stop_hook_active` và `decision:"block"` [schema]: hỏi ghi chú khi dừng lượt khả thi nếu phiên thật xác nhận.
- Hook `SessionEnd` [quan sát]: ghi chú tự động cuối phiên khả thi, ngân sách 1 s mặc định, tối đa 3 s.
- Tool MCP qua stdio [quan sát phía Codex; phía model chưa đo], hướng dẫn qua `AGENTS.md` và skill [quan sát], cài bằng plugin bằng lệnh [quan sát].

Codex không có / chưa có:

- Gợi ý khi đọc file và nhật ký sửa file kiểu `Read|Edit|Write`: [chưa xác định]. `PostToolUse` có trong schema nhưng tên tool thật (`apply_patch`, tool shell) chưa đo; việc đọc file đi qua shell nên không có tín hiệu "đọc file" riêng. Coi là không có cho tới khi đo được.
- Hook không cần cấp tin cậy: không có. Hook chưa tin cậy bị bỏ qua im lặng (không có lỗi trong đầu ra `exec`).
- `${PLUGIN_ROOT}` trong `args` của `.mcp.json` plugin: không được thay thế (dùng `cwd:"."` hoặc đường dẫn tuyệt đối).
- Hook cấp dự án `.codex/hooks.json` khi repo chưa được tin cậy: bị tắt.
- Prompt tuỳ chỉnh trong `<CODEX_HOME>/prompts/`: không thấy trong đầu vào model.

## Chưa kiểm được

- Mọi thứ cần model trả lời, vì không có đăng nhập trong cấu hình tạm: văn bản `additionalContext` có tới model không (mục 2), `Stop` với `decision:"block"` có giữ agent làm tiếp không (mục 3), `PostToolUse`/`PreToolUse` chạy khi nào, `tool_name` và `tool_input` thật của sửa file và đọc file (mục 1), tên tool MCP model thấy và việc model gọi được (mục 5). Cần chủ máy cho phép chạy một phiên với đăng nhập thật (hoặc cung cấp cách đăng nhập vào cấu hình tạm), hoặc cho phép dùng nhà cung cấp model giả cục bộ.
- Hành vi cắt của `SessionEnd` ở mức 3 s (mới đo cấu hình), và `SessionEnd.reason` ngoài `other`.
- Hook ở cấp dự án khi repo đã được tin cậy; `AGENTS.override.md`; prompt tuỳ chỉnh như lệnh slash.
- Cấp tin cậy hook qua `config/batchWrite` của app-server hoặc qua TUI (chỉ mới thử ghi tay `hooks.state` trong cấu hình tạm); `plugin add` có tự cấp tin cậy khi dùng nguồn Git hay marketplace từ xa không.
- Hành vi của `notify` (chỉ có tên khoá và danh sách trường trong binary).
- Windows/Linux: chỉ đo trên macOS x64.
