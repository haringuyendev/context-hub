<p align="right"><a href="README.md">English</a> · <b>Tiếng Việt</b></p>

<h1 align="center">Context Hub</h1>

<p align="center">
  <b>Trí nhớ dài hạn cho agent lập trình, và ngữ cảnh của agent nhẹ hơn khoảng 97%.</b><br>
  Tự host. Mọi repo, mọi ngôn ngữ. Claude Code, Codex, Antigravity và Claude Desktop qua MCP.
</p>

<p align="center">
  <a href="https://github.com/haringuyendev/context-hub/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/haringuyendev/context-hub?style=social"></a>
  <a href="https://github.com/haringuyendev/context-hub/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/haringuyendev/context-hub/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache%202.0-blue"></a>
  <img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-orange">
  <img alt="MCP" src="https://img.shields.io/badge/protocol-MCP-6a4ce2">
  <img alt="Version" src="https://img.shields.io/badge/version-1.0.0-informational">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/token-savings-dark.svg">
    <img alt="Đo trên hub thật, 20/11 đến 1/12: 3.401 lời gọi tool rút từ 186,2 MB dữ liệu gốc nhưng chỉ gửi 5,8 MB cho agent, ít hơn 96,9%, khoảng 47 triệu token không phải nạp vào ngữ cảnh." src="docs/assets/token-savings-light.svg" width="880">
  </picture>
</p>

Phiên agent nào cũng bắt đầu từ con số không. Nó grep lại repo, đọc lại những file dài cũ, dán nguyên log test vào ngữ cảnh, và quên mất phiên hôm qua đã quyết định gì. Tất cả đều tốn token, tốn thời gian và lặp lại lỗi cũ.

**Context Hub là lớp trí nhớ nằm dưới các agent của bạn.** Nó index các repo, nhớ từng phiên đã làm gì và quyết định gì, rồi chỉ đưa cho agent đúng phần cần, kèm nguồn.

## Vì sao dùng Context Hub

**Trí nhớ dài hạn qua nhiều phiên và nhiều agent**
- Cuối lượt, agent viết một ghi chú ngắn: đang làm, đã xong, quyết định, đã thử rồi bỏ, bước tiếp theo. Phiên sau mở đầu bằng ghi chú đó, ở bất kỳ agent nào, trên bất kỳ máy nào.
- Quyết định, quy ước, sự thật và hướng dẫn được lưu thành **mục tri thức** có phiên bản. Chúng tự hiện khi agent mở file mà mục đó tham chiếu.
- Sau khi ngữ cảnh bị nén, `hub_resume` khôi phục phiên trong 2 KB.

**Ít token hơn hẳn**
- Mỗi câu trả lời có trần (4 KB, riêng `get` và `recall` 8 KB) và lật trang bằng con trỏ, không đổ hết ra một lần.
- Lệnh build, chạy test, tải web thô và file lớn chạy trong **hộp output** cục bộ: output đầy đủ ở lại trên máy, agent chỉ thấy những dòng quan trọng.
- Ngữ cảnh tự đến qua hook (tình trạng repo, ghi chú, symbol liên quan), nên agent không tốn lượt đi tìm.

**Trả lời có nguồn, trên mọi codebase**
- 16 ngôn ngữ qua tree-sitter: C#, TypeScript/TSX, JavaScript, Python, Java, Rust, Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash.
- Một tool `hub` trả lời các câu find, symbol, impact, changes, recall, feature, overview kèm repo, file, dòng, commit, và báo khi index cũ hơn `HEAD` trên máy.
- `fast_search` tra cứu diện rộng trên đồ thị code. Tìm toàn project 23 repo thường trả lời trong 0,1–0,3 giây.

**Bạn tự vận hành**
- Một binary Rust duy nhất, `ctxhub`: server, bộ index, hook cho editor, cầu nối MCP và bộ cài.
- Lưu bằng SQLite, không gọi dịch vụ ngoài. Secret được che trước khi rời máy bạn.

## Số đo thật, không ước lượng

Chart ở trên lấy thẳng từ nhật ký sử dụng của hub (`hub_stats`), trên một hub cá nhân khi làm việc thật, không phải bộ benchmark. Với mỗi lời gọi tool, hub ghi số byte của dữ liệu gốc mà câu trả lời rút ra và số byte đã gửi cho agent; nội dung không bao giờ được ghi.

| 20/11 – 1/12 | |
|---|---|
| Lời gọi tool | 3.401 |
| Dữ liệu gốc phía sau câu trả lời | 186,2 MB |
| Gửi cho agent | 5,8 MB |
| Giảm | **96,9%** (khoảng 47 triệu token, ≈4 byte/token) |

<details>
<summary>Số liệu theo ngày</summary>

| Ngày | Lời gọi tool | Dữ liệu gốc (MB) | Gửi cho agent (MB) | Giảm |
|---|---|---|---|---|
| 2026-11-20 | 561 | 39.70 | 0.90 | 97.7% |
| 2026-11-21 | 1128 | 65.11 | 1.97 | 97.0% |
| 2026-11-22 | 122 | 0.03 | 0.06 | -133.8% |
| 2026-11-23 | 282 | 0.21 | 0.19 | 9.0% |
| 2026-11-24 | 164 | 3.60 | 0.24 | 93.5% |
| 2026-11-25 | 115 | 6.50 | 0.10 | 98.5% |
| 2026-11-26 | 142 | 10.70 | 0.20 | 98.1% |
| 2026-11-27 | 121 | 0.99 | 0.17 | 82.9% |
| 2026-11-28 | 48 | 0.01 | 0.03 | -331.2% |
| 2026-11-29 | 185 | 26.28 | 0.27 | 99.0% |
| 2026-11-30 | 497 | 31.98 | 1.52 | 95.3% |
| 2026-12-01 | 36 | 1.11 | 0.16 | 85.7% |
| **Tổng** | **3401** | **186.21** | **5.81** | **96.9%** |

Ngày ít việc có thể ra số âm: các thông báo ngắn của chính hub (ví dụ vì sao một lệnh được chuyển sang hộp output) được tính là byte đã gửi mà không có dữ liệu gốc phía sau.
</details>

Trong bộ đo 8 câu hỏi trên việc thật, chỉ dùng hub có chi phí ngang hoặc thấp hơn hub kèm plugin context-mode. Vẽ chart cho hub của bạn: `bun scripts/token-chart.ts [đường/dẫn/hub.sqlite]`.

> **Trạng thái:** 1.0.0. Thông báo CLI, mô tả tool MCP và chỉ dẫn trả lời cho agent hiện bằng **tiếng Việt**.

## Cách hoạt động

```
 Máy của bạn                     Server hub                          Agent
┌────────────────────┐  nộp   ┌──────────────────────────┐   MCP    ┌──────────────────┐
│ các repo của bạn   │──────▶ │ ctxhub serve (Rust)      │ ◀─────── │ Claude Code      │
│ ctxhub index       │ index  │ /api/*  (hook, nộp)      │  /mcp    │ Codex · agy      │
│ (che secret)       │ ghi chú│ /mcp    (token theo user)│  bearer  │ Claude Desktop   │
│ hook của editor    │        │ $CTXHUB_DATA/hub.sqlite  │          │ trả lời có nguồn │
└────────────────────┘        └──────────────────────────┘          └──────────────────┘
```

1. **Index.** `ctxhub index` phân tích mỗi repo thành symbol, lời gọi, endpoint HTTP và handler, entity, lịch sử commit, tài liệu, rồi nộp index đã nén. Hook `post-commit` giữ index luôn mới; phiên nào thấy index cũ hơn `HEAD` thì tự index lại ở nền.
2. **Ghi nhớ.** Hook của editor ghi lại agent đã đọc và sửa gì; ghi chú làm việc và mục tri thức được lưu trên hub.
3. **Phục vụ.** Agent hỏi qua MCP và nhận câu trả lời có trần, kèm repo, file, dòng, commit. Trong Claude Code, plugin còn chạy hộp output và các hook của phiên.

Repo khai báo preset `his-server` (dự án server C#) được phân tích sâu nhất (luồng endpoint → handler → entity); repo khác được index theo cách `generic`. Đồ thị cộng đồng (Louvain) dùng cho khám phá diện rộng; có thể nạp `graph.json` (v1) của Graphify thay thế bằng `--graph-json`.

## Bắt đầu nhanh: hub trên chính máy mình

Cần Rust 1.90 trở lên và git. Binary build sẵn sẽ được đính kèm trong GitHub Releases khi phát hành tag; trước bản release đầu tiên, hãy build từ source.

```bash
git clone https://github.com/haringuyendev/context-hub.git && cd context-hub

# 1. build, rồi chép binary vào plugin/bin/ctxhub và ~/.local/bin/ctxhub
(cd hub && cargo build --release) && hub/target/release/ctxhub install plugin
export PATH="$HOME/.local/bin:$PATH"

# 2. tạo hub local: database, user admin, ~/.config/ctxhub/{config.json,token}
export CTXHUB_DATA="$HOME/.ctxhub/data"   # nơi hub giữ dữ liệu (mặc định ./data); lệnh admin cũng đọc biến này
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

Các khóa `ctxhub.json` định hình index: `conventions` mặc định là `generic` (không có quy tắc đặt tên hay bố cục của riêng sản phẩm nào); `"conventions": "his-server"` chọn preset cho bố cục C# của MedViet. Tính năng không cần cấu hình: indexer gom các file gọi, kế thừa hay dùng nhau, hoặc chỉ chung thư mục (mọi ngôn ngữ nó parse), thành cụm và đặt tên theo thư mục, hoặc theo mã chung của tên file (`M02F00720Controller`, `M02F00720Service` → `M02F00720`). Ghi chú và câu hỏi gọi tên tính năng bằng mã hoặc tên mà hub đã biết. Khóa cũ `feature_regex` bị bỏ qua.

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

## Duyệt đồ thị code offline

Tạo index local, rồi xuất bản đồ HTML và báo cáo Markdown:

```bash
ctxhub index run
ctxhub index graph export
ctxhub index graph report > GRAPH_REPORT.md
```

Mở file `graph.html` mà lệnh `export` in ra trong trình duyệt. Chọn một cụm hoặc tìm theo tên symbol, ID hay file nguồn\n\nXem [CONTRIBUTING.md](CONTRIBUTING.md) để biết cách chuẩn bị môi trường và chạy kiểm thử. trong toàn bộ snapshot. Khung chi tiết hiện file, dòng, chiều quan hệ và mức tin cậy nếu có. Bản đồ giới hạn số nút vẽ cùng lúc, còn thanh bên cho phép duyệt hết các nút.

```bash
ctxhub index graph explain --symbol '<tên hoặc ID symbol>'
ctxhub index graph path --from '<symbol đầu>' --to '<symbol đích>'
```

`path` tìm đường ít chặng nhất theo chiều cạnh. Thêm `--undirected` để cho phép đi ngược cạnh. Nếu trùng tên, dùng một ID được liệt kê. Các lệnh nhận `--repo <path>` hoặc `--index <index.json.gz>`, dùng đồ thị trong snapshot đó, kể cả dữ liệu Graphify nhập qua `index run --graph-json`.

File HTML chứa tên symbol, quan hệ và đường dẫn nguồn của snapshot, mở được khi không chạy server. Dùng `export --out <path>` để chọn file đầu ra. Lệnh xuất từ chối ghi đè file có sẵn; thêm `--force` để thay bản xuất cũ. Lệnh không bao giờ ghi đè chính file index.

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
Rất hoan nghênh issue và pull request, kể cả bản dịch thông báo và tài liệu sang ngôn ngữ khác. Xem [CONTRIBUTING.md](CONTRIBUTING.md) để biết cách chuẩn bị môi trường và chạy kiểm thử.

## Giấy phép

[Apache License 2.0](LICENSE).
