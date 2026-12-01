<p align="right"><a href="README.md">English</a> · <b>Tiếng Việt</b></p>

# Context Hub

**Bộ nhớ dùng chung, tự host, cho các codebase và những agent đang làm trên chúng.**

Context Hub index các repo (mọi ngôn ngữ), giữ index, ghi chú làm việc và các quyết định trong một server dùng SQLite, rồi phục vụ tất cả qua [MCP](https://modelcontextprotocol.io) cho Claude Code, Codex CLI, Antigravity CLI và Claude Desktop. Agent vào phiên mới đã biết phiên trước đang làm gì, và trả lời được câu như "thanh toán áp mã giảm giá trước hay sau thuế?" kèm nguồn.

Tất cả nằm trong một binary Rust, `ctxhub`: server, bộ index, hook cho editor, cầu nối MCP và bộ cài.

> **Trạng thái:** 1.0.0. Thông báo CLI, mô tả tool MCP và chỉ dẫn trả lời cho agent hiện bằng **tiếng Việt**.

```
 Máy của bạn                     Server hub                          Agent        
┌────────────────────┐  nộp   ┌──────────────────────────┐   MCP    ┌──────────────────┐
│ các repo của bạn   │──────▶ │ ctxhub serve (Rust)      │ ◀─────── │ Claude Code      │
│ ctxhub index       │ index  │ /api/*  (hook, nộp)      │  /mcp    │ Codex · agy      │
│ (che secret)       │ ghi chú│ /mcp    (token theo user)│  bearer  │ Claude Desktop   │
│ hook của editor    │        │ $CTXHUB_DATA/hub.sqlite  │          │ trả lời có nguồn │
└────────────────────┘        └──────────────────────────┘          └──────────────────┘
```

## Làm được gì

- **Index code.** `ctxhub index` parse 16 ngôn ngữ bằng tree-sitter (C#, TypeScript/TSX, JavaScript, Python, Java, Rust, Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash), gom symbol, lời gọi, endpoint HTTP và handler, entity, tính năng, lịch sử commit và tài liệu vào `index.json.gz`. Repo khai báo preset `his-server` (dự án server C#) được phân tích sâu nhất (mã tính năng, luồng endpoint → handler → entity); repo khác được index theo cách `generic`. Đồ thị cộng đồng (Louvain) dùng cho khám phá diện rộng; có thể nạp `graph.json` (v1) của Graphify thay thế bằng `--graph-json`.
- **Trí nhớ phiên.** Hook của editor ghi lại file agent đã đọc và sửa. Khi dừng lượt mà còn việc chưa ghi, agent được nhắc viết ghi chú ngắn (đang làm, đã xong, quyết định, đã thử rồi bỏ, bước tiếp theo); phiên sau, ở bất kỳ agent nào, mở đầu bằng ghi chú đó.
- **Mục tri thức.** Quyết định, quy ước, sự thật, hướng dẫn còn đúng qua nhiều phiên, có phiên bản, thay thế và cho nghỉ. Tự hiện khi agent mở file mà mục đó tham chiếu.
- **Trả lời có nguồn.** Một tool đọc, `hub`, trả lời các câu find / symbol / impact / changes / recall / get / feature / overview kèm repo, file, dòng, commit và dấu cũ/mới so với `HEAD` trên máy. `fast_search` tra cứu diện rộng, mở rộng theo đồ thị code.
- **Hộp output (Claude Code).** Lệnh build, chạy test, tải web thô và đọc file dữ liệu lớn được chuyển sang tool cục bộ: lưu output đầy đủ trên máy, chỉ trả phần liên quan, giữ ngữ cảnh của agent gọn.
- **Tiết kiệm token.** Agent nhận phần cần, không nhận cả đống dữ liệu (chi tiết ở mục [Tiết kiệm token](#tiết-kiệm-token)).
- **Vai trò.** `ba`, `dev`, `admin`. BA nhận câu trả lời bằng ngôn ngữ nghiệp vụ, tên file chỉ nằm ở phần nguồn.

## Tiết kiệm token

Hub cho agent đúng phần cần, thay vì để agent tự grep, đọc file dài hay đổ cả log vào ngữ cảnh.

- **Câu trả lời có trần.** Mỗi tool đọc trả tối đa 4.096 byte (`get`, `recall` 8.192; `fast_search` 6.144). Phần còn lại đi qua con trỏ `more`, mục nào cũng nguyên vẹn, không cắt giữa chừng.
- **Ngữ cảnh tự đến.**
  - Đầu phiên, hook đưa sẵn tình trạng repo: index ở commit nào, ghi chú làm dở, tri thức đang hiệu lực, gói chuyển giao từ phiên trước.
  - Khi mở file hoặc gõ câu hỏi, hook gợi ý symbol, ghi chú và tri thức liên quan. Agent không phải tự đi tìm.
- **Ít lượt gọi.** Một tool `hub` nhiều mode. Mode `feature` và `overview` gộp sẵn endpoint, handler, bảng, luồng và tác động vào một câu trả lời, thay vì nối nhiều lời gọi hay grep.
- **Hộp output (Claude Code).**
  - Lệnh build/test, `curl`/`wget` viết thẳng trong lệnh và đọc file dữ liệu trên 16 KB bị chặn trước, rồi chuyển sang `hub_exec` / `hub_batch`.
  - Output đầy đủ được lưu trên máy (`~/.config/ctxhub/sandbox/`). Agent chỉ nhận đoạn liên quan; lệnh lỗi tự kèm đoạn trích dòng lỗi.
  - Output của tool MCP bên thứ ba trên 4 KB được thay bằng con trỏ.
  - Tra lại bằng `hub_find_output`. Sau khi ngữ cảnh bị nén, `hub_resume` khôi phục trong tối đa 2.048 byte.
- **Đo được.** `hub_stats` (skill `stats`) cho biết số byte đã trả so với dữ liệu gốc.

Số đo thật trên một hub cá nhân, 2.505 lời gọi từ 2026-11-20 đến 2026-12-01: agent nhận 5,1 MB thay vì 186 MB dữ liệu gốc mà câu trả lời được rút ra, tức giảm 97,3%. Trong bộ đo 8 câu hỏi, chỉ dùng hub có chi phí ngang hoặc thấp hơn hub kèm plugin context-mode.

## Bắt đầu nhanh: hub trên chính máy mình

Cần Rust 1.89 trở lên và git. Chưa có binary build sẵn.

```bash
git clone https://github.com/haringuyendev/context-hub.git && cd context-hub

# 1. build, rồi chép binary vào plugin/bin/ctxhub và ~/.local/bin/ctxhub
(cd hub && cargo build --release) && hub/target/release/ctxhub install plugin
export PATH="$HOME/.local/bin:$PATH"

# 2. tạo hub local: database, user admin, ~/.config/ctxhub/{config.json,token}
export CTXHUB_DATA="$HOME/.ctxhub"   # nơi hub giữ dữ liệu (mặc định ./data); lệnh admin cũng đọc biến này
ctxhub admin init --owner <tên-bạn>

# 3. chạy server ở terminal khác (cùng CTXHUB_DATA), rồi ghi danh các repo;
#    project tự tạo ở lần đầu
HOST=127.0.0.1 PORT=7777 ctxhub serve
ctxhub index enroll --project <slug> --all <thư-mục-chứa-các-repo> --git-hooks

# 4. cài plugin Claude Code
claude plugin marketplace add "$PWD"
claude plugin install context-hub@context-hub
```

Mở Claude Code trong một repo đã ghi danh. Phiên mở đầu bằng một khối Context Hub ngắn (ghi chú mới nhất, tri thức đang hiệu lực, độ tươi của index). Về sau không cần giữ server chạy: khi phiên bắt đầu mà hub local đang tắt, plugin tự bật `ctxhub serve` ở `127.0.0.1`.

`--git-hooks` cài hook `post-commit`, `post-merge`, `post-rewrite` để index lại và nộp chạy nền; hook sẵn có của bạn được giữ nguyên. Thư mục không phải repo git cũng ghi danh được: `ctxhub index enroll --project <slug> --repo <thư-mục>`.

## Dùng cho nhóm: một server chung

```bash
# trên server (hoặc: docker compose up --build, ./data gắn vào /data)
export CTXHUB_DATA=/srv/ctxhub                # mọi lệnh admin và serve đều đọc biến này
ctxhub admin project add shop "Shop" --default-branch main
ctxhub admin user add alice --role admin     # mỗi lệnh in token của user một lần
ctxhub admin user add bao   --role dev
ctxhub admin user add chi   --role ba
HOST=0.0.0.0 PORT=7777 ctxhub serve
```

Đặt server sau HTTPS. Trên máy mỗi dev, sau `ctxhub install plugin`:

```bash
mkdir -p ~/.config/ctxhub && chmod 700 ~/.config/ctxhub
echo '{"server_url": "https://hub.example.com"}' > ~/.config/ctxhub/config.json
ctxhub index setup --repo <path> --project shop --server https://hub.example.com --token <token>
```

`setup` ghi `ctxhub.json` trong repo (không có secret), cài hook `post-commit` và lưu token vào `~/.config/ctxhub/token` với quyền 0600. Cầu nối MCP của plugin đọc địa chỉ server và token từ thư mục đó, không cần đặt biến môi trường. Dòng `echo` thay `config.json` đang có (ví dụ file do `ctxhub admin init` ghi); nếu cũng chạy hub local thì sửa tay `server_url`. Nộp bằng tay: `ctxhub index submit`.

Các khóa `ctxhub.json` định hình index: `conventions` mặc định là `generic` (không có quy tắc đặt tên hay bố cục của riêng sản phẩm nào); `"conventions": "his-server"` chọn preset cho bố cục C# của MedViet. `feature_regex` là mẫu mã tính năng trong ticket và code; `""` (mặc định) tắt mã tính năng, chỉ preset `his-server` đặt mẫu mã của MedViet.

### Agent khác

| Agent | Cài | Ghi chú |
|---|---|---|
| Claude Code | `claude plugin install context-hub@context-hub` | Đủ bộ hook và hộp output |
| Codex CLI | `ctxhub install codex install --codex-home ~/.codex` | 6 hook, MCP server và một skill; `uninstall` chỉ gỡ những gì lệnh cài đã thêm |
| Antigravity CLI (`agy`) | `ctxhub install antigravity install` | Plugin native của `agy`; hook còn thiếu được bù bằng rules và skill |
| Claude Desktop (BA/PO) | `sh desktop/build.sh` → mở `context-hub.mcpb` | Hỏi địa chỉ server và token; chưa kiểm lại với 1.0.0; xem [desktop/README.md](desktop/README.md) |

Ghi chú viết từ agent này hiện ở phiên của agent khác trên cùng repo. Phần nào mỗi agent tự động được, phần nào không: xem [docs/usage.vi.md](docs/usage.vi.md).

## Tool MCP

Endpoint `/mcp` (Streamable HTTP), `Authorization: Bearer <token>`.

| Tool | Mục đích |
|---|---|
| `hub` | Tool đọc cần gọi trước. `mode`: `find`, `symbol`, `impact`, `changes`, `recall`, `get`, `feature`, `overview`. Kết quả có nguồn và `staleness` so với `head`; có `more.cursor` thì gọi tiếp trang sau |
| `fast_search` | Tra cứu diện rộng, mở rộng seed trên đồ thị code (`depth` 0–2) |
| `hub_note` | Ghi chú cuối phiên (dev/admin) |
| `hub_submit` | Nộp index code, ghi chú phiên hoặc mục tri thức (dev/admin) |
| `hub_submit_document` | Nộp tài liệu đặc tả (.md, .txt, .docx, .pdf, tối đa 10 MB) |

Các tool đọc riêng lẻ đời cũ vẫn chạy cho client cũ. Mọi dữ liệu hub nhận theo một định dạng có phiên bản: [docs/data-format.md](docs/data-format.md).

Plugin Claude Code thêm các tool cục bộ của hộp output (`hub_exec`, `hub_batch`, `hub_fetch`, `hub_index`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge`). Kho output nằm ở `~/.config/ctxhub/sandbox/`, không lên server. Tắt hộp bằng `CTXHUB_SANDBOX=0` hoặc `"sandbox": false` trong `ctxhub.json`; hộp cũng tự tắt khi plugin context-mode đang bật.

## Vai trò

| Vai | Được làm |
|---|---|
| `ba` | Mọi tool đọc; nộp tài liệu đặc tả. Câu trả lời dùng ngôn ngữ nghiệp vụ |
| `dev` | Như `ba`, thêm nộp index, ghi chú và tri thức |
| `admin` | Như `dev`; quản lý user và project bằng `ctxhub admin` trên server |

## Dữ liệu, sao lưu và chuyển đổi

- Mọi dữ liệu nằm dưới `$CTXHUB_DATA` (mặc định `./data`): `hub.sqlite` và các file đã nộp.
- `ctxhub admin backup <file.tar.gz>` chụp bản nhất quán khi server đang chạy; `ctxhub admin restore <file.tar.gz>` khôi phục trên máy mới và cấp token mới cho chủ hub.
- Từ hub Bun cũ (plugin 0.6, tag `v0.6.0-bun`): dừng server Bun, chạy `ctxhub admin backup`, rồi `ctxhub admin migrate`.
- Lệnh admin khác: `user list|revoke`, `project add`, `repo list`, `submission list|delete`, `candidate list|accept|reject`, `log scrub`, `stats`. Chạy `ctxhub admin` để xem đủ.

## Bảo mật

- `ctxhub index` che secret (khóa, token, mật khẩu, chuỗi kết nối) trước khi ghi index; server quét lại mọi thứ được nộp và từ chối bằng `422 secret_found` nếu còn sót.
- Token của user chỉ lưu dạng hash; thu hồi bằng `ctxhub admin user revoke`. Log tool ghi kích thước payload, không ghi nội dung.
- Hub không gọi hệ thống ngoài (GitLab, Jira, Drive, ...), chỉ giữ những gì được nộp.
- `hub_exec` và `hub_batch` chạy mã tùy ý trên máy bạn. Claude Code hỏi xác nhận mỗi lần gọi; luật Bash deny/ask trong settings chỉ được kiểm tốt nhất có thể (theo từng đoạn shell, không kiểm bên trong JS/TS), và ở chế độ bypass không bảo vệ hoàn toàn. `hub_fetch` từ chối địa chỉ nội bộ trừ khi được cho phép trong `fetch_allow`.

Báo lỗ hổng bảo mật riêng (security advisory của GitHub trên repo này), đừng mở issue công khai.

## Tài liệu

- [docs/usage.vi.md](docs/usage.vi.md): hướng dẫn dùng đầy đủ (các trường hợp ghi danh, worktree, thư mục không phải git, phiên nhiều repo, mục tri thức, chi tiết Codex và Antigravity)
- [docs/data-format.md](docs/data-format.md): định dạng dữ liệu có phiên bản
- [docs/hook-contract.md](docs/hook-contract.md): hợp đồng hook đã kiểm chứng của Claude Code, Codex và Antigravity
- [AGENTS.md](AGENTS.md): kiến trúc và quy ước cho người đóng góp và agent

## Phát triển

```bash
cd hub
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
# kiểm tra TypeScript và bench (cần Bun) chạy với binary đã build:
CTXHUB_BIN=hub/target/release/ctxhub bun test     # ở thư mục gốc repo
```

Workspace có sáu crate: `core` (kiểu chung, cấu hình, che secret, định dạng index), `index` (parse, dựng index), `store` (SQLite, truy vấn), `server` (axum, REST và MCP), `plugin` (hook, cầu nối MCP, hộp output, bộ cài) và `ctxhub` (binary).
Rất hoan nghênh issue và pull request, kể cả bản dịch thông báo và tài liệu sang ngôn ngữ khác.

## Giấy phép

[Apache License 2.0](LICENSE).
