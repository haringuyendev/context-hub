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
