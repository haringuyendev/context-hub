# Context Hub: hướng dẫn dùng đầy đủ

Tổng quan và bắt đầu nhanh: [README.vi.md](../README.vi.md) ([English](../README.md)). Trang này là tài liệu tham chiếu chi tiết.

## Chạy thử trên máy

```bash
# build binary (Rust 1.90 trở lên): hub/target/release/ctxhub; ví dụ cho vào PATH bằng `ctxhub install plugin`
(cd hub && cargo build --release)
export PATH="$PWD/hub/target/release:$PATH"

# 1. tạo project và user (token chỉ hiện một lần, hãy lưu lại)
ctxhub admin project add shop "Shop" --default-branch main
ctxhub admin user add hai --role admin
ctxhub admin user add an --role ba

# 2. chạy server (mặc định cổng 7777, dữ liệu ở ./data)
ctxhub serve

# 3. index một repo (kết quả: ~/.ctxhub/projects/<hash>/index.json.gz, xem "Thư mục dữ liệu"; thêm --out <file> để chọn chỗ khác)
ctxhub index run --repo <path-to-repo>
```

Nộp index lên server: gửi `index.json.gz` qua `POST /api/submit` (multipart: `kind=code-index`, `project`, `summary`, file `index`; header `Authorization: Bearer <token>`; cần vai dev hoặc admin) hoặc qua tool MCP `hub_submit`:

```bash
curl -X POST http://localhost:7777/api/submit \
  -H "Authorization: Bearer <token>" \
  -F kind=code-index -F project=shop \
  -F "summary=index lần đầu" \
  -F index=@<file index.json.gz>
```

Server trả `{"id":…,"status":…}`; status `stale` (HTTP 409) nghĩa là index cũ hơn bản đã có.

Lệnh khác của `ctxhub admin`: `user revoke <tên>`, `user list`. Tùy chọn của `ctxhub index run`: `--full` (bỏ cache), `--out <path>`, `--repo <path>`.

- `ctxhub admin submission list <project>`: liệt kê các gói nộp (mới nhất trước) để tìm id.
- `ctxhub admin log scrub [--dry-run]`: chủ hub chạy tay (không chạy khi server khởi động) để thay nội dung thô còn lại trong `tool_log.args_json` của các dòng cũ (ghi chú, tóm tắt index, ghi chú tài liệu) bằng kích thước, đúng dạng log hiện tại; dòng không đọc được JSON thành `{"bytes": <số byte>}`. Chạy trong một giao dịch, chỉ in số dòng đã xem và đã viết lại (không in nội dung), chạy lại thì viết lại 0 dòng; `--dry-run` chỉ đếm. File sao lưu làm trước khi scrub vẫn còn các dòng cũ.
- `ctxhub admin submission delete <id>`: xoá gói nộp cùng chunk và file payload; nếu đó là index hiện hành của repo-branch thì xoá luôn dữ liệu index và `repo_state`, lần nộp kế tiếp được coi là lần đầu.

Docker: `docker compose up --build` build binary Rust trong image rồi chạy server với `./data` gắn vào `/data`.

## Cài plugin cho dev

Plugin Claude Code `context-hub` (thư mục `plugin/`) làm ba việc: sau mỗi commit tự index và nộp lên hub, cuối phiên có commit mới thì nhắc agent viết ghi chú cho BA, và cung cấp MCP server `context-hub` cùng các skill `index`, `ask`, `note`, `remember`, `doctor`, `stats`.

```bash
# 1. trong checkout context_hub: build rồi cài binary vào plugin/bin/ctxhub và ~/.local/bin/ctxhub
(cd hub && cargo build --release) && hub/target/release/ctxhub install plugin

# 2. trong repo cần index (chạy lại nhiều lần cũng được)
ctxhub index setup --project shop --server http://<hub>:7777 --token <token>

# 3. cài plugin vào Claude Code
claude plugin marketplace add <đường-dẫn-checkout-context_hub>
claude plugin install context-hub@context-hub
```

`setup` làm:
- tạo `ctxhub.json` nếu chưa có (`project`, `repo`, `conventions`, `default_branch` lấy từ `origin/HEAD`, `server_url` nếu có `--server`). File này để ngoài git; team có thể commit để dùng chung.
- cài `post-commit` tại `git rev-parse --git-path hooks/post-commit` với đường dẫn tuyệt đối tới binary `ctxhub` (chạy `ctxhub index run` rồi `ctxhub index submit`). Hook có sẵn của người khác thì không ghi đè, chỉ in dòng cần thêm vào; hook do bản Bun sinh ra (đúng nguyên văn mẫu 9 dòng) được viết lại bằng bản Rust. Hook chạy `$HOME/.local/bin/ctxhub` nếu file đó có và chạy được (đường dẫn không đổi khi dời checkout hay build lại; `ctxhub install plugin` đặt binary ở đó), không thì binary đang chạy lệnh.
- thêm `.ctxhub/` vào `.git/info/exclude` (thư mục của bản cũ có thể vẫn còn trong repo).
- `--token`: lưu token vào `~/.config/ctxhub/token` (quyền 0600), không bao giờ ghi vào repo.

Lệnh nộp `ctxhub index submit [--summary <file>] [--repo <path>]`: index lại nếu `index.json.gz` chưa có hoặc cũ hơn HEAD, rồi gửi lên `/api/submit`. Token lấy từ `CTXHUB_TOKEN`, không có thì từ `~/.config/ctxhub/token`; địa chỉ server lấy từ `CTXHUB_URL`, không có thì từ `server_url` trong `ctxhub.json`. Tóm tắt mặc định là tiêu đề commit HEAD kèm mã chức năng. Thoát 0 khi nộp xong hoặc `stale, bỏ qua` (409), 1 khi thiếu token/địa chỉ, lỗi mạng hoặc server từ chối, 2 khi còn secret.

Cầu nối MCP của plugin (`ctxhub bridge`) đọc địa chỉ hub (`server_url` trong `~/.config/ctxhub/config.json`) và token (`~/.config/ctxhub/token`, hoặc `CTXHUB_TOKEN` nếu có đặt); người dùng không cần đặt biến môi trường. Hub local: `ctxhub admin init` ghi sẵn cả hai file. Hub ở máy khác: tự tạo `~/.config/ctxhub/config.json` với `{"server_url": "https://<hub>"}` (xem mục "Dùng cho nhóm" trong [README.vi.md](../README.vi.md)).

Hook của plugin:
- `post-commit` (git): chạy nền `ctxhub index run` rồi `submit`, không làm chậm commit; log ở `.git/ctxhub.log`.
- `Stop` (Claude Code, `ctxhub stop`): chỉ chạy ở repo có `ctxhub.json`. Lần đầu ghi HEAD vào `last-note` trong thư mục dữ liệu của repo; các lần sau, nếu có commit mới hơn `last-note` thì yêu cầu agent viết ghi chú theo `plugin/templates/summary.md`, nộp bằng `hub_submit` (`kind: "session-note"`) rồi ghi HEAD vào `last-note`.

Biến môi trường khác: `CTXHUB_HOME` (thay cho `~/.ctxhub`), `CTXHUB_WORKDIR` (một thư mục dùng chung thay cho `~/.ctxhub/projects/<hash>` của mọi repo), `CTXHUB_CONFIG_DIR` (thay cho `~/.config/ctxhub`, dùng cho test).

### Thư mục dữ liệu

Dữ liệu của mỗi repo hoặc thư mục (`repo.json`, index, cache, nhật ký phiên, hàng đợi, file ghi chú) nằm ở `~/.ctxhub/projects/<hash>/`, không nằm trong repo. `<hash>` là 16 ký tự hex đầu của SHA-256 đường dẫn thật của thư mục gốc:

```bash
printf %s "$(pwd -P)" | shasum -a 256 | cut -c1-16   # chạy ở gốc repo
```

- **Từ bản cũ:** lần đầu dùng một repo còn `<repo>/.ctxhub/`, dữ liệu được chép sang chỗ mới, trừ cache (lần index sau dựng lại). Bản cũ để nguyên và không còn được đọc; xóa được khi không dùng bản ctxhub cũ nữa.
- **Thư mục hub không biết** (chưa ghi danh, git hay không): phiên vẫn có nhật ký, nên `hub_resume` chạy được ở đó. Dữ liệu này chỉ ở trên máy, không gửi lên hub; ghi danh sau này cũng không gửi lại phần đã ghi. Tắt bằng `CTXHUB_SESSION_LOG=0`.
- **Dời hoặc đổi tên thư mục:** thư mục mới có hash mới, nên nhật ký cũ không đi theo.

### Làm việc ở thư mục cha chứa nhiều repo

Mở Claude Code ở thư mục cha (ví dụ chứa nhiều checkout) vẫn được:
- Mỗi file agent đọc/sửa được tính cho repo gần nhất chứa file đó: nhật ký phiên nằm ở `sessions/<session_id>.json` trong thư mục dữ liệu của chính repo ấy. Danh sách repo phiên đã chạm nằm ở `~/.config/ctxhub/sessions/<session_id>.json`.
- Khi dừng lượt, hook nộp file ghi chú đang chờ của từng repo và, nếu có repo có việc chưa ghi chú, chặn dừng một lần duy nhất với một yêu cầu: mỗi repo một dòng gồm `project/repo`, số file và đường dẫn file ghi chú của repo đó (`notes/<session_id>.md` trong thư mục dữ liệu của repo). File này nằm ngoài repo, nên agent có thể phải xin quyền ghi; không ghi được thì agent gọi `hub_note`.
- File ghi chú đã viết của mọi repo được nộp ở mỗi lần dừng lượt, không giới hạn. Một yêu cầu nêu tối đa 5 repo, chỉ repo có file đã sửa chưa ghi chú và đã quá 30 phút từ lần hỏi trước; repo chưa hỏi lần nào trước, rồi repo hỏi lâu nhất. Repo còn lại tới lượt ở lần dừng sau; commit ở repo khác mà không sửa file qua tool thì vào ghi chú tự động cuối phiên.
- Khi kết thúc phiên, mọi repo phiên đã chạm (không giới hạn 5) được nộp file ghi chú đang chờ, rồi ghi một ghi chú tự động cho việc chưa ghi chú.
- Ghi chú do plugin nộp mang trường `agent` là id của adapter đang dùng (`claude-code`, `codex`, `antigravity`); trường này chỉ để biết ai ghi, không dùng để lọc.

### Mục tri thức

Mục tri thức là điều còn đúng qua nhiều phiên, khác ghi chú làm việc (chỉ là việc của một phiên). Có bốn loại: `decision` (quyết định kèm lý do), `convention` (quy ước), `fact` (sự thật về hệ thống), `guide` (các bước làm một việc).
- Ghi thế nào: agent gọi `hub_submit` với `kind: "knowledge"` và một object `knowledge` (`kind`, `title` tối đa 200 ký tự, `body` tối đa 2.000 ký tự, `key` ngắn tuỳ chọn, `repo` hoặc bỏ trống cho cả project, `refs.files`). Skill `remember` hướng dẫn việc này ("ghi lại quyết định này", "nhớ quy ước này"); lời nhắc ghi chú khi dừng lượt cũng có một dòng nhắc ghi quyết định và quy ước dùng lâu dài thành mục tri thức.
- Hiện ở đâu: khối Context Hub đầu phiên (và lần chạm đầu một repo khác) có nhóm "Tri thức" tối đa 5 dòng, mỗi dòng loại, tiêu đề và `source`, không có nội dung; mục của repo xếp trước mục của project, và khi khối vượt 4.096 byte thì dòng tri thức bị bỏ trước ghi chú. Đọc hoặc sửa một file được mục tham chiếu thì gợi ý theo file đưa mục đó trước ghi chú: loại, tiêu đề, dòng đầu nội dung, dấu cũ/mới (repo git: số commit trong index đã đổi file từ khi mục được ghi; thư mục không phải git: theo thời điểm sửa file trên máy), `source`. Prompt nhắc tới một mục thì mục đó được đưa kèm nội dung, một lần trong phiên.
- Thay thế và cho nghỉ: gửi lại cùng `key` để ghi phiên bản mới (bản cũ vẫn đọc được bằng `hub` mode `get`); gửi mục mới với `supersedes: "<key cũ>"` để thay một mục; gửi lại cùng `key` với `status: "retired"` để cho nghỉ (`"active"` để đưa lại). Mục bị thay hoặc đã nghỉ không còn hiện tự động, nhưng `hub` mode `find` vẫn tìm được, có nhãn.

## Cài cho dev dùng Codex CLI

Codex dùng chung hub, chung phần lõi (binary `ctxhub`) với Claude Code qua bộ chuyển `codex` (`hub/crates/plugin/src/adapters.rs`); `ctxhub install codex` không chép code, chỉ đăng ký hook và MCP trỏ vào binary `ctxhub` đang chạy lệnh. Ghi chú do Codex nộp mang `agent: "codex"` và hiện ở phiên Claude Code của cùng repo (và ngược lại).

```bash
# cài (đường dẫn trong cấu hình Codex trỏ vào binary đang chạy lệnh; dời binary thì cài lại)
ctxhub install codex install --codex-home ~/.codex
# gỡ: chỉ bỏ những gì lệnh cài đã thêm
ctxhub install codex uninstall --codex-home ~/.codex
```

Lệnh không có thư mục mặc định: phải đưa `--codex-home` hoặc đặt `CODEX_HOME`. Lệnh cài:
- thêm 6 hook vào `<codex-home>/hooks.json` (`SessionStart`, `UserPromptSubmit`, `PreToolUse` với matcher `^Bash$`, `PostToolUse` với matcher `apply_patch`, `Stop`, `SessionEnd` với timeout 3 giây), đặt sau hook sẵn có của người dùng;
- chạy `codex app-server` để cấp tin cậy cho đúng 6 hook đó (`config/batchWrite`, `hooks.state` trong `config.toml`); hook chưa được tin cậy thì Codex bỏ qua im lặng. Đổi checkout hoặc nâng cấp gói làm đổi hash của hook: chạy lại lệnh cài;
- thêm `[mcp_servers.ctxhub]` (`<thư mục binary>/ctxhub bridge`, `env_vars = ["CTXHUB_CONFIG_DIR"]`): cầu nối đọc địa chỉ hub và token từ `~/.config/ctxhub` (hoặc `CTXHUB_CONFIG_DIR`), không có token nào trong cấu hình Codex. Đã có `[mcp_servers.ctxhub]` không phải của Context Hub thì lệnh dừng, không ghi gì;
- chép skill `ctxhub` vào `<codex-home>/skills/ctxhub/SKILL.md`: hướng dẫn phần Codex không tự làm (gọi `hub` trước khi sửa file, sửa bằng `apply_patch`, ghi chú bằng `hub_note` với `agent: "codex"`, tri thức bằng `hub_submit`). Không sửa `AGENTS.md` của người dùng.

Chạy lại lệnh cài không đổi gì; mục cấu hình, hook và skill khác của người dùng được giữ nguyên.

| phần tự động | Claude Code | Codex | Antigravity |
|---|---|---|---|
| khối trạng thái đầu phiên | có | có | có, ở hội thoại mới (không có khi tiếp tục hội thoại) |
| tra cứu theo prompt | có | có | có, ở lần gọi model đầu tiên của mỗi tin nhắn |
| gợi ý theo file | có (đọc và sửa) | chỉ khi chạm file bằng `apply_patch`; khi đọc: không có (Codex không có tool đọc file). Một patch chạm nhiều file: khi phần ngữ cảnh đã quá 2.048 byte thì file còn lại không có gợi ý lần này, chỉ có khi được chạm lại | không có (hook sau tool của `agy` không đưa được ngữ cảnh vào model); bù bằng rules và skill dặn gọi `hub` trước khi sửa file |
| nhật ký sửa file | có (`Edit`, `Write`) | chỉ `apply_patch` gọi như tool. `apply_patch <<EOF` chạy qua shell chỉ được ghi là đã chạm file (hook thấy lệnh trước khi chạy, lệnh có thể bị từ chối); file đó vào ghi chú qua so sánh file thay đổi của git, chỉ ở repo git. Sửa bằng lệnh shell khác không thấy được | `edit_file`, `write_file` vào nhật ký; `read_file` chỉ đánh dấu repo đã chạm. Lệnh shell không được ghi: file đổi qua shell vào ghi chú nhờ so sánh file thay đổi của git, chỉ ở repo git |
| nhắc ghi chú khi dừng | có | có | có |
| ghi chú tự động cuối phiên | có | có | không có (`agy` không có hook cuối phiên); bù bằng rules và skill dặn viết ghi chú trước khi kết thúc |
| tool MCP | có | có | có, gọi qua `call_mcp_tool` |

Hành vi của Codex (Codex CLI 0.169.0) được đo bằng `codex exec` với một model giả chạy cục bộ (`scripts/hook-probe/codex/`), không phải với model thật và không qua giao diện TUI tương tác; xem `docs/hook-contract.md` (mục "Codex CLI"). Bề mặt tool phụ thuộc model: model không có `apply_patch` sửa file bằng shell, khi đó nhật ký sửa file trống và hub chỉ thấy các file đó qua git (file thay đổi, commit của phiên).

## Cài cho dev dùng Antigravity CLI (`agy`)

Antigravity dùng chung hub và dữ liệu với Claude Code và Codex qua bộ chuyển `antigravity` (`hub/crates/plugin/src/adapters.rs`). `ctxhub install antigravity` dựng một plugin native của `agy` (`plugin.json`, `hooks.json`, `mcp_config.json`, `rules/AGENTS.md`, skill `ctxhub`; rules và skill nằm ở `antigravity/`) có **bản sao** của binary `ctxhub` và `plugin/templates`, vì `agy plugin install` chép thư mục vào cấu hình của `agy`; lệnh hook và cầu nối MCP viết theo đường dẫn tương đối trong plugin đã cài nên không có đường dẫn máy nào trong cấu hình. Bản sao là ảnh chụp: đổi binary hoặc `plugin/templates` thì cài lại (cài đè). Ghi chú do Antigravity nộp mang `agent: "antigravity"`.

```bash
ctxhub install antigravity install      # dựng vào thư mục tạm, agy plugin validate --strict, agy plugin install
ctxhub install antigravity uninstall    # agy plugin uninstall ctxhub
ctxhub install antigravity build <thư mục tuyệt đối>   # chỉ dựng thư mục plugin, không chạy agy
```

Không sửa tay cấu hình và không đặt biến môi trường: hook và cầu nối đọc địa chỉ hub và token từ `~/.config/ctxhub`. Hook không có ở `agy` được bù bằng hướng dẫn (rules, skill) và tool MCP; giới hạn và kết quả đo ở `docs/hook-contract.md`. Đo trên `agy` 1.5.10 với model giả cục bộ; `agy` tự cập nhật và gói chỉ được kiểm trên bản đó.

## Cài cho BA (Claude Desktop)

BA/PO dùng Claude Desktop cài extension `.mcpb` (cầu nối `mcp-remote`, nhập địa chỉ server và token lúc cài). Build bằng `sh desktop/build.sh`; hướng dẫn cài và kiểm tra: [desktop/README.md](../desktop/README.md).

## Tool MCP

Endpoint `/mcp` (Streamable HTTP), xác thực bằng `Authorization: Bearer <token>`.

| Tool | Mục đích |
|------|----------|
| `hub` | Tool đọc cần gọi trước: `mode` là `find` (q), `symbol` (q), `impact` (q, `head`), `changes` (q), `recall` (q hoặc id phiên), `get` (`ref`), `feature`, `overview`. Câu trả lời có `staleness` so với `head`; có `more` thì gọi lại đúng `more` (`cursor`) |
| `hub_note` | Ghi chú cuối phiên làm việc; chỉ dev/admin |
| `hub_submit_document` | Nộp tài liệu đặc tả (.md, .txt, .docx, .pdf, tối đa 10MB) |
| `hub_submit` | Nộp index code (`kind: "code-index"`), ghi chú cuối phiên (`kind: "session-note"`) hoặc mục tri thức (`kind: "knowledge"`); chỉ dev/admin |

`fast_search` tra cứu diện rộng trên đồ thị code. Các tool đọc riêng lẻ đời cũ vẫn chạy như trước; gói cài chỉ nhắc `hub`, `fast_search` và các tool ghi.

Dữ liệu hub nhận (index, ghi chú công việc, mục tri thức, ghi danh repo, tài liệu) theo một chuẩn chung cho mọi agent, có số phiên bản: xem [docs/data-format.md](data-format.md).

## Vai trò

| Vai | Được làm |
|-----|----------|
| `ba` | Hỏi (mọi tool đọc), nộp tài liệu đặc tả. Câu trả lời dùng ngôn ngữ nghiệp vụ, tên file/hàm chỉ ở phần nguồn |
| `dev` | Như `ba`, thêm nộp index code (`hub_submit`, `POST /api/submit`) |
| `admin` | Như `dev`; quản lý user và project bằng `ctxhub admin` trên máy server |

## Hub chạy trên máy: cài, sao lưu, sang máy mới

Ba luồng cho người chạy hub trên chính máy mình. Lệnh `ctxhub admin` đọc `$CTXHUB_DATA` (mặc định `./data`); lệnh `ctxhub index` đọc `config.json` và `token` ở `~/.config/ctxhub/` (đổi bằng `CTXHUB_CONFIG_DIR`).

**1. Cài lần đầu**

```bash
(cd hub && cargo build --release)    # binary: hub/target/release/ctxhub
ctxhub admin init --owner <tên> [--port 7777]   # tạo db, user admin, config.json và file token (quyền 0600)
HOST=127.0.0.1 PORT=7777 ctxhub serve           # terminal khác; PORT phải khớp --port của init
ctxhub index enroll --project <slug> --all <thư-mục-chứa-các-repo> [--conventions his-server|generic] [--git-hooks]
ctxhub index enroll --project <slug> --repo <path> [--name <tên>] [--move]   # --name, --move chỉ dùng với --repo
ctxhub admin repo list                          # xem các repo đã ghi danh
```

`enroll` ghi danh chính thư mục `--all` nếu nó là repo git, rồi mỗi repo git tìm thấy trong tối đa ba cấp thư mục con (`.git` là thư mục hay file của worktree đều được). `--repo <path>` ghi danh đúng một repo. Hub nhận diện repo bằng origin đã chuẩn hóa, nên hai bản checkout của một origin là một repo; hai project khác nhau không dùng chung một origin. Quy ước mặc định là `his-server` khi tên repo là `his-server`, còn lại `generic`. Cấu hình lưu trong hub; trên máy chỉ có `<workdir>/repo.json` (bộ nhớ đệm cho plugin), không ghi `ctxhub.json`. `--git-hooks` cài `post-commit`, `post-merge`, `post-rewrite`; hook của người dùng thì giữ nguyên, riêng hook do bản Bun sinh ra (đúng nguyên văn mẫu, không thêm bớt dòng nào) được viết lại bằng bản Rust. Không có `--git-hooks` thì `enroll` không đụng gì trong `.git`. Đường dẫn binary ghi vào hook là `$HOME/.local/bin/ctxhub` nếu file đó có và chạy được, không thì binary đang chạy lệnh. Repo git không có remote cũng ghi danh được: hub nhận diện nó bằng đường dẫn tuyệt đối của thư mục gốc (đã giải symlink), tên repo mặc định là tên thư mục, đổi bằng `--name`. Định danh theo đường dẫn chỉ đúng trên một máy và một vị trí: dời thư mục, hoặc khôi phục hub sang máy mới, thì phải chạy lại `enroll --repo <đường dẫn mới> --name <tên cũ> --move` để gắn trí nhớ cũ vào vị trí mới. Không có `--move` mà tên đã có trong project thì lệnh bị từ chối (`repo_name_taken`), để hai thư mục trùng tên không lẫn vào nhau. `enroll --repo <path> --name <tên đã có> --move` gắn repo đó (project, tên) vào định danh checkout đang có: origin nếu có remote, không thì đường dẫn; đi được cả bốn chiều (đường dẫn sang đường dẫn, đường dẫn sang origin khi repo vừa có remote, origin sang đường dẫn khi bỏ remote, origin sang origin khác khi remote đổi tên hay đổi host). Ghi chú, index và trạng thái gắn với (project, tên) nên đi theo, không mất không nhân đôi; lệnh ghi lại `.ctxhub/repo.json` của checkout chạy nó. Định danh mới đã thuộc repo khác thì bị từ chối (`origin_in_other_project` nếu ở project khác, `repo_name_mismatch` nếu cùng project). Đường dẫn chỉ nằm trong hub và `.ctxhub/repo.json`, không vào ghi chú hay context đưa cho agent. Repo chưa có commit bị báo lỗi và bỏ qua, các repo còn lại vẫn được ghi danh; mã thoát là 1 nếu có repo lỗi.

**Worktree của repo không có remote.** Mọi worktree của một repo git không có remote dùng chung một định danh: đường dẫn của worktree chính (thư mục chứa thư mục `.git` chung; repo bare thì chính thư mục git chung). Vì vậy chúng dùng chung một repo trong hub, một trí nhớ: `enroll --repo <worktree>` của repo đã ghi danh là cập nhật, không cần `--move` hay `--name` (tên là tên đã ghi danh), và ghi `.ctxhub/repo.json` của worktree đó với `local_path` là gốc worktree chính; plugin hỏi hub bằng đường dẫn ấy, đọc `.git` và `commondir` chứ không chạy tiến trình. Nhật ký phiên vẫn theo từng worktree, ghi chú mang nhánh của worktree đã ghi nó. Repo có remote vẫn nhận diện bằng origin ở mọi worktree. Bản sao độc lập (thư mục chép có `.git` riêng) là repo khác, không dùng chung trí nhớ. Worktree mà repo chính chưa ghi danh thì plugin im lặng như repo lạ. Worktree đã ghi danh bằng đường dẫn riêng của nó từ trước thay đổi này không được tự chuyển: chạy `enroll --repo <worktree> --name <tên cũ> --move` để chuyển trí nhớ cũ của nó sang định danh của worktree chính (chỉ được khi repo chính chưa ghi danh, nếu không hub từ chối `repo_name_mismatch`), hoặc để nguyên làm repo riêng trong hub (worktree đó không còn được nhận ra từ plugin, repo chính không bị ảnh hưởng).

**Thư mục không phải repo git.** `enroll --repo <thư mục>` với thư mục không nằm trong repo git nào ghi danh nó theo đường dẫn với quy ước `folder` (`--all` không tự ghi danh thư mục như vậy; thư mục con của một repo git bị từ chối: "thư mục nằm trong repo git <gốc>", không ghi gì). Có: ghi chú công việc, khối trạng thái đầu phiên, tra cứu theo prompt, gợi ý theo file, và index gồm danh sách file cùng tài liệu `.md` (tối đa 20.000 file; bỏ qua `.env*`, `*.pem`, `*.key`, `Deploy/Data/**`, `node_modules/**`, `.ctxhub/**`..., mọi thư mục con có `.git` (repo con), mọi symlink; dòng chứa mật khẩu, khóa API, chuỗi kết nối bị che như ở repo). Không có: lịch sử commit, nhánh, phát hiện file bị sửa bằng lệnh shell (chỉ file sửa qua tool của agent được ghi vào ghi chú), và hook không chạy `git`. Dấu cũ/mới của ghi chú tính theo thời điểm sửa file so với lúc ghi chú: "<n> file đã đổi sau khi ghi chú" hoặc "chưa file nào đổi sau khi ghi chú". Index được làm lại nền ở hook đầu phiên khi chưa có hoặc đã quá 24 giờ. Dời hoặc đổi tên thư mục thì chạy lại `enroll --repo <đường dẫn mới> --name <tên cũ> --move`.

**2. Sao lưu** (chạy được khi server đang chạy)

```bash
ctxhub admin backup <file.tar.gz>
```

Ra một file `.tar.gz` quyền 0600: bản chụp nhất quán của `hub.sqlite` (`VACUUM INTO`) cùng thư mục `submissions/`. File sao lưu không được nằm trong `$CTXHUB_DATA`.

**3. Sang máy mới**

```bash
git clone <context_hub> && cd context_hub && (cd hub && cargo build --release)
ctxhub admin restore <file.tar.gz>   # CTXHUB_DATA phải trống hoặc chưa có (không tính projects/ của plugin); nếu không, lệnh không ghi gì
# cài plugin (xem mục "Cài plugin cho dev"), rồi clone lại repo như bình thường
```

`restore` cấp token mới cho admin tạo sớm nhất (hoặc `--owner <tên>`), ghi `config.json` và `token`; token cũ hết hiệu lực. Không cần ghi danh lại và không cần hook git để plugin nhận ra repo.

**Không nằm trong file sao lưu**: token (hub chỉ giữ hash, nên có token mới), `~/.ctxhub/projects/` (index, cache và `repo.json`, được tạo lại; nhật ký phiên thì không), hook git (cài lại bằng `enroll --git-hooks`), `config.json` và checkout của chính các repo.

## Chuyển từ hub Bun (plugin 0.6) sang binary Rust (1.0.0)

Dừng server Bun, rồi: `ctxhub admin backup <file.tar.gz>` và `ctxhub admin migrate` (đọc `$CTXHUB_DATA`; tự sao lưu file trước khi đổi, giữ nguyên bảng người dùng, nạp lại index hiện hành của từng repo). Bản Bun cuối cùng có tag git `v0.6.0-bun`.

Một lần cho mỗi repo đã ghi danh: hook git do bản Bun cài (`post-commit`, `post-merge`, `post-rewrite`) gọi `engine/cli.ts` đã gỡ. Chạy `ctxhub index enroll --project <slug> --all <thư-mục-chứa-các-repo> --git-hooks` (hoặc `ctxhub index setup --repo <repo>` cho từng repo): hook do bản Bun sinh ra (đúng nguyên văn mẫu, không thêm bớt dòng) được viết lại bằng bản Rust chạy `$HOME/.local/bin/ctxhub`; hook của bạn, hay hook Bun có thêm dù một dòng, được giữ nguyên. `enroll` không có `--git-hooks` không đụng vào `.git`.

## Dữ liệu và sao lưu

Mọi dữ liệu nằm dưới `$CTXHUB_DATA` (mặc định `./data`): `hub.sqlite` và các file đã nộp. Sao lưu bằng `ctxhub admin backup <file>` (xem trên) hoặc dừng server rồi copy cả thư mục. Biến môi trường: xem `.env.example`.

## Bảo mật

- `ctxhub index` che secret (khóa, token, mật khẩu) khỏi nội dung trước khi ghi `index.json.gz`.
- Server quét lại mọi thứ được nộp (index, tóm tắt, tài liệu) và từ chối bằng 422 `secret_found` nếu còn secret.
- Token của user chỉ lưu dạng hash; thu hồi bằng `ctxhub admin user revoke`.
- Hub không gọi hệ thống ngoài (GitLab, Lark, Drive, Jira): chỉ nhận dữ liệu được nộp.