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
| 10. `PreToolUse` từ chối và lý do tới model (2026-11-20, Claude Code 2.1.329) | đạt | Probe `scripts/hook-probe/sandbox` (`PROBE_MODE=deny`) trả `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"PROBE-DENY-7391"}}` cho Bash; lệnh không chạy, model chép được `PreToolUse:Bash hook error: PROBE-DENY-7391`. | Hộp cách ly chặn bằng `permissionDecision:"deny"`; lời gọi thay thế đặt trong `permissionDecisionReason` tới được model (có tiền tố `PreToolUse:Bash hook error:`). |
| 11. `PostToolUse` thay output (2026-11-20) | đạt cho tool MCP; không cho Bash | `PROBE_MODE=replace` trả `updatedMCPToolOutput:"PROBE-REPLACE-7391"`: model thấy `PROBE-REPLACE-7391` thay cho `echo: hi` của `probe_echo`; cùng câu trả lời cho Bash bị bỏ qua, model vẫn thấy `hello-raw-55`. | Lớp thay sau khi chạy chỉ áp cho tool MCP. Với Bash/Read không chèn con trỏ (output gốc vẫn tới model). |
| 12. `Read` có `offset`/`limit` thỏa điều kiện đọc trước khi `Edit` (2026-11-20) | đạt | Read `big.txt` (300 dòng) offset 1 limit 20 rồi Edit dòng 5: "has been updated successfully", file đổi thật. | Chặn Read cả file lớn không ngăn agent sửa file: đọc một đoạn là đủ để Edit. |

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

# Hợp đồng hook Codex CLI 0.169.0 (đã kiểm chứng với provider giả cục bộ)

- `codex --version`: codex-cli 0.169.0 (cài qua nvm, gói npm `@openai/codex`, binary Rust `darwin-x64`)
- `bun --version`: 1.3.11
- Ngày đo: 2026-11-17, macOS (Darwin 24.6.0)
- Gói cài không có tài liệu hay schema đi kèm (chỉ `README.md` cài đặt). Nguồn bằng chứng, xếp theo độ tin cậy:
  - **[quan sát]** thấy chạy thật trên máy này: `codex exec`, `codex debug prompt-input`, `codex app-server` qua stdio, `codex mcp|plugin`, với thư mục cấu hình tạm.
  - **[schema]** JSON Schema nhúng trong binary (`codex app-server generate-json-schema`, và các schema `*.command.input/output` của hook lấy bằng `strings` trên binary). Nói binary "khai báo", chưa chứng minh hook chạy đúng như vậy.
  - **[chưa xác định]** không đo được.
- `CODEX_HOME` có hiệu lực: `codex doctor`, `codex app-server` (trường `codexHome` trong phản hồi `initialize`) và `codex exec` đều đọc/ghi thư mục tạm. Mọi thử nghiệm dưới đây dùng `CODEX_HOME=<thư mục tạm>`, repo git tạm chỉ có file giả, và probe ở `scripts/hook-probe/codex/` (`probe.ts` ghi stdin vào `$PROBE_OUT/<event>-<n>.json`, `echo-mcp.ts` là MCP stdio giả, `app-rpc.ts` gọi một request JSON-RPC tới `codex app-server` không cần model).
- **Không đăng nhập được trong thư mục tạm** (`codex login status`: "Not logged in"), và theo luật của task không dùng đăng nhập thật. Vòng 1 có hai lần `codex exec` tới dịch vụ thật bị `401`; vòng 2 và 3 không cố gửi gì ra ngoài, với một ngoại lệ không loại trừ được: một lần `codex debug models` (không có thông tin đăng nhập) chạy trước khi dựng sandbox, có thể đã gọi mạng. Mọi phép đo cần phản hồi model dùng **provider giả cục bộ** (`scripts/hook-probe/codex/fake-provider.ts`, nghe `127.0.0.1`, nói Responses API qua SSE, ghi mỗi body request vào file) khai báo bằng `model_provider` trong `config.toml` tạm, và Codex chạy trong `sandbox-exec` chặn mọi kết nối ra ngoài trừ loopback (kiểm: kết nối tới địa chỉ ngoài báo `Operation not permitted`). Nhật ký của server giả chỉ có `POST /v1/responses`. Mọi phép đo dùng `codex exec` (không tương tác); giao diện TUI **chưa được chạy**. Tái lập: `scripts/hook-probe/codex/` (`no-external-network.sb`, `scenarios/*.json` là các phản hồi kịch bản của provider giả, `hooks.template.json`, `config.template.toml`, `guard.ts`); `fake-provider.ts` và `app-rpc.ts` từ chối chạy khi `CODEX_HOME` chưa đặt hoặc trỏ vào `~/.codex` thật. Kết quả vì thế đúng với **model giả**, không phải model thật.
- `codex` còn đọc một số thư mục ngoài `CODEX_HOME` (ví dụ `~/.agents/` cho skill và marketplace của người dùng), nên `CODEX_HOME` không cô lập hoàn toàn.

| mục | kết quả | bằng chứng | hệ quả cho Task 26 |
|---|---|---|---|
| 1. Hook đầu phiên / mỗi prompt / sau tool đọc-sửa file / dừng lượt / kết thúc phiên; cấu hình ở đâu; định dạng stdin | **đạt**, đủ năm sự kiện, cả năm đã thấy chạy thật (với model giả cục bộ) | [quan sát] `hooks/list` (app-server) đọc được hook trong `<CODEX_HOME>/hooks.json`; `codex exec` với model giả cục bộ chạy `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`, `SessionEnd` và ghi stdin (xem "Hình dạng stdin"). [schema] `HookEventName` còn có `preModelRequest, postModelRequest, permissionRequest, preCompact, postCompact, subagentStart, subagentStop, interrupt`. Cấu hình đọc từ 4 nơi, [quan sát] qua `hooks/list`: `<CODEX_HOME>/hooks.json` (nguồn `user`), bảng `[[hooks.<Sự kiện>]]` trong `<CODEX_HOME>/config.toml` (nguồn `user`), `hooks/hooks.json` của plugin (nguồn `plugin`), `<repo>/.codex/hooks.json` (bị tắt tới khi repo được tin cậy). Nạp cùng lúc `hooks.json` và `config.toml` của một lớp thì có cảnh báo "prefer a single representation". **Hook chưa được tin cậy bị bỏ qua** im lặng (lần `exec` không bypass chỉ có hook `trusted` chạy); bypass bằng `--dangerously-bypass-hook-trust`. Matcher khớp theo `tool_name` bằng regex: `^Bash$` khớp shell; `Edit\|Write` khớp cả `apply_patch` (có bí danh, nhưng `tool_name` gửi vào hook vẫn là `apply_patch`). | `eventOf` ánh xạ `hook_event_name` 1-1 cho cả năm sự kiện chuẩn. Cần bước cài hook + cấp tin cậy (mục 8). Tên và hình dạng tool xem mục "Tên tool" dưới bảng. |
| 2. Hook nào đưa văn bản vào ngữ cảnh model, định dạng stdout | **đạt** cho `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse` (với model giả cục bộ: thấy trong request mà model sẽ nhận, chưa thấy model thật đọc) | [quan sát, provider giả] Mỗi hook in `{"hookSpecificOutput":{"hookEventName":"<Sự kiện>","additionalContext":"PROBE-<SỰ KIỆN>-7391"}}`. Trong body request `POST /v1/responses` (mảng `input`), mỗi chuỗi là một message vai **`developer`**, kiểu `input_text`, nguyên văn không bọc: `SessionStart` ở vị trí 6 (sau message vai `user` chứa AGENTS.md + `<environment_context>` ở vị trí 5, trước prompt người dùng ở vị trí 7); `UserPromptSubmit` ở vị trí 8 (ngay sau prompt); `PreToolUse` nằm ngay sau `custom_tool_call` của lượt gọi tool, `PostToolUse` ngay sau đó và trước `custom_tool_call_output`. Cả ba lượt gọi tool (đọc, sửa, thêm file) đều có cả hai. [schema] ngưỡng `additionalContextLimit` (mặc định 2.500 token, `0` tắt): quá ngưỡng thì văn bản ghi ra đĩa và model chỉ thấy bản xem trước kèm hướng dẫn lấy lại (chưa thử). | Dùng cùng dạng stdout như bản Claude Code cho 4 sự kiện này. Khối trạng thái đầu phiên là message `developer` đứng trước prompt đầu tiên; recall mỗi prompt là message `developer` sau prompt. Giữ khối ngắn hơn 2.500 token. Hành vi với model thật vẫn nên kiểm một lần (mục "Chưa kiểm được"). |
| 3. Hook dừng lượt có giữ agent làm tiếp được không | **đạt** (với model giả cục bộ) | [quan sát, provider giả] Lần 1 hook `Stop` in `{"decision":"block","reason":"PROBE-STOP-7391"}`: Codex gửi thêm request thứ hai tới provider; request đó chứa toàn bộ lịch sử cộng một message vai **`user`** ở cuối: `<hook_prompt hook_run_id="stop:5:<đường dẫn hooks.json>">PROBE-STOP-7391</hook_prompt>`. Stdin lần 1: `stop_hook_active:false`, `last_assistant_message:"FAKE-HELLO"`; lần 2 (sau khi model trả lời tiếp): `stop_hook_active:true`, `last_assistant_message:"FAKE-FINAL"`. Lần 2 probe không chặn nên phiên kết thúc (JSONL: hai `agent_message`, rồi `turn.completed`). Dự phòng khai báo, không cần nữa: khoá `notify` (payload kebab-case trong binary: `agent-turn-complete`, `thread-id`, `turn-id`, `cwd`, `client`, `input-messages`, `last-assistant-message`), không giữ được agent. | Hợp đồng giống Claude Code: chặn chỉ khi `stop_hook_active` là false để tránh vòng lặp; `reason` tới model như một message `user` bọc trong thẻ `<hook_prompt>`. |
| 4. Thời gian tối đa mỗi hook | **đạt** (đã đo ở mức cấu hình; một phần ở mức hành vi) | [quan sát] `hooks/list`: không đặt `timeout` thì `timeoutSec` = 600 cho mọi sự kiện trừ `SessionEnd` = **1**. Đặt `"timeout": 7` thì `timeoutSec` = 7. Đặt `"timeout": 5` cho `SessionEnd` thì `timeoutSec` = 3 kèm cảnh báo `clamping SessionEnd hook timeout to 3s` (cũng hiện trong dòng JSONL của `exec`). Hành vi: ở lần `exec` đầu, probe `SessionEnd` (mặc định 1 s) ghi được tick 500 ms và không ghi được tick 1000 ms, tức bị cắt khoảng 1 s như bản Claude Code. Giới hạn 3 s đo cả hành vi (model giả): với `timeout` 3, probe ghi tick 0,5 … 2,5 s và không ghi tick 3,0 s. | Giữ thiết kế Task 12: nộp ghi chú cuối phiên ở tiến trình tách rời, thoát ngay; có thể đặt `timeout` tối đa 3 cho `SessionEnd`. Các hook khác 600 s là dư, tự đặt `timeout` ngắn (vài giây) để không treo lượt. |
| 5. Khai báo MCP server stdio | **đạt** | [quan sát] `codex mcp add hubprobe --env PROBE_OUT=<dir> -- bun <script>` ghi vào `<CODEX_HOME>/config.toml` bảng `[mcp_servers.hubprobe]` (`command`, `args`, bảng con `env`). `codex mcp list/get` đọc lại được. `mcpServerStatus/list` (app-server): `serverInfo.name:"probe-echo"`, `tools.probe_echo`; `mcp.log` của server giả ghi `initialize`, `notifications/initialized`, `tools/list`, `resources/templates/list`, `resources/list`. Thư mục làm việc của server = thư mục làm việc của phiên. Tool gọi `mcpServer/tool/call` có trong schema, chưa gọi. Phía model [quan sát, provider giả]: model gọi được tool qua JS `tools.mcp__hubprobe__probe_echo({text:"hi"})`; Codex chạy server, trả `echo: hi`; hook `PreToolUse`/`PostToolUse` thấy `tool_name:"mcp__hubprobe__probe_echo"`. Server MCP của plugin khai báo ở `.mcp.json` trong gốc plugin: `${PLUGIN_ROOT}` KHÔNG được thay trong `args` của MCP (server thoát ngay: "connection closed: initialize response"); đường dẫn tuyệt đối chạy; đặt `"cwd":"."` thì cwd là gốc plugin và `./echo-mcp.ts` chạy. | `plugin/bin/mcp-bridge.ts` đã đọc địa chỉ/token từ thư mục cấu hình nên chỉ cần `command="bun"`, `args=["<đường dẫn tuyệt đối tới mcp-bridge.ts>"]`. Gói plugin cho Codex dùng `.mcp.json` với `"cwd":"."` (hoặc `[mcp_servers.<tên>]` do trình cài ghi đường dẫn tuyệt đối). Tên tool: `mcp__<server>__<tool>`. |
| 6. File hướng dẫn, skill, prompt | **đạt** cho AGENTS.md và skill; prompt tuỳ chỉnh không nạp | [quan sát] `codex debug prompt-input` (không cần đăng nhập, không gọi model) in ra danh sách đầu vào model thấy: `<CODEX_HOME>/AGENTS.md` rồi `--- project-doc ---` rồi `<repo>/AGENTS.md`, đều trong một khối `# AGENTS.md instructions for <cwd>` (vai `user`). Skill (mô tả hiện trong danh sách skill, vai `developer`) nạp từ `<CODEX_HOME>/skills/<tên>/SKILL.md`, `<repo>/.agents/skills/<tên>/SKILL.md` và từ plugin `skills/`. `<CODEX_HOME>/prompts/pp.md` thì không xuất hiện trong đầu vào model (mục `prompts` không được nạp như văn bản; có thể là lệnh slash, chưa thử). Khoá cấu hình liên quan trong binary: `project_doc_max_bytes`, `project_doc_fallback_filenames`; chuỗi `AGENTS.override.md` có trong binary, chưa thử. | Hướng dẫn cho agent đặt ở `AGENTS.md` (repo, tên chuẩn) và/hoặc skill `SKILL.md`; không cần hook để có chỉ dẫn tĩnh. Không phụ thuộc prompt tuỳ chỉnh. |
| 7. `session_id` và thư mục làm việc trong dữ liệu hook | **đạt** | [quan sát] Stdin thật của cả ba hook có `session_id` (cùng một UUID với `thread_id` trong sự kiện `thread.started` của `exec`) và `cwd`; còn có `transcript_path`, `model`, `permission_mode`. `turn_id` có ở `UserPromptSubmit` (và theo schema ở `PreToolUse`/`PostToolUse`/`Stop`) nhưng không có ở `SessionStart`/`SessionEnd`. `cwd` là đường dẫn đã giải symlink (`/private/tmp/...` khi truyền `/tmp/...`). | Cùng tên trường với Claude Code (`session_id`, `cwd`, `prompt`); `sessionId`/`cwd`/`prompt` của adapter dùng lại được. Chuẩn hoá `cwd` bằng `realpath` khi so với đường dẫn người dùng nhập. |
| 8. Cài gói cho Codex không sửa tay cấu hình của người dùng | **đạt một phần**: plugin cài được bằng lệnh, nhưng hook của plugin vẫn phải được cấp tin cậy | [quan sát] `codex plugin marketplace add <thư mục>` (nguồn local, có `.agents/plugins/marketplace.json`) rồi `codex plugin add <plugin>@<marketplace>` cài vào `<CODEX_HOME>/plugins/cache/<marketplace>/<plugin>/<phiên bản>/`, và Codex tự ghi `[marketplaces.*]` và `[plugins."<plugin>@<marketplace>"] enabled = true` vào `config.toml`. Plugin có `.codex-plugin/plugin.json` (`name`, `version`, `description`, `skills`, `hooks`, `mcpServers`): skill của plugin xuất hiện trong `prompt-input`; hook của plugin hiện trong `hooks/list` với nguồn `plugin`, `${PLUGIN_ROOT}` được thay thành thư mục cache; MCP của plugin chạy (xem mục 5). Sau `plugin add`, hook plugin ở trạng thái `untrusted`. Cấp tin cậy = ghi `[hooks.state."<key>"] trusted_hash = "<currentHash>"` vào `config.toml` (hook người dùng: dùng `currentHash` nguyên văn → `trusted`; hook plugin: `currentHash` có dạng `<a>/<b>`, ghi `trusted_hash = "<a>"` và `trusted_content_hash = "<b>"` → `trusted`; ghi cả chuỗi `<a>/<b>` vào `trusted_hash` thì ra `modified`). Giao diện TUI cũng có bước duyệt hook. Repo cần `[projects."<đường dẫn>"] trust_level = "trusted"` (hoặc `codex exec --trust`) thì hook/MCP cấp dự án `.codex/` mới chạy. Không cần sửa tay: app-server `config/batchWrite` với `keyPath:"hooks.state"`, `mergeStrategy:"upsert"` ghi được `trusted_hash` (thử với hook người dùng, tất cả thành `trusted`; xem "Cấu hình mẫu"). | **Tuyến đã được thử thật (nên dùng cho Task 26):** ghi `hooks.json` ở `<CODEX_HOME>` (cấp người dùng) cùng `[mcp_servers.*]` trong `config.toml`, rồi chạy `codex app-server` (stdio), gọi `hooks/list` và `config/batchWrite` (`hooks.state`) để cấp tin cậy; hash đổi khi lệnh hoặc matcher đổi nên chạy lại sau mỗi lần nâng cấp. **Tuyến plugin chưa được chứng minh đầy đủ:** `plugin add` cài được và hook plugin hiện trong `hooks/list`, nhưng hook plugin chưa từng được thấy chạy trong `codex exec`, và `config/batchWrite` chưa được thử cho hook plugin (hash dạng `<a>/<b>`). Chỉ dùng tuyến plugin sau khi kiểm hai điểm đó. Không dùng `--dangerously-bypass-hook-trust` cho người dùng thật. |

## Hình dạng stdin (chỉ tên trường, giá trị giả)

Thấy thật (`codex exec`, chạy với model giả cục bộ, hook được cấp tin cậy):

- `SessionStart`: `{session_id, transcript_path, cwd, hook_event_name:"SessionStart", model, permission_mode, source:"startup"}`. Không có `prompt`, không có `turn_id`.
- `UserPromptSubmit`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"UserPromptSubmit", model, permission_mode, prompt:"<nguyên văn>"}`.
- `PreToolUse`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"PreToolUse", model, permission_mode, tool_name, tool_input, tool_use_id}`.
- `PostToolUse`: như `PreToolUse` cộng `tool_response`.
- `Stop`: `{session_id, turn_id, transcript_path, cwd, hook_event_name:"Stop", model, permission_mode, stop_hook_active, last_assistant_message}`.
- `SessionEnd`: `{session_id, transcript_path, cwd, hook_event_name:"SessionEnd", reason:"other"}`.
- `permission_mode` thấy là `bypassPermissions` (do `approval_policy = "never"` + `sandbox_mode = "danger-full-access"` của cấu hình thử).

Chỉ ở mức [schema]: `SessionStart.source` ∈ `startup|resume|clear|compact|fork`; `permission_mode` ∈ `default|acceptEdits|plan|dontAsk|bypassPermissions`; `transcript_path` có thể là `null`; `agent_id`, `agent_type` tuỳ chọn.

Stdout: `{continue, stopReason, suppressOutput, systemMessage}` dùng chung; `decision:"block"` + `reason` cho `Stop` (đã thấy), `UserPromptSubmit`, `PostToolUse`, `SubagentStop` (schema); `PreToolUse` dùng `hookSpecificOutput.permissionDecision` (`allow|deny|ask`) + `permissionDecisionReason`, hoặc `decision` (`approve|block`) (schema).

## Tên tool và đường dẫn file trong hook (quan sát, model giả cục bộ, `codex exec`)

**Giới hạn của phép đo này:** tất cả đo bằng `codex exec` với provider giả cục bộ; giao diện TUI tương tác không được chạy. Bề mặt tool phụ thuộc **danh mục model** (`codex debug models`) và model thật quyết định gọi tool nào, nên không được coi bảng dưới đây đúng cho mọi model:

- Slug `gpt-6.1-sol` (cùng nhóm `tool_mode=code_mode_only`, 11 slug trong danh mục) chỉ có tool tự do `exec` (JavaScript) với tool lồng bên trong (`tools.exec_command(...)`, `tools.apply_patch(...)`, `tools.mcp__<server>__<tool>(...)`). Hook **không** chạy cho `exec` bọc ngoài mà cho từng tool lồng.
- Slug `gpt-5.5` (nhóm khác trong danh mục) có tool phẳng: hàm `exec_command`, tool tự do `apply_patch`, `write_stdin`, `view_image`... không có `exec`. Đã chạy lại với `function_call exec_command` + `custom_tool_call apply_patch`: hook thấy cùng `tool_name`/`tool_input` (`Bash` với `{command}`, `apply_patch` với `{command:<patch>}`), cùng dạng `tool_response`.
- Slug không có trong danh mục (đã thử `unknown-model-x`): Codex báo "Model metadata ... not found. Defaulting to fallback metadata", bề mặt tool dự phòng **không có tool `apply_patch`** (chỉ `exec_command`, `write_stdin`, `view_image`, ...). Model như vậy sửa file bằng lệnh shell nên nhật ký sửa dựa vào `apply_patch` sẽ không thấy gì.
- Vì vậy adapter không nên giả định `exec`/`apply_patch` có mặt với mọi model; chỉ dựa vào `tool_name` và `tool_input` thấy trong hook (hai dạng trên), và coi sửa file không qua `apply_patch` là không nhìn thấy được.

| hành động | `tool_name` | `tool_input` | `tool_response` (PostToolUse) |
|---|---|---|---|
| chạy lệnh shell (ví dụ `cat notes.txt`) | `Bash` | `{command:"cat notes.txt"}` (tên tham số của tool là `cmd`, hook thấy `command`) | chuỗi: đầu ra thô (`"dummy\n"`) |
| sửa file có sẵn | `apply_patch` | `{command:"*** Begin Patch\n*** Update File: notes.txt\n@@\n-dummy\n+dummy edited\n*** End Patch\n"}` | chuỗi: `Exit code: 0 / Wall time: ... / Output: / Success. Updated the following files: / M notes.txt` |
| thêm file | `apply_patch` | `...*** Add File: sub/new.txt\n+hello new...` | `... A sub/new.txt` |
| một patch chạm nhiều file | `apply_patch` (một sự kiện) | một chuỗi patch có nhiều dòng `*** Update File:` / `*** Add File:` | liệt kê mỗi file một dòng, **thứ tự khác thứ tự trong patch** (`A sub/two.txt`, `M notes.txt`, `M b.txt`) |
| xoá file | `apply_patch` | `*** Delete File: b.txt` | `D b.txt` |
| đổi tên | `apply_patch` | `*** Update File: notes.txt` rồi dòng `*** Move to: moved.txt` | chỉ `M moved.txt` (nguồn không xuất hiện trong phản hồi) |
| đường dẫn tuyệt đối trong repo | `apply_patch` | `*** Update File: <repo tuyệt đối>/moved.txt` (giữ nguyên, tuyệt đối; đường dẫn là realpath `/private/tmp/...`) | `M <đường dẫn tuyệt đối>` |
| `apply_patch <<'EOF' ... EOF` chạy qua shell | **`Bash`** | `{command:"apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: heredoc.txt\n+via shell\n*** End Patch\nEOF"}` | **không có PostToolUse**; chỉ có PreToolUse. File vẫn được tạo (Codex nhận ra lệnh và ghi nhận `file_change`) |
| tool MCP | `mcp__<server>__<tool>` (ví dụ `mcp__hubprobe__probe_echo`) | đối số JSON của tool (`{text:"hi"}`) | đối tượng `{content:[{type:"text",text:"echo: hi"}]}` |

Quy tắc cho adapter (đọc đường dẫn bị chạm ra khỏi một patch):

- Với `tool_name === "apply_patch"`, lấy **mọi** dòng bắt đầu bằng `*** Add File: `, `*** Update File: ` và `*** Delete File: ` trong `tool_input.command`, cộng đích của `*** Move to: ` (dòng này đứng ngay sau dòng `*** Update File:` của nguồn). Phần còn lại của dòng (sau dấu cách) là đường dẫn.
- **Một sự kiện công cụ có thể mang nhiều đường dẫn.** `AgentAdapter.tool()` hiện trả một `{kind, path}`: với Codex phải trả danh sách (hoặc chọn quy ước rõ, ví dụ chỉ file đầu tiên, và ghi lại phần bị bỏ). Đây là giới hạn đường dẫn đơn của kiểu trả về, cần quyết định ở Task 26.
- Xoá file (`Delete File`) và đổi tên (`Move to`) có trong dữ liệu: coi `Delete` là một sửa (kind phân biệt nếu muốn) và với `Move to` ghi cả nguồn (dòng `Update File`) lẫn đích (dòng `Move to`); đây là quy ước đề xuất, Codex không quy định.
- Đường dẫn có thể là tương đối (so với `cwd` của hook) hoặc tuyệt đối (đã thấy trong `tool_input` và `tool_response`); chuẩn hoá bằng `cwd` + `realpath` (`cwd` thấy ở dạng realpath, ví dụ `/private/tmp/...`).
- Sửa file bằng `Bash` (`sed -i`, `>`, `tee`, và `apply_patch <<EOF`) không có `tool_name:"apply_patch"`; riêng `apply_patch` qua shell chỉ có `PreToolUse` (không có `PostToolUse`). Muốn bắt được phải đọc `PreToolUse` với `tool_name:"Bash"` và `tool_input.command` bắt đầu bằng `apply_patch`, rồi áp dụng cùng cách đọc dòng `***`. Chưa kiểm tra các hình thức khác (ví dụ `cat <<EOF | apply_patch`).
- **Đọc file không nhận biết được một cách tin cậy**: không có tool "đọc file" riêng. Đọc đi qua `Bash` với `tool_input.command` là chuỗi lệnh tự do. Chỉ đoán được đường dẫn bằng cách phân tích lệnh (`cat x`, `sed -n ... x`, `head x`, `rg ... x`), và lệnh như `python -c`/pipe/glob thì mất. Gợi ý khi đọc file kiểu Claude Code (`Read`) phải coi là **không có** trên Codex; nếu vẫn muốn, chỉ làm best-effort từ `Bash` và chấp nhận bỏ sót.

## Cấu hình mẫu (đã được `hooks/list` và `codex exec` chấp nhận)

`<CODEX_HOME>/hooks.json` (cùng hình dạng với Claude Code; `timeout` tính bằng giây):

```json
{
  "hooks": {
    "SessionStart": [{ "hooks": [{ "type": "command", "command": "bun <đường dẫn>/probe.ts SessionStart", "timeout": 7 }] }],
    "PostToolUse": [{ "matcher": "apply_patch", "hooks": [{ "type": "command", "command": "bun <đường dẫn>/probe.ts PostToolUse" }] }]
  }
}
```

Tương đương trong `config.toml`: `[[hooks.UserPromptSubmit]]` rồi `[[hooks.UserPromptSubmit.hooks]]` với `type = "command"`, `command = "..."`, `timeout = 3`.

Cấp tin cậy cho hook. Bản ghi tay trong `config.toml`:

```toml
[hooks.state."<key hook từ hooks/list>"]
trusted_hash = "<currentHash>"
# hook plugin: currentHash = "<a>/<b>"
# trusted_hash = "<a>"
# trusted_content_hash = "<b>"

[projects."<đường dẫn repo>"]
trust_level = "trusted"
```

`<key>` và `<currentHash>` lấy từ phản hồi `hooks/list` (`key`, `currentHash`); hash đổi khi lệnh hoặc matcher của hook đổi (hook về lại `modified`/`untrusted`). Cách không sửa tay: gọi `codex app-server` (stdio JSON-RPC) `hooks/list` rồi `config/batchWrite` với `{"edits":[{"keyPath":"hooks.state","mergeStrategy":"upsert","value":{"<key>":{"trusted_hash":"<currentHash>"}}}]}`; đã thử trong cấu hình tạm: `status:"ok"`, tất cả hook thành `trusted`.

Model giả cục bộ (chỉ để đo; không phải cấu hình cho người dùng), `config.toml`:

```toml
model = "gpt-6.1-sol"
model_provider = "fake"
[model_providers.fake]
name = "fake"
base_url = "http://127.0.0.1:<cổng>/v1"
requires_openai_auth = false
supports_websockets = false
request_max_retries = 0
stream_max_retries = 0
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

Mức bằng chứng: "[giả]" = thấy trong request gửi cho provider giả cục bộ, chưa thấy với model thật.

Codex có:

- Khối trạng thái đầu phiên: `SessionStart` + `additionalContext` tới model dưới dạng message `developer` trước prompt đầu [giả].
- Recall mỗi prompt: `UserPromptSubmit` có trường `prompt`, `additionalContext` tới model dưới dạng message `developer` ngay sau prompt [giả].
- Nhật ký sửa file: `PostToolUse` với `tool_name:"apply_patch"`, đường dẫn trong các dòng `*** Add File:`, `*** Update File:`, `*** Delete File:` và đích của `*** Move to:` của `tool_input.command` [giả]; một sự kiện có thể mang nhiều đường dẫn (đã thấy 3). Chỉ phủ sửa bằng `apply_patch` có tool_name `apply_patch`; `apply_patch <<EOF` qua shell chỉ có `PreToolUse` với `tool_name:"Bash"`; sửa bằng `sed -i`/`>` không thấy được. Bề mặt tool phụ thuộc model (xem mục tên tool).
- Hỏi ghi chú khi dừng lượt: `Stop` + `decision:"block"` giữ agent làm tiếp, `reason` tới model như message `user` bọc `<hook_prompt>`, `stop_hook_active` true ở lần sau [giả].
- Ghi chú tự động cuối phiên: `SessionEnd` chạy, ngân sách mặc định 1 s, tối đa 3 s (đã thấy tick 2,5 s được ghi và tick 3,0 s thì không, với `timeout` 3).
- Tool MCP stdio: model gọi được (JS `tools.mcp__<server>__<tool>`), Codex nối server, hook thấy `tool_name` dạng `mcp__<server>__<tool>` [giả]. `AGENTS.md` và skill nạp như mô tả ở mục 6.

Codex không có:

- Gợi ý khi đọc file: không có tool đọc file; chỉ có `Bash` với lệnh tự do, đường dẫn không lấy lại được một cách tin cậy. Coi là không có (chỉ làm best-effort nếu muốn).
- Nhật ký cho sửa file bằng lệnh shell: không nhận biết được.
- Hook không cần cấp tin cậy: không có; hook chưa tin cậy bị bỏ qua im lặng.
- `${PLUGIN_ROOT}` trong `args` của `.mcp.json` plugin: không được thay thế (dùng `cwd:"."` hoặc đường dẫn tuyệt đối).
- Hook cấp dự án `.codex/hooks.json` khi repo chưa được tin cậy: bị tắt.
- Prompt tuỳ chỉnh trong `<CODEX_HOME>/prompts/`: không thấy trong đầu vào model.

## Codex đọc gì ngoài `CODEX_HOME`

Các lệnh Codex đọc thư mục `~/.agents/` của người dùng ngay cả khi `CODEX_HOME` là thư mục tạm (chưa đọc nội dung, chỉ thấy tên trong đầu ra): skill người dùng (`~/.agents/skills`, theo chuỗi `.agents/skills` trong binary và danh sách skill trong `prompt-input`) và marketplace plugin `~/.agents/plugins/marketplace.json` (hiện ra trong `codex plugin list`). Phép đo hook, tool, MCP và trình cài plugin ở trên không phụ thuộc vào các thư mục đó (`hooks/list` chỉ liệt kê hook thử, request tới provider giả chứa thêm danh sách skill của người dùng nhưng đó không phải điều đang đo). Với người dùng thật, `CODEX_HOME` không cô lập hoàn toàn.

## Chưa kiểm được

- **Giới hạn đường dẫn đơn của adapter:** một sự kiện `apply_patch` có thể chạm nhiều file (đã thấy 3), còn `AgentAdapter.tool()` trả một `{kind, path}`; cần quyết định cách trả (danh sách hay chọn một) ở Task 26.
- Chưa thử: patch lỗi (hook `PostToolUse` có chạy khi patch thất bại không), dòng `*** End of File`, đường dẫn có dấu cách hoặc dấu nháy, đường dẫn ra ngoài repo, các hình thức shell khác như `cat <<EOF | apply_patch`, nhiều lệnh trong một `Bash`.
- Bề mặt tool theo model: chỉ đo `gpt-6.1-sol` (tool `exec`), `gpt-5.5` (tool phẳng) và một slug không có trong danh mục (không có `apply_patch`); các slug khác và model mà người dùng thật chọn chưa đo. Model thật có thể chọn lệnh khác (ví dụ `apply_patch` qua shell) so với kịch bản.
- Giao diện TUI tương tác chưa được chạy; chỉ `codex exec`.
- Mọi điều ở mục 2 và 3 và bảng tên tool mới đo với **provider giả cục bộ** (cùng dạng wire Responses API, model khai báo `gpt-6.1-sol`), không phải model thật. Thứ tự message, vai và hành vi chặn `Stop` do Codex quyết định phía máy khách nên khả năng cao đúng với model thật; nhưng việc model thật có đọc/nghe theo văn bản đó, và lệnh model thật thực sự gọi (ví dụ đọc file bằng `cat` hay `sed -n`, có dùng `apply_patch` hay không) chưa đo. Cần một phiên đăng nhập thật nếu muốn xác nhận.
- `PreToolUse` trả `permissionDecision`/`updatedInput`; `additionalContextLimit` vượt ngưỡng; `PostToolUse` với `updatedMCPToolOutput`.
- `SessionEnd.reason` ngoài `other`; `SessionStart.source` ngoài `startup`.
- Hook cấp dự án khi repo đã được tin cậy; `AGENTS.override.md`; prompt tuỳ chỉnh như lệnh slash.
- Cấp tin cậy qua TUI; `plugin add` có tự cấp tin cậy khi dùng nguồn Git hay marketplace từ xa không (với nguồn local thì không: hook plugin ra `untrusted`); `config/batchWrite` đã thử cho hook người dùng, chưa thử cho hook plugin (hash `<a>/<b>`); hook plugin chưa từng được thấy chạy trong `codex exec`, nên tuyến plugin còn chưa được chứng minh.
- Hành vi của `notify` (không cần nữa vì `Stop` đạt).
- Windows/Linux: chỉ đo trên macOS x64.

# Hợp đồng hook Antigravity CLI (`agy`) 1.5.10 (đã kiểm chứng với model giả cục bộ)

- `agy --version`: 1.5.10, là bản đã đo và đang cài. Các phép đo đầu tiên làm trên 1.5.9 và đã được lặp lại trên 1.5.10 (binary Go một file, `~/.local/bin/agy`, khoảng 230 MB). `bun --version`: 1.3.11. Ngày đo: 2026-11-17, macOS (Darwin 24.6.0).
- **Về phiên bản.** Binary `~/.local/bin/agy` có mtime 2026-11-17 21:35 (233.679.856 byte), nằm trong khoảng thời gian của task, cùng lúc file trạng thái cập nhật bị ghi lại (theo danh sách tên và thời gian trong thư mục thật do người điều phối xem; task không tự quan sát); sau đó `agy --version` in `1.5.10`. Vòng đo thứ ba chạy lại các kịch bản đã commit trên 1.5.10 (trong sandbox, `HOME` tạm, model giả); các dòng bảng dưới đây là kết quả của 1.5.10 và trùng với 1.5.9 trừ chỗ nêu trong danh sách khác biệt, **ngoại trừ những chi tiết gắn nhãn "chỉ 1.5.9" hoặc "chưa lặp lại trên 1.5.10"** (chúng vẫn là kết quả của 1.5.9, và cũng được liệt kê ở "Chưa kiểm được"). Binary không đổi (cùng mtime, cùng kích thước) sau vòng đo 1.5.10.

  **Khác biệt 1.5.9 → 1.5.10** (tất cả quan sát được, không có cái nào đã được xác định là do bản):
  - Không thấy khác biệt ở: danh sách sự kiện hook và việc `SessionEnd`/`UserPromptSubmit` vẫn bị từ chối, tên trường stdin, chèn văn bản, `Stop` ép tiếp, `invocationNum`/`executionNum`, lỗi tool và đường dẫn tương đối, thời gian tối đa của hook, MCP của plugin (không gồm `agy mcp add/list`), rules/skills, cài/cài đè/gỡ, khai báo tool gửi cho model.
  - Khác: `run_command` với `CommandLine:"false"` trong **cả hai** lần chạy 1.5.10 trả về "Tool is running as a background task with task id: …" (trong lần chạy hai prompt, `PostInvocation` của lần gọi đó đến trước `PostToolUse`), trong khi ở 1.5.9 trả "exited with code 1"; `error` vẫn `""` ở cả hai bản. Lệnh `echo` trong kịch bản `tools.json` trả "exited with code 0" ở 1.5.10. Máy đang tải cao lúc đo 1.5.10 (`uptime`: load average 9,44 8,00 7,40). Nguyên nhân của khác biệt chưa xác định.
  - Hiệu đính cách mô tả (cùng hành vi ở cả hai bản; xem dòng 2): văn bản chèn sau một lần gọi tool nằm trong `functionResponse` của tool đó.
  - Tick cuối của phép đo hạn mặc định (`timeout.sh <thư mục> none`) là tick 58 ở 29,2 s (không có tick 59) ở 1.5.10, và tick 59 ở 29,7 s (không có tick 60) ở 1.5.9. Nguyên nhân của chênh lệch một tick chưa xác định.
- Gói cài không có thư mục tài liệu rời. Tài liệu có sẵn **nhúng trong binary** (đọc bằng `strings -a` trên file `agy`, không chạy `agy`): trang "Lifecycle Hooks (`hooks.json`)", "MCP Servers (`mcp_config.json`)", "Plugins", "JSON Configuration Files", "Customization Elements/Roots", skill `migrate-agent-settings`, và toàn bộ changelog. Nguồn bằng chứng, xếp theo độ tin cậy:
  - **[quan sát]** thấy chạy thật trên máy này: `agy -p` (một lượt, và hai lượt qua `--input-format stream-json`), `agy plugin validate/install/list/uninstall`, với `HOME` tạm, model giả cục bộ, repo git tạm chỉ có file giả. Riêng `agy mcp add/list` chỉ quan sát trên 1.5.9, chưa lặp lại trên 1.5.10.
  - **[tài liệu đi kèm]** văn bản nhúng trong binary, chưa thấy chạy.
  - **[chưa xác định]** không đo được.

## Cách đo, và điều gì có thể đã rời máy (đọc trước khi tin các số liệu)

1. **Lệnh `agy` chạy ngoài sandbox, với `HOME` thật.** Tất cả lệnh `agy` ở những phút đầu của task chạy **không có sandbox**, kể cả các lệnh trợ giúp: `agy --version`, `agy --help`, `agy mcp --help`, `agy plugin --help`, `agy changelog --help`, `agy install --help`, `agy mcp add --help`, `agy mcp list --help`, `agy plugin validate --help`, và hai lệnh mà `--help` bị hiểu là **đối số**: `agy plugin install --help` (báo "install target must be a directory: --help") và `agy plugin import --help` (đầu ra không đọc lại, nên không biết nó có hành xử như một lệnh import hay không). Quy tắc cũ cho phép các lệnh này; quy tắc mới (không `agy` nào ngoài sandbox, kể cả `--help`/`--version`) cho thấy điều đó là sai.
2. **Hệ quả (nguồn: danh sách tên, kích thước và thời gian trong thư mục thật do người điều phối xem; task không tự quan sát điều này và không đọc các log).** Mỗi lần gọi `agy` ghi một file `log/cli-<thời điểm>.log` (khoảng 15 KB) vào thư mục cấu hình thật `~/.gemini/antigravity-cli/`, và `updater/update_status.json` cùng `last_check.timestamp` ở đó bị ghi lại trong khoảng thời gian của task. Nên các lệnh ngoài sandbox ở mục 1 **đã sửa thư mục cấu hình thật**. **Trong lần đo đầu, telemetry và một lần kiểm tra cập nhật rất có thể đã rời máy:** các lệnh `agy` không có sandbox (trợ giúp, version, và hai lệnh coi `--help` là đối số) chạy với `HOME` thật và có mạng; các lần chạy 1.5.10 trong sandbox (mục 8) cho thấy **mỗi lần gọi `agy` đều cố gửi telemetry tới một máy chủ của nhà cung cấp và một tiến trình cập nhật nền được khởi chạy**; việc CLI lên 1.5.10 lúc 21:35 phù hợp với điều đó. Telemetry chứa gì thì không biết. Không có prompt, dữ liệu dự án hay thông tin đăng nhập nào được đưa cho các lệnh đó (chúng không chạy lượt nào), nhưng điều này không được đo, chỉ suy ra.
3. **Thay đổi không quy được cho task này.** Cả ngày hôm đó (từ 13:49, trước khi task bắt đầu, ở những thời điểm không đều) còn có những lần gọi `agy` khác trên máy (một phiên có MCP server của chủ máy nạp, ví dụ). Vì thế thay đổi ở `~/.gemini/antigravity-cli` (log, `cli.log`, `crashes`, `cache`, `conversation_summaries.db`, `mcp/*`, `updater/*`) **không phân biệt được của ai**; nguyên nhân của các thay đổi đó là chưa xác định. Một việc kiểm tra có đọc nội dung của hai file thật (`grep -c` chuỗi đánh dấu của probe trên `cli.log` và `history.jsonl`, chỉ in số đếm, kết quả 0) cũng đã được chạy: đó là đọc ngoài ý định của quy tắc, và không được lặp lại.
4. **Với hai lệnh coi `--help` là đối số:** thư mục `~/.gemini/config` không có plugin mới sau đó (mtime thư mục `config` giữ nguyên trong cả task; `config/plugins` chỉ có các plugin có từ trước, không có tên nào thuộc probe và không có mục tên `--help`; `import_manifest.json` có mtime 13/11, trước task). Cách kiểm chỉ xem tên và mtime, không đọc nội dung. Đó là bằng chứng gián tiếp, không loại trừ hẳn một tác dụng phụ khác.
5. **Mọi lệnh `agy` còn lại chạy trong `sandbox-exec`** với `scripts/hook-probe/antigravity/probe-env.sb` (qua `sbx.sh`, `HOME`/`TMPDIR`/`XDG_CONFIG_HOME` là thư mục tạm): chặn kết nối ra ngoài trừ loopback và unix socket, và chặn đọc/ghi các thư mục thật của chủ máy (`~/.gemini`, `~/.antigravity`, `~/.codex`, `~/.agents`, `~/.ctxhub`, `~/.config/ctxhub`, `~/Library/Keychains`; đường dẫn truyền bằng tham số). `check-sandbox.ts` trong profile: địa chỉ TEST-NET `192.0.2.1` bị chặn sau vài chục ms (`FailedToOpenSocket`), loopback trả 200, sáu thư mục thật cho `EPERM`.
6. **Tra cứu tên miền: chưa chứng minh.** Phiên bản profile dùng cho **mọi lần chạy `agy` trong sandbox của lần đo đầu** chỉ chặn `mach-lookup` của `com.apple.dnssd.service` và `com.apple.networkd`, nhưng vẫn cho mọi unix socket, nên mDNSResponder vẫn có thể tới được qua socket `/var/run/mDNSResponder`; phép thử tên `.invalid` cũng yếu (tên đó không bao giờ phân giải được). Vòng sửa đã thêm lệnh chặn socket đó (cả đọc/ghi file socket) vào profile, và `check-dns.ts` (dùng bộ phân giải của Bun, **không phải của `agy`**, một binary khác có thể phân giải tên theo cách khác) chạy trong profile mới: `localhost` phân giải được, `example.com` và `dns.google` thất bại sau vài ms (`ENOTFOUND`). Không có chứng nghiệm đối chứng (một lần tra cứu thật ngoài sandbox cũng là một truy vấn ra ngoài nên không làm), cho nên đây là dấu hiệu mạnh chứ chưa phải chứng minh. Các lần chạy lượt `agy` của vòng đầu có thể đã tra cứu tên miền (không có nội dung prompt nào nằm trong tên miền); các lần chạy của vòng sửa dùng profile mới.
7. **Tóm lại về sandbox:** các lần chạy trong sandbox **có cố** gửi telemetry và khởi chạy cập nhật (mục 8), và những cố gắng đó đều thất bại ở bước tra cứu tên miền; không có bằng chứng nào cho thấy dữ liệu rời máy trong các lần chạy đó, nhưng "chặn tra cứu tên miền" chưa được chứng minh. Những lệnh ở mục 1 không nằm trong sandbox, và với chúng thì telemetry và kiểm tra cập nhật rất có thể đã đi ra ngoài (mục 2).
8. **Dấu hiệu cập nhật/mạng trong các lần chạy 1.5.10 trong sandbox** (từ log mà `agy` tự ghi vào thư mục `HOME` tạm, không phải từ thư mục thật; stdout/stderr của các lệnh không in gì về cập nhật hay mạng): (a) `agy` có **cố** gọi mạng: log có 33 dòng `Post "https://play.googleapis.com/log": dial tcp: lookup play.googleapis.com: no such host` (telemetry) và 10 dòng `Failed to shutdown telemetry client` cùng lỗi đó; (b) lần gọi **đầu tiên** trong `HOME` tạm mới ghi `auto_updater.go: Spawned background update process with PID …`; `updater/update_status.json` sau đó là `{"success":false,"message":"Update failed, please install from website"}`; các lần gọi sau ghi `Last check was less than 15 minutes ago, skipping update (fast path)`; (c) binary cài đặt không đổi. Lỗi `no such host` của chính `agy` phù hợp với việc tra cứu tên miền bị chặn trong sandbox, nhưng vẫn không phải chứng minh. Vì vậy các lệnh `agy` chạy ngoài sandbox ở mục 1 (HOME thật, có mạng) rất có thể đã gửi telemetry và khởi chạy kiểm tra cập nhật mà không bị chặn; nội dung telemetry thì không biết. Các lần chạy 1.5.9 trong sandbox của vòng đầu có lẽ cũng đã cố làm vậy và thất bại (log tạm đã bị xoá, không kiểm).
9. **Model giả.** Model là một server giả (`fake-gemini.ts`, nghe `127.0.0.1`, nói Gemini API `:streamGenerateContent`, ghi mỗi request vào file). Đường nối model giả có trong tài liệu đi kèm (changelog nhúng trong binary, nguyên văn, mục `## 1.1.13`):
   > - Added support for `GEMINI_API_KEY`, so the CLI can run against the Gemini API directly without signing in. Set `modelProvider: "gemini"` in `settings.json`, export `GEMINI_API_KEY`, and point `GOOGLE_GEMINI_BASE_URL` at a custom endpoint if you need one. The banner and `/help` show `Gemini API key` as the credential, and `/logout` explains that it comes from the environment rather than appearing to end a session.
   >
   > - Fixed the direct Gemini API route parking on the sign-in screen instead of booting straight into the main UI, and fixed model requests failing against a custom endpoint set through `GOOGLE_GEMINI_BASE_URL` by dropping a session field such an endpoint is not guaranteed to support.

   Cờ `--settings` (đặt `modelProvider` chỉ cho phiên, không lưu) có trong `agy --help`: "Settings for this session only, never saved: a JSON object of settings.json keys, inline or as a file path". Khoá API là giá trị giả, không đăng nhập, không có thông tin đăng nhập nào được sao chép. Cô lập cấu hình: `agy mcp add` ghi `<HOME tạm>/.gemini/config/mcp_config.json`, tức `HOME` được tôn trọng; profile chặn thêm.
10. Mọi phép đo hành vi mô hình dưới đây là với **model giả**: thứ tự message, vị trí văn bản chèn và hành vi `Stop` do `agy` quyết định phía máy khách nên khả năng cao đúng với model thật; model thật có chọn công cụ và đối số như kịch bản hay không thì chưa đo.

| mục | kết quả | bằng chứng | hệ quả cho Task 28 |
|---|---|---|---|
| 1. Hook đầu phiên / mỗi prompt / sau tool đọc-sửa file / dừng lượt / kết thúc phiên; cấu hình ở đâu; định dạng stdin | **đạt một phần**: có đầu phiên, sau tool, dừng lượt; **không có** hook "mỗi prompt" riêng và **không có** hook kết thúc phiên | [quan sát] Sáu sự kiện: `SessionStart`, `PreInvocation`, `PostInvocation`, `PreToolUse`, `PostToolUse`, `Stop`, cả sáu thấy chạy trong `agy -p`. `agy plugin validate` với hook `SessionEnd`: `unknown event "SessionEnd" is ignored (events: SessionStart, PreInvocation, PostInvocation, Stop, PreToolUse, PostToolUse)`; `agy plugin install` bản plugin Claude của repo: `SessionEnd hooks skipped: there is no SessionEnd event` và `UserPromptSubmit hooks skipped: there is no UserPromptSubmit event`; probe `SessionEnd` không bao giờ chạy. `SessionStart` chạy **một lần cho mỗi hội thoại mới**, không chạy khi `--continue`. (`--continue` không nằm trong các kịch bản đã commit nên **chưa lặp lại trên 1.5.10**: giữ kết quả 1.5.9.) Hook "mỗi prompt": `PreInvocation` chạy trước **mỗi lần gọi model**. Một phiên `stream-json` hai prompt, prompt đầu có 5 lần gọi tool + một lượt `Stop` bị ép tiếp: `invocationNum` = 0,1,2,3,4,5 trong vòng lặp tool, **6 ở lần gọi sau khi `Stop` ép tiếp (không về 0)**, rồi **0** ở prompt thứ hai (`lastUserInput` đổi thành prompt mới). Nên "lần `PreInvocation` đầu của một message người dùng" = `invocationNum == 0`. `Stop` chạy khi kết thúc mỗi lượt (xem dòng 3), không phải cuối phiên. Cấu hình đọc từ ba nơi [quan sát, cả hai bản; trên 1.5.10 qua `scenarios/timeout.sh`: hook toàn cục chạy (tick `Slow` được ghi) và hook dự án chạy (có `ProjStart-1.json`); `cwd` của tiến trình hook ở hai nơi này chỉ đo trên 1.5.9]: `hooks.json` ở gốc plugin đã cài, `<HOME>/.gemini/config/hooks.json` (toàn cục), `<repo>/.agents/hooks.json` (dự án); tên hook ở khoá cấp cao nhất, mỗi hook có mảng theo sự kiện (xem "Cấu hình mẫu"). `SessionStart`, `PreInvocation`, `PostInvocation`, `Stop`: danh sách phẳng; `PreToolUse`, `PostToolUse`: nhóm `{matcher, hooks:[…]}` (khớp tài liệu đi kèm). | `eventOf` ánh xạ: `SessionStart`→`session_start`; `PreInvocation` với `invocationNum==0`→`prompt` (bỏ qua các lần khác); `PostToolUse`→`tool`; `Stop`→`stop`. **Không có `session_end`** (xem "Không có hook kết thúc phiên: chi phí các lựa chọn"). `SessionStart` không chạy khi tiếp tục hội thoại: nếu chưa phát khối trạng thái cho `conversationId` đó thì phát ở `PreInvocation` đầu tiên. |
| 2. Hook nào đưa văn bản vào ngữ cảnh model, định dạng stdout | **đạt** cho `SessionStart`, `PreInvocation`, `PostInvocation`, `Stop`; **không** cho `PreToolUse`, `PostToolUse` | [quan sát, model giả] Stdout `{"injectSteps":[{"systemMessage":{"systemMessage":"PROBE-…-7391"}}]}`. Trong body request `POST /v1beta/models/<model>:streamGenerateContent?alt=sse` (mảng `contents`), mỗi lần chèn là một message vai **`user`**, bọc: `The following is a <SYSTEM_MESSAGE> not actually sent by the user. It is provided by the system as important information to pay attention to.\n\n<SYSTEM_MESSAGE>\nThe following system message was injected by a <Sự kiện> hook:\nPROBE-<SỰ KIỆN>-7391\n</SYSTEM_MESSAGE>`. Vị trí: `SessionStart` ở 1 (ngay sau message người dùng ở 0, `<USER_REQUEST>…`), `PreInvocation` ở 2; cả hai còn nguyên ở các request sau (bền trong lịch sử hội thoại). **`PreInvocation` chèn được ở mọi lần gọi, không chỉ lần đầu:** probe chèn `…-N<n>` ở cả 8 lần gọi của phiên hai prompt, và request thứ k chứa đủ k marker (xếp xen kẽ với `functionCall`/`functionResponse`), tức cộng dồn. `PostInvocation` (chạy sau mỗi lần gọi model, kể cả lần gọi tool): văn bản hiện ở request kế tiếp, **nối vào nội dung `functionResponse` của tool vừa chạy** (message vai `model` ở vị trí 4 trong `contents`), không phải message `user` riêng; văn bản `PreInvocation` chèn sau một lần gọi tool cũng nằm trong `functionResponse` đó (cả hai bản). `Stop` trả `continue` + `reason`: xem dòng 3. `PostToolUse` in `injectSteps` (dù tài liệu nói chỉ nhận `{}`) và `PreToolUse` in `{"decision":"allow","reason":"PROBE-…"}`: **không** văn bản nào trong số đó xuất hiện ở bất kỳ request nào. [tài liệu đi kèm] `injectSteps` còn nhận `{"userMessage":"…"}`, `{"errorMessage":{"userMessage":"…"}}`; `metadata.user_markdown` hiển thị cho người dùng mà model không đọc; `terminationBehavior` `"terminate"`/`"force_continue"` (chưa thử). | Khác Claude Code/Codex: không có `additionalContext` mà là `injectSteps[].systemMessage.systemMessage`. `AgentAdapter.context(event, text)` cho `session_start`/`prompt` trả `{injectSteps:[{systemMessage:{systemMessage:text}}]}`. **Gợi ý theo file đọc (PostToolUse) không đưa được vào ngữ cảnh bằng đường trực tiếp**; đường vòng chưa thử: `PostToolUse` ghi vào sổ, `PostInvocation` hoặc `PreInvocation` kế tiếp đọc sổ và chèn (stdin của `PostInvocation` không có thông tin tool). Giữ khối ngắn: văn bản bền và cộng dồn nên mỗi prompt chèn thêm là tăng ngữ cảnh. |
| 3. Hook dừng lượt có giữ agent làm tiếp được không | **đạt** | [quan sát, model giả] Lần 1 hook `Stop` in `{"decision":"continue","reason":"PROBE-STOP-7391"}`: `agy` gửi request tiếp tới model; request chứa lịch sử cộng một message vai `user` ở cuối `The following is a <SYSTEM_MESSAGE> …\nStop hook blocked termination: PROBE-STOP-7391\n</SYSTEM_MESSAGE>`. Lần 2 hook in `{}` và phiên kết thúc. **Trường để phân biệt stop thứ nhất với stop sau lần ép tiếp (giá trị quan sát):** stop thứ nhất `executionNum: 0`, `continuationActive: false`, `terminationReason: "NO_TOOL_CALL"`, `fullyIdle: true`, `error: ""`; stop thứ hai (sau lần ép tiếp) `executionNum: 1`, `continuationActive: false` (cả hai lần đều `false`, trái với tài liệu nói `true` sau khi một hook `Stop` giữ agent làm tiếp), `terminationReason` và `fullyIdle` như trên. Ở message người dùng kế tiếp `executionNum` về 0. **Không có** trường `stop_hook_active` (cờ mà script stop của plugin Claude đọc). [tài liệu đi kèm] mọi giá trị khác `"continue"` cho phép dừng; `terminationReason` ∈ `NO_TOOL_CALL`, `MAX_INVOCATIONS`, `MAX_FORCED_INVOCATIONS`, `MAX_TOKEN_BUDGET_EXCEEDED`, `ERROR`, `USER_CANCELED`, `TERMINAL_STEP_TYPE`, `TERMINAL_CUSTOM_HOOK`, `INJECTED_RESPONSE` (chỉ `NO_TOOL_CALL` đã thấy). | Hook `Stop` nhắc agent viết ghi chú: in `{"decision":"continue","reason":"<nhắc>"}` ở lần đầu của lượt. Điều kiện "đã nhắc rồi" tương đương `stop_hook_active` là `executionNum > 0` (giá trị đã quan sát), không phải `continuationActive`. Điều này mới dựa trên **một** lần ép tiếp trong **một** kịch bản; nhiều lần ép tiếp liên tiếp và các nguyên nhân tiếp tục khác chưa thử. Một sổ theo `conversationId` cũng được. `terminationReason != "NO_TOOL_CALL"` chưa quan sát nên chưa biết nên làm gì với chúng. |
| 4. Thời gian tối đa mỗi hook | **đạt** | [quan sát] Hook `PreInvocation` ghi một tick mỗi 500 ms (`scenarios/timeout.sh`: `timeout.sh <thư mục> 2` và `timeout.sh <thư mục> none`, `PROBE_SLOW_TICKS=80`, in tick cuối). Với `"timeout": 2`: tick cuối ở 1,5 s (không có tick 2,0 s). Không đặt `timeout`: tick cuối là tick 59 ở 29,7 s, không có tick 60 (30,0 s) ở 1.5.9 (ở 1.5.10: tick 58 ở 29,2 s, không có tick 59): **mặc định 30 s**. Hết hạn thì tiến trình bị giết nhưng `agy` **không** huỷ lượt (hook `PreInvocation` thứ hai vẫn chạy sau đó; chỉ quan sát trên 1.5.9, chưa lặp lại trên 1.5.10). [tài liệu đi kèm] `timeout` là số nguyên giây, mặc định 30; hook chạy đồng bộ, chặn vòng lặp của agent; hook plugin import từ Claude mặc định 60 s (changelog); plugin Claude của repo giữ `timeout` 5 và 30 khi cài (quan sát: `hooks.json` sinh ra có `"timeout": 5` và `30`). Không có sự kiện `SessionEnd` nên không có giới hạn 1 s như Claude Code/Codex. | Giữ `timeout` tường minh 5 s cho `SessionStart`/`PreInvocation`/`PostToolUse` và 30 s cho `Stop`, như bản Claude Code. Mỗi hook chặn vòng lặp: hook `PreInvocation` chạy **mỗi lần gọi model** nên phải thoát sớm khi `invocationNum != 0`. |
| 5. Khai báo MCP server stdio | **đạt** | [quan sát trên 1.5.9, **chưa lặp lại trên 1.5.10**] `agy mcp add --env PROBE_OUT=<dir> hubprobe -- bun <script>` ghi `<HOME>/.gemini/config/mcp_config.json`: `{"mcpServers":{"hubprobe":{"command":"…/bun","args":["<script>"],"disabled":false,"env":{"PROBE_OUT":"<dir>"}}}}`; `agy mcp list` đọc lại (`NAME TYPE STATUS COMMAND/URL`). Plugin có `mcp_config.json` cùng dạng ở gốc plugin; server của plugin được đăng ký với tên `<plugin>_<server>` (`probe-plugin_plugin-echo`), và server giả ghi nhận `initialize` (`clientInfo.name:"antigravity-client"`, `protocolVersion:"2025-11-25"`), `notifications/initialized`, `tools/list`, một gọi `server/discover` trước `initialize` (server trả `method not found` mà không sao), rồi `tools/call`. Thư mục làm việc của server plugin = thư mục plugin đã cài. Phía model [quan sát, model giả]: tool MCP không xuất hiện thành tool riêng mà qua tool chung **`call_mcp_tool`** với `{ServerName:"probe-plugin_plugin-echo", ToolName:"probe_echo", Arguments:{"text":"hi"}}`; tên server và tên tool được liệt kê trong system prompt (khối `<mcp_servers>`, tool ở mục `Lazy`). Cuộc gọi chạy được (`tools/call` tới server), và `PreToolUse`/`PostToolUse` bắn với `toolCall.name:"call_mcp_tool"` và `toolCall.args` như trên. [tài liệu đi kèm] cũng có transport HTTP (`url`, hoặc `serverUrl`); SSE kiểu cũ không hỗ trợ. | Cầu nối `plugin/bin/mcp-bridge.ts` khai báo được y như Claude Code (`command`/`args`), không cần biến môi trường (cầu nối đọc cấu hình từ thư mục cấu hình của hub). Tên tool hub mà model thấy là `ToolName` bên trong `call_mcp_tool`, không phải tên toàn cục; mô tả tool và `instructions` theo vai phải nằm ở nơi model thấy được (rules/skill của plugin). Hook `PreToolUse`/`PostToolUse` cho MCP có tên `call_mcp_tool`, cần ánh xạ nếu muốn nhận ra tool của hub. |
| 6. File hướng dẫn, skill, prompt | **đạt** cho `AGENTS.md`/`GEMINI.md` và skill; rules lẻ chưa chứng minh; prompt tuỳ chỉnh chưa thử | [quan sát] Nội dung vào **system prompt** (`systemInstruction`), trong khối `<user_rules>`: `<HOME>/.gemini/GEMINI.md` (nhãn `<RULE[user_global]>`), `<repo>/AGENTS.md` và `<repo>/GEMINI.md` (nhãn bằng đường dẫn tuyệt đối), và `rules/AGENTS.md` trong plugin đã cài. Skill: `skills/<tên>/SKILL.md` (frontmatter `name`, `description`) ở `<HOME>/.gemini/config/skills/`, `<repo>/.agents/skills/` và `skills/` của plugin: system prompt liệt kê `- <tên> (<đường dẫn SKILL.md>): <description>`, **thân** skill không có trong prompt (tải theo nhu cầu). File lẻ `<HOME>/.gemini/config/rules/g-rule.md` và `<repo>/.agents/rules/p-rule.md` (không frontmatter) **không** vào prompt. [tài liệu đi kèm] gốc tuỳ biến toàn cục là `~/.gemini/config/`, dự án là `.agents/` (cũng `.agent/`, `_agents/`, `_agent/`); lệnh/workflow `commands/`, `workflows/` của plugin không nạp. | Hướng dẫn cho agent: đặt trong plugin `rules/AGENTS.md` (khuyến nghị trong tài liệu đi kèm) và/hoặc `skills/<tên>/SKILL.md`; không cần sửa `AGENTS.md` của dự án. Bốn skill hiện có (`ask`, `index`, `note`, `remember`) cài được nguyên vẹn (quan sát khi cài bản plugin Claude: "4 installed"). |
| 7. `session_id` và thư mục làm việc trong dữ liệu hook | **đạt** | [quan sát] Stdin thật của cả sáu sự kiện có `conversationId` (UUID, cùng giá trị trong cả phiên; trong biến môi trường `ANTIGRAVITY_CONVERSATION_ID` của tiến trình hook plugin thì chỉ đo trên 1.5.9) và `cwd` (đường dẫn đã giải symlink: `/private/tmp/…` khi truyền `/tmp/…`); còn có `workspacePaths[]`, `transcriptPath`, `artifactDirectoryPath`, `modelName`, `lastUserInput`, `hookEventName`. `cwd` trong stdin là thư mục làm việc của **agent**; thư mục làm việc của **tiến trình hook** là thư mục chứa `hooks.json` (thư mục plugin: cả hai bản; `<repo>/.agents`: chỉ 1.5.9). Hook plugin còn có biến môi trường `PLUGIN_ROOT` (cả hai bản) và `PLUGIN_DATA` (chỉ thấy ở hook trên 1.5.9; trên 1.5.10 chỉ thấy ở tiến trình MCP). Không có trường `prompt`: câu người dùng là `lastUserInput`, **nguyên văn** (`say hello`, `edit some files`, `first prompt`; không bọc), có ở mọi sự kiện kể cả `SessionStart`; prompt nhiều dòng, có `/lệnh` hay `@file` chưa thử. | `sessionId` = `conversationId`, `cwd` = `cwd` (chuẩn hoá bằng `realpath` khi so với đường dẫn người dùng nhập, như Codex), `prompt` = `lastUserInput` ở `PreInvocation`. `workspacePaths[0]` là phương án dự phòng cho `cwd`. |
| 8. Cài gói cho Antigravity không sửa tay cấu hình của người dùng | **đạt** (với plugin cục bộ; marketplace không thử) | [quan sát, trong thư mục cấu hình tạm] `agy plugin install <thư mục plugin>` chép vào `<HOME>/.gemini/config/plugins/<tên>/`, ghi `import_manifest.json` (chỉ thấy trên 1.5.9), và in `skills: 1 installed`, `rules: 1`, `mcpServers: 1`, `hooks: 1`; `agy plugin list` thấy `(enabled, 0.0.1)`; ở lần chạy `agy -p` sau đó hook, MCP, rule, skill của plugin đều hoạt động **không có bước cấp tin cậy/xác nhận nào** (trong chế độ `-p`; TUI chưa chạy). **Cài đè** một plugin đã cài: lần cài thứ hai (cùng nguồn) và thứ ba (nguồn có thêm file, `version` tăng lên 0.0.2) đều in `(replaced existing installation)`, mã thoát 0, `plugin list` hiện 0.0.2 và thư mục đã cài có file mới; file bị xoá khỏi nguồn rồi cài lại, và việc giữ nguyên hay mất trạng thái bật/tắt khi cài lại: chưa thử. **Gỡ:** `agy plugin uninstall <tên>` in `Uninstalled plugin "<tên>"`, mã thoát 0, `plugin list` và thư mục `plugins/` không còn plugin đó. Plugin native cần `plugin.json` ở gốc và **`hooks.json` ở gốc plugin** (`hooks/hooks.json` không được đọc). `agy plugin validate <thư mục> [--strict]` kiểm trước. Cài bản **plugin Claude Code** của repo (`.claude-plugin/plugin.json`, bản sao trong thư mục tạm) cũng chạy: chuyển `hooks/hooks.json` thành `hooks.json` ở gốc với `PostToolUse` (matcher `Read|Edit|Write|NotebookEdit` → `view_file|read_file|replace_file_content|edit_file|write_to_file|write_file|notebook_edit`), `SessionStart`, `Stop`; bỏ `UserPromptSubmit` và `SessionEnd`; đổi `${CLAUDE_PLUGIN_ROOT}/hooks/hook.ts` thành `./hooks/hook.ts`; `.mcp.json` thành `mcp_config.json` với đường dẫn tuyệt đối tới bản đã cài. Lệnh vẫn là `hook.ts --agent claude-code`. | Tuyến cài cho Task 28: **thêm plugin native** (một thư mục có `plugin.json`, `hooks.json`, `mcp_config.json`, `rules/AGENTS.md`, `skills/`) rồi `agy plugin validate --strict` và `agy plugin install <thư mục>`; nâng cấp bằng cài đè, gỡ bằng `agy plugin uninstall <tên>`; không dựa vào bộ chuyển đổi Claude vì nó làm rơi `UserPromptSubmit`/`SessionEnd` và để nguyên `--agent claude-code`. |

## Hình dạng stdin của Antigravity (chỉ tên trường, giá trị giả)

Mọi sự kiện, khoá camelCase, thêm các trường chung. Hai mẫu thật đã làm sạch dưới đây (đường dẫn, UUID thay bằng giá trị giả; còn lại nguyên văn) lấy từ 1.5.9; tên trường của từng sự kiện đã được kiểm lại trên 1.5.10 và không khác:

`PostToolUse` sau một lần `edit_file` thành công:

```json
{"artifactDirectoryPath":"/tmp/probe/home/.gemini/antigravity-cli/brain/00000000-0000-0000-0000-000000000000","conversationId":"00000000-0000-0000-0000-000000000000","cwd":"/tmp/probe/repo","error":"","hookEventName":"PostToolUse","lastUserInput":"edit some files","modelName":"gemini-3.1-pro-low","stepIdx":7,"toolCall":{"args":{"Path":"/tmp/probe/repo/a.txt","Replacement":"alpha2","Target":"alpha"},"id":"00000000-0000-0000-0000-000000000000","name":"edit_file"},"transcriptPath":"/tmp/probe/home/.gemini/antigravity-cli/brain/00000000-0000-0000-0000-000000000000/.system_generated/logs/transcript_full.jsonl","workspacePaths":["/tmp/probe/repo"]}
```

`Stop`, lần thứ nhất (sau khi hook trả `continue`, lần thứ hai y hệt nhưng `executionNum` là 1):

```json
{"artifactDirectoryPath":"/tmp/probe/home/.gemini/antigravity-cli/brain/00000000-0000-0000-0000-000000000000","continuationActive":false,"conversationId":"00000000-0000-0000-0000-000000000000","cwd":"/tmp/probe/repo","error":"","executionNum":0,"fullyIdle":true,"hookEventName":"Stop","lastUserInput":"edit some files","modelName":"gemini-3.1-pro-low","terminationReason":"NO_TOOL_CALL","transcriptPath":"/tmp/probe/home/.gemini/antigravity-cli/brain/00000000-0000-0000-0000-000000000000/.system_generated/logs/transcript_full.jsonl","workspacePaths":["/tmp/probe/repo"]}
```

Riêng từng sự kiện (cộng các trường chung `conversationId`, `workspacePaths`, `transcriptPath`, `artifactDirectoryPath`, `modelName`, `lastUserInput`, `hookEventName`, `cwd`):

- `SessionStart`: không thêm trường nào.
- `PreInvocation`, `PostInvocation`: `invocationNum` (0 ở lần gọi đầu của một message người dùng, tăng ở mỗi lần gọi tiếp kể cả sau lần ép tiếp của `Stop`), `initialNumSteps`.
- `PreToolUse`: `toolCall: { id, name, args }`, `stepIdx`. Không có trường `error`.
- `PostToolUse`: như `PreToolUse` cộng `error`.
- `Stop`: `executionNum`, `terminationReason`, `error`, `fullyIdle`, `continuationActive`.

**Tool lỗi.** [quan sát] `PostToolUse` vẫn chạy khi tool chạy rồi lỗi, và `error` khác rỗng: `read_file` file không tồn tại: `"file does not exist"`; `edit_file` với `Target` không có trong file: `"target content not found in the file; the Target must exactly match existing file text, including whitespace"`. Nên một lần sửa lỗi phân biệt được với `error !== ""` (để không ghi vào nhật ký). `run_command` thoát mã 1 (`false`) thì `error` vẫn là `""` (mã thoát khác 0 không phải lỗi của tool). **Đường dẫn tương đối:** `read_file` với `Path:"a.txt"` và `edit_file` với `Path:"src/b.txt"` bị `agy` từ chối (`... must be an absolute path: path is not absolute`) trước khi chạy: `PreToolUse` có chạy (`args` đúng như model gửi), `PostToolUse` **không** chạy, file không đổi. Vậy mọi `PostToolUse` của tool file đã thấy đều có `Path` tuyệt đối.

Tên tool và đối số trong `toolCall` (bề mặt tool mà `agy` tự khai báo trong request gửi tới model giả `gemini-3.1-pro-preview` do `agy` chọn; **các khai báo tool có thể khác theo model** như mục Codex đã thấy, nên đây là bề mặt của một model chứ chưa phải của mọi model):

| việc | `toolCall.name` | `toolCall.args` (đã thấy trong stdin hook) |
|---|---|---|
| đọc file | `read_file` | `{"Path":"/tmp/repo/a.txt"}` (khai báo còn `StartLine`, `EndLine`, `ByteOffset`, chưa dùng) |
| sửa file | `edit_file` | `{"Path":"/tmp/repo/a.txt","Target":"alpha","Replacement":"alpha2"}` |
| ghi/tạo file | `write_file` | `{"Path":"/tmp/repo/src/new.txt","Content":"gamma\n"}` (khai báo còn `Append`, `Overwrite`) |
| chạy lệnh | `run_command` | `{"CommandLine":"echo x","toolSummary":"…","WaitMsBeforeAsync":500}` |
| tool MCP | `call_mcp_tool` | `{"ServerName":"<plugin>_<server>","ToolName":"probe_echo","Arguments":{"text":"hi"}}` |

Cả năm tên trong bảng (`read_file`, `edit_file`, `write_file`, `run_command`, `call_mcp_tool`) đã thấy trong stdin hook (`PreToolUse`/`PostToolUse`); riêng ba tool file có khoá đường dẫn `Path`. Mỗi lời gọi trong ba tool đó chỉ có **một** `Path`, nên với bề mặt này `AgentAdapter.tool()` trả được một `{kind, path}`; với model khác (có thể có tool sửa nhiều chỗ hoặc nhiều file, như `multi_replace_file_content` và `view_file`, `replace_file_content`, `write_to_file`, `notebook_edit` xuất hiện trong tài liệu đi kèm và bộ chuyển đổi nhưng **chưa từng thấy** trong bề mặt này) kết luận "một đường dẫn" là **chưa xác định**. Đừng thêm tên chưa quan sát vào adapter; nếu thêm, ghi rõ là chưa có mẫu stdin và tên khoá đường dẫn.

Stdout:

```json
// SessionStart / PreInvocation / PostInvocation
{ "injectSteps": [ { "systemMessage": { "systemMessage": "PROBE-TEXT" } } ] }
// Stop (giữ agent làm tiếp); mọi giá trị decision khác, hoặc {}, cho phép dừng
{ "decision": "continue", "reason": "PROBE-TEXT" }
// PreToolUse (tài liệu đi kèm; reason không tới model theo quan sát)
{ "decision": "allow" }
// PostToolUse
{}
```

## Cấu hình mẫu

**Dạng đã chạy đúng như viết** (`make-fixture.ts` dựng `sample/`; `agy plugin validate --strict` đạt, `agy plugin install`, rồi `agy -p` với tool `read_file`, `edit_file`, `write_file`, `run_command`; trong sandbox, thư mục cấu hình tạm). Kết quả quan sát: lệnh tương đối `bun ./hooks/hook.ts --agent antigravity` được phân giải **trong thư mục plugin đã cài** (`cwd` của tiến trình hook = thư mục đó, `argv` nhận `--agent antigravity`); `bun` trần tìm thấy trên `PATH` trong shell của hook (`PATH` được thừa hưởng từ shell chạy `agy`, nên với `agy` mở từ môi trường khác, ví dụ ứng dụng GUI, chưa biết); matcher `read_file|edit_file|write_file` khớp đúng ba lần gọi và không khớp `run_command`; `timeout` 5 và 30 được nhận; biến môi trường `PLUGIN_ROOT` có. Hook của mẫu chỉ ghi lại cách nó được gọi và in `{}`, chưa phải hook thật của hub.

```text
<plugin>/plugin.json          # {"name":"…","version":"…","description":"…"}
<plugin>/hooks.json           # ở gốc plugin, không phải hooks/hooks.json
<plugin>/hooks/hook.ts, stop.ts
<plugin>/mcp_config.json
<plugin>/rules/AGENTS.md
<plugin>/skills/<tên>/SKILL.md
```

```json
{
  "sample-hooks": {
    "SessionStart": [ { "type": "command", "command": "bun ./hooks/hook.ts --agent antigravity", "timeout": 5 } ],
    "PreInvocation": [ { "type": "command", "command": "bun ./hooks/hook.ts --agent antigravity", "timeout": 5 } ],
    "PostToolUse": [ { "matcher": "read_file|edit_file|write_file", "hooks": [ { "type": "command", "command": "bun ./hooks/hook.ts --agent antigravity", "timeout": 5 } ] } ],
    "Stop": [ { "type": "command", "command": "bun ./hooks/stop.ts", "timeout": 30 } ]
  }
}
```

Dạng khác cũng đã chạy (probe): lệnh bằng đường dẫn tuyệt đối tới `bun` và tới script, matcher `*`, không `timeout`. Đặt `"hooks"` làm khoá cấp cao nhất kiểu Claude Code là sai (được nạp như một hook tên `hooks`, theo tài liệu đi kèm và cảnh báo của `agy plugin validate`).

`mcp_config.json` (gốc plugin hoặc `<HOME>/.gemini/config/mcp_config.json`):

```json
{ "mcpServers": { "context-hub": { "command": "bun", "args": ["./bin/mcp-bridge.ts"], "env": {} } } }
```

(đường dẫn tương đối trong `args`: **chưa thử**; bộ chuyển đổi Claude ghi đường dẫn tuyệt đối tới bản đã cài, đó là dạng đã được thấy chạy. `command: "bun"` trần cũng chưa thử riêng cho MCP, dù bộ chuyển đổi ghi đúng như vậy và `agy mcp list` hiện nó.)

Lệnh cài, đã chạy trong thư mục cấu hình tạm: `agy plugin validate <thư mục> --strict`, `agy plugin install <thư mục>`, `agy plugin list`, `agy plugin uninstall <tên>`.

## Antigravity có / Antigravity không có (so với plugin Claude Code)

Mức bằng chứng: "[giả]" = thấy trong request gửi cho model giả cục bộ, chưa thấy với model thật.

Antigravity có:
- Khối trạng thái đầu phiên: `SessionStart` + `injectSteps` (message vai `user` bọc `<SYSTEM_MESSAGE>`, bền trong hội thoại) [giả]. Chỉ ở hội thoại **mới**.
- Recall theo prompt: `PreInvocation` (lần có `invocationNum == 0`) + `lastUserInput` + `injectSteps` [giả].
- Nhật ký sửa file: `PostToolUse` với `edit_file`/`write_file`, đường dẫn `toolCall.args.Path`, lọc lỗi bằng `error !== ""` [quan sát].
- Nhắc viết ghi chú khi dừng lượt: `Stop` `decision:"continue"` + `reason` [giả].
- Công cụ MCP của hub: khai báo stdio `mcpServers`, gọi qua `call_mcp_tool` [quan sát/giả].
- Hướng dẫn và skill: `rules/AGENTS.md`, `skills/<tên>/SKILL.md` trong plugin [quan sát].
- Cài, cài đè, gỡ bằng lệnh: `agy plugin install` / `uninstall` [quan sát].

Antigravity không có:
- Hook kết thúc phiên (`SessionEnd`): không tồn tại [quan sát].
- Hook "mỗi prompt" riêng (`UserPromptSubmit`): không tồn tại [quan sát]; thay bằng `PreInvocation` lọc `invocationNum == 0`.
- Gợi ý theo file đọc đưa thẳng vào ngữ cảnh: `PostToolUse` không chèn được văn bản [giả]; đường vòng qua `PostInvocation`/`PreInvocation` chưa thử.
- `SessionStart` khi tiếp tục hội thoại (`--continue`) [quan sát].
- `continuationActive` đáng tin cậy (quan sát thấy `false` khi tài liệu nói `true`); `stop_hook_active`.

## Không có hook kết thúc phiên: chi phí các lựa chọn (không quyết định thay Task 28)

`SessionEnd` không tồn tại, nên ghi chú tự động cuối phiên không có điểm gắn trực tiếp. Điều đã quan sát về `Stop` để cân nhắc phương án "ghi ghi chú ở mỗi `Stop`":
- **Trùng lặp theo lượt:** `Stop` chạy ở cuối **mỗi message người dùng**, và chạy lại sau mỗi lần nó ép tiếp (`executionNum` 0 rồi 1 trong một lượt có một lần ép tiếp). Một phiên 2 prompt có ít nhất 2 `Stop`; ghi ở mỗi `Stop` cần khử trùng theo `conversationId` (và lượt), hoặc ghi đè một ghi chú duy nhất.
- **Chung hook với lời nhắc cuối lượt:** lời nhắc viết ghi chú cho BA cũng ở `Stop`. Cùng một hook phải vừa ép tiếp (`continue`) vừa ghi ghi chú tự động; ghi chú viết ở `executionNum 0` có thể có trước phần việc mà agent làm tiếp theo lời nhắc, nên chỉ ghi chú ở `executionNum > 0` (stop sau khi agent đã làm theo) hay ghi đè ở mỗi lần là câu hỏi thiết kế.
- **Giới hạn 30 s** mặc định áp cho cả phần nộp ghi chú lên hub trong cùng hook (hoặc đặt `timeout` lớn hơn); hook chạy đồng bộ và chặn vòng lặp của agent (người dùng chờ), khác `SessionEnd` ở Claude Code chạy lúc thoát.
- **Phiên bị huỷ hoặc đóng đột ngột:** tài liệu đi kèm có `terminationReason` `USER_CANCELED` và `ERROR` cho `Stop`, nhưng chưa quan sát được `Stop` có chạy khi người dùng đóng cửa sổ hay Ctrl+C hay không.

Các phương án khác cho ghi chú cuối phiên, **chưa thử** (nêu để cân nhắc, không quyết định): (a) bù ở `SessionStart` hoặc `PreInvocation` đầu tiên của hội thoại kế tiếp: nộp ghi chú còn thiếu của phiên trước (mất nếu không bao giờ có phiên sau, và `SessionStart` không chạy khi `--continue`); (b) trông vào việc model tự gọi tool ghi ghi chú của hub khi được nhắc (không bảo đảm: phụ thuộc model làm theo, không có điểm chốt).

## Antigravity đọc gì ngoài `HOME` tạm

Trong thư mục `HOME` tạm, `agy` tự tạo `~/.gemini/antigravity-cli/` (`brain/`, `builtin/skills/`, …) và đọc `<HOME>/.gemini/config/`, `<HOME>/.gemini/GEMINI.md`. Profile `probe-env.sb` chặn đọc/ghi các thư mục cấu hình thật của chủ máy nên không phép đo trong sandbox nào phụ thuộc vào chúng; việc `agy` có cố đọc chúng khi bị chặn không được ghi lại. Các lệnh ngoài sandbox ở mục 1 phần "Cách đo" thì **đã đọc và ghi** thư mục thật (log, trạng thái cập nhật). Biến môi trường dùng: `HOME`, `TMPDIR`, `XDG_CONFIG_HOME` (thư mục tạm), `GEMINI_API_KEY`, `GOOGLE_GEMINI_BASE_URL` (giá trị giả/loopback). Chuỗi biến môi trường khác trong binary (`ANTIGRAVITY_CONFIG_REL_DIR`, `ANTIGRAVITY_EXECUTABLE_DATA_DIR`, `AGY_LLM_GATEWAY_URL`) có tồn tại nhưng không được dùng và không rõ tác dụng.

## Chưa kiểm được (Antigravity)

- **Phiên bản:** các kịch bản đã đo trên 1.5.9 và lặp lại trên 1.5.10; những gì không có trong kịch bản (xem các mục bên dưới, ví dụ `--continue`, TUI) vẫn chưa kiểm trên bản nào ngoài kết quả 1.5.9 đã ghi. `agy` tự cập nhật (log cho thấy tiến trình cập nhật nền được khởi chạy), nên bản đang cài có thể đổi lại.
- Nhiều lần ép tiếp liên tiếp của `Stop`; các nguyên nhân tiếp tục khác ngoài `Stop` (ví dụ `terminationBehavior: force_continue` của `PostInvocation`); `executionNum` trong các tình huống đó.
- Hai phương án khác cho ghi chú cuối phiên (bù ở `SessionStart`/`PreInvocation` kế tiếp; trông vào model tự gọi tool ghi chú): chưa thử.

- **Mọi điều ở mục 2, 3 và các bảng tên tool** đo với model giả (cùng dạng wire Gemini API, tên model `gemini-3.1-pro-preview` do `agy` tự chọn), không phải model thật. Việc model thật có đọc/nghe theo văn bản `<SYSTEM_MESSAGE>` đó, có chọn `read_file`/`edit_file`/`write_file` hay chạy lệnh shell (`run_command` với `cat`, `sed`, `tee`, patch) để đọc/sửa file, có dùng tên tool khác hay tool sửa nhiều file hay không: chưa đo. Bề mặt tool khác theo model: chưa thử model nào ngoài một.
- Giao diện TUI tương tác chưa được chạy; chỉ `agy -p` và `--input-format stream-json`. Không biết TUI có hỏi cấp tin cậy cho hook plugin/dự án, hay `/hooks` hiển thị gì.
- `PostInvocation` có thể dùng để chèn gợi ý theo file (đã thấy chèn được, nhưng stdin không có thông tin tool) và `PostToolUse` ghi sổ cho `PreInvocation` kế tiếp: chưa thử.
- Hành vi khi hook thoát khác 0, in không phải JSON, hoặc in `decision:"deny"`/`terminationBehavior`: chưa thử (và chưa thử `PreToolUse` trả `overwrite`).
- `terminationReason` khác `NO_TOOL_CALL` (lỗi, bị huỷ, hết ngân sách); `Stop` khi người dùng đóng phiên.
- Chưa lặp lại trên 1.5.10 (kết quả 1.5.9 còn nguyên): `agy mcp add/list` và ghi `<HOME>/.gemini/config/mcp_config.json`; `cwd` của tiến trình hook toàn cục (`<HOME>/.gemini/config`) và dự án (`<repo>/.agents`); biến môi trường `ANTIGRAVITY_CONVERSATION_ID` và `PLUGIN_DATA` trong hook; `import_manifest.json`; việc `agy` không huỷ lượt khi một hook quá hạn bị giết; hai mẫu stdin làm sạch (`PostToolUse` của `edit_file` và `Stop`).
- `agy mcp add --type http`, MCP `url`/`serverUrl`, đường dẫn tương đối trong `mcp_config.json` của plugin, `command: "bun"` trần cho MCP, thư mục làm việc của server MCP toàn cục: chưa thử.
- `agy plugin install plugin@marketplace`, `agy plugin import claude|gemini`, `agy plugin link`: chưa thử (cần mạng hoặc đọc `~/.claude`, `~/.gemini` thật). Cài đè khi file bị xoá khỏi nguồn; trạng thái bật/tắt qua cài đè; `plugin disable/enable` chưa thử.
- `SessionStart` khi `--conversation <id>`; hai hội thoại song song cùng thư mục; `PATH` trong shell của hook khi `agy` mở từ ứng dụng GUI hoặc dịch vụ.
- `lastUserInput` với prompt nhiều dòng, `/lệnh`, `@file`.
- Rules lẻ (`rules/*.md`) có frontmatter; `GEMINI.md` ở thư mục con; thứ tự ưu tiên giữa nhiều nguồn rule.
- Tên công cụ và hành vi trên Windows/Linux, và các biến thể khác (Antigravity IDE, Antigravity 2.0): chỉ đo macOS, `agy` 1.5.9 và 1.5.10.
- Chứng minh tra cứu tên miền bị chặn bởi sandbox (xem mục 6 phần "Cách đo"), và điều `agy` đã liên hệ trong các lệnh chạy ngoài sandbox (kiểm tra cập nhật).
- **Một phiên thật của chủ máy cần xác nhận:** (1) chạy `agy` thật (đã đăng nhập) trong một repo thử với plugin probe cài bằng `agy plugin install`, hỏi một câu cần đọc một file rồi sửa một file, rồi đọc `$PROBE_OUT/PostToolUse-*.json` để xem `toolCall.name`/`args` thật; (2) hỏi một câu thường để xem khối `injectSteps` của `SessionStart`/`PreInvocation` có tới model và model có theo hay không; (3) chạy TUI để xem có hộp thoại tin cậy hook plugin; (4) chạy `agy --continue` để xác nhận `SessionStart` không chạy lại. Tái hiện: `scripts/hook-probe/antigravity/` (`make-fixture.ts <thư mục tạm>`, `run-scenario.sh`, `scenarios/`).
