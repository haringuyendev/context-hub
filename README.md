<p align="right"><b>English</b> · <a href="README.vi.md">Tiếng Việt</a></p>

<p align="center">
  <a href="https://m8ven.ai/mcp/haringuyendev-context-hub-tt2x6s?s=readme"><img alt="M8ven Score" src="https://m8ven.ai/badge/mcp/haringuyendev-context-hub-tt2x6s?v=0a58af48baf556daabf376199a71256a"></a>
</p>

<h1 align="center">Context Hub</h1>

<p align="center">
  <b>Long-term memory for your coding agents, and ~97% fewer bytes in their context.</b><br>
  Self-hosted. Any repo, any language. Claude Code, Codex, Antigravity and Claude Desktop over MCP.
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
    <img alt="Measured on a real hub, Nov 20 to Dec 1: 3,401 tool calls drew on 186.2 MB of source data but sent only 5.8 MB to the agent, 96.9% less, about 47M tokens kept out of context." src="docs/assets/token-savings-light.svg" width="880">
  </picture>
</p>

Every new agent session starts from zero. It greps the repo again, reads the same long files again, pastes whole test logs into its context, and forgets what yesterday's session decided. You pay for all of it in tokens, time and repeated mistakes.

**Context Hub is the memory layer underneath your agents.** It indexes your repositories, remembers what each session did and decided, and hands every agent only the part it needs, with sources.

## Why Context Hub

**Long-term memory across sessions and agents**
- At the end of a turn the agent writes a short work note: doing, done, decisions, tried and dropped, next step. The next session starts with it, on any agent and any machine.
- Decisions, conventions, facts and guides live as versioned **knowledge items**. They show up by themselves when an agent opens a file they reference.
- After a context compaction, `hub_resume` restores the session in 2 KB.

**Far fewer tokens**
- Every answer is capped (4 KB per reply, 8 KB for `get` and `recall`) and pages with a cursor instead of dumping everything.
- Builds, test runs, raw fetches and big files run in a local **output sandbox**: the full output stays on your machine, and the agent sees only the lines that matter.
- Context arrives through hooks (repo state, notes, related symbols), so the agent doesn't burn turns searching for it.

**Answers with sources, over any codebase**
- 16 languages via tree-sitter: C#, TypeScript/TSX, JavaScript, Python, Java, Rust, Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash.
- One `hub` tool answers find, symbol, impact, changes, recall, feature and overview questions with repo, file, line and commit, and says when the index is behind your `HEAD`.
- `fast_search` does wide lookups over a code graph. A project-wide search across 23 repos typically answers in 0.1–0.3 s.

**Yours to run**
- One Rust binary, `ctxhub`: server, indexer, editor hooks, MCP bridge and installers.
- SQLite storage, no external services. Secrets are redacted before anything leaves your machine.

## Measured, not estimated

The chart above comes straight from the hub's own usage log (`hub_stats`) on one personal hub during real work, not a benchmark. For each tool call the hub records how many bytes the answer was drawn from and how many it sent to the agent; payloads are never logged.

| Nov 20 – Dec 1 | |
|---|---|
| Tool calls | 3,401 |
| Source data behind the answers | 186.2 MB |
| Sent to the agent | 5.8 MB |
| Reduction | **96.9%** (~47M tokens at ≈4 bytes/token) |

<details>
<summary>Per-day numbers</summary>

| Day | Tool calls | Source data (MB) | Sent to agent (MB) | Saved |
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
| **Total** | **3401** | **186.21** | **5.81** | **96.9%** |

Quiet days can go negative: the hub's own short notices (for example, why a command was redirected to the sandbox) count as sent bytes with no source behind them.
</details>

In an 8-question benchmark of real tasks, the hub alone cost the same as or less than the hub plus the context-mode plugin. To chart your own hub: `bun scripts/token-chart.ts [path/to/hub.sqlite]`.

> **Status:** 1.0.0. CLI messages, MCP tool descriptions and the agents' answering instructions are currently in **Vietnamese**. Translating them is a welcome contribution.

## How it works

```
 Your machine                     Hub server                          Agents
┌────────────────────┐ submit  ┌──────────────────────────┐   MCP    ┌──────────────────┐
│ your repos         │───────▶ │ ctxhub serve (Rust)      │ ◀─────── │ Claude Code      │
│ ctxhub index       │ index   │ /api/*  (hooks, submit)  │  /mcp    │ Codex · agy      │
│ (secrets redacted) │ .json.gz│ /mcp    (token per user) │  bearer  │ Claude Desktop   │
│ editor hooks       │ notes   │ $CTXHUB_DATA/hub.sqlite  │          │ answers + sources│
└────────────────────┘         └──────────────────────────┘          └──────────────────┘
```

1. **Index.** `ctxhub index` parses each repo into symbols, calls, HTTP endpoints and handlers, entities, commit history and docs, and submits a compressed index. A `post-commit` hook keeps it current, and a session that finds the index behind `HEAD` re-indexes in the background.
2. **Remember.** Editor hooks record what the agent read and changed; work notes and knowledge items are stored on the hub.
3. **Serve.** Agents ask through MCP and get capped answers with repo, file, line and commit. In Claude Code, the plugin also runs the output sandbox and the session hooks.

Repos that declare the `his-server` preset (C# server projects) get the deepest treatment (endpoint → handler → entity flows); every other repo is indexed the `generic` way. A community graph (Louvain) is built for broad exploration; a Graphify `graph.json` (v1) can be loaded instead with `--graph-json`.

## See it in action

A reproducible 90-second demo storyboard and recording checklist are in [docs/demo-script.md](docs/demo-script.md). The community launch kit is in [docs/launch-kit.md](docs/launch-kit.md).

## Quick start: a hub on your own machine

Needs Rust 1.90+ and git. Prebuilt binaries will be attached to tagged GitHub releases; until the first release is published, build from source.

```bash
git clone https://github.com/haringuyendev/context-hub.git && cd context-hub

# 1. build, then copy the binary to plugin/bin/ctxhub and ~/.local/bin/ctxhub
(cd hub && cargo build --release) && hub/target/release/ctxhub install plugin
export PATH="$HOME/.local/bin:$PATH"

# 2. create the local hub: database, an admin user, ~/.config/ctxhub/{config.json,token}
export CTXHUB_DATA="$HOME/.ctxhub/data"   # where the hub keeps its data (default ./data); admin commands read it too
ctxhub admin init --owner <your-name>

# 3. start the server in another terminal (same CTXHUB_DATA), then enroll your repos;
#    the project is created on first use
HOST=127.0.0.1 PORT=7777 ctxhub serve
ctxhub index enroll --project <slug> --all <folder-with-your-repos> --git-hooks

# 4. install the Claude Code plugin
claude plugin marketplace add "$PWD"
claude plugin install context-hub@context-hub
```

Open Claude Code in an enrolled repo. The session begins with a short Context Hub block (latest notes, active knowledge, index freshness). Later on you don't need to keep the server running: when a session starts and the local hub is down, the plugin starts `ctxhub serve` on `127.0.0.1` by itself.

`--git-hooks` installs `post-commit`, `post-merge` and `post-rewrite` hooks that re-index and submit in the background; hooks you already have are left untouched. Folders that are not git repos can be enrolled too: `ctxhub index enroll --project <slug> --repo <folder>`.

## Team setup: one shared server

```bash
# on the server (or: docker compose up --build, with ./data mounted at /data)
export CTXHUB_DATA=/srv/ctxhub                # every admin command and serve read it
ctxhub admin project add shop "Shop" --default-branch main
ctxhub admin user add alice --role admin     # each command prints the user's token once
ctxhub admin user add bao   --role dev
ctxhub admin user add chi   --role ba
HOST=0.0.0.0 PORT=7777 ctxhub serve
```

Put the server behind HTTPS. On each developer machine, after `ctxhub install plugin`:

```bash
mkdir -p ~/.config/ctxhub && chmod 700 ~/.config/ctxhub
echo '{"server_url": "https://hub.example.com"}' > ~/.config/ctxhub/config.json
ctxhub index setup --repo <path> --project shop --server https://hub.example.com --token <token>
```

`setup` writes `ctxhub.json` in the repo (no secrets), installs the `post-commit` hook and stores the token in `~/.config/ctxhub/token` with mode 0600. The plugin's MCP bridge reads the server address and token from that folder, so nothing needs to be exported. The `echo` line replaces an existing `config.json`, such as one written by `ctxhub admin init`; edit `server_url` by hand if you also run a local hub. To submit by hand: `ctxhub index submit`.

`ctxhub.json` keys that shape the index: `conventions` is `generic` by default (no naming or layout rule from any one product); `"conventions": "his-server"` selects the preset for the MedViet C# layout. Features need no setting; see [Features](#features). An old `feature_regex` key is ignored.

### Other agents

| Agent | Install | Notes |
|---|---|---|
| Claude Code | `claude plugin install context-hub@context-hub` | Full hook set and the output sandbox |
| Codex CLI | `ctxhub install codex install --codex-home ~/.codex` | 6 hooks, MCP server and a skill; `uninstall` removes only what it added |
| Antigravity CLI (`agy`) | `ctxhub install antigravity install` | Native `agy` plugin; missing hooks are covered by rules and a skill |
| Claude Desktop (BA/PO) | `sh desktop/build.sh` → open `context-hub.mcpb` | Asks for server URL and token; not re-tested with 1.0.0; see [desktop/README.md](desktop/README.md) |

Notes written from one agent show up in the others' sessions on the same repo. What each agent can and cannot automate is listed in [docs/usage.vi.md](docs/usage.vi.md).

## Features

- **What a feature is.** Files that call, extend or use each other, or only share a folder, in any language the indexer parses, clustered and named by the folder most of them sit in, or by a code most of their names share (`M02F00720Controller`, `M02F00720Service` → `M02F00720`). A feature never spans two packages (a folder with `Cargo.toml`, `package.json`, `go.mod`, `pom.xml` and the like); a C# project (`*.csproj`) is no such line, since a solution splits by layer (Api, Core, Tests) and a feature runs across its projects. Test data trees (`fixtures`, `testdata`) join no feature, and a test of another package joins only a feature it links to. Two clusters with one folder name are told apart by a sub-folder a third of their files share, else by the word most of their file names share (`ingest`), else by the file the code ties most to the rest (`store-db`): a new file at the edge of the feature does not rename it, but the name says which file is central, not what the feature does. A shared name counts as a code only with a digit in it (`billing_part0..9` is `billing`); in a folder that says nothing (`src/utils`) the folder still names its files, and a work code wins over other file names (`TK12A_report.py` beside `ISO8601.py` is `tk12a`). A file of a package with no feature of its own stays outside every feature. A folder of a smaller top-level tree does not take a word the main code names its files by: `scripts/hook-probe/sandbox` is `hook-probe-sandbox` when `sandbox_policy.rs` lives in the main tree. Only files with symbols are clustered; a flat repo gets names from its file names. `ctxhub index run` prints the count, the cover and the largest features; `ctxhub index features` lists them all with their main folder and the code files in none, and `ctxhub index features --code <code>` lists the files of one. Both read the local index, with no hub. `ctxhub index run` keeps the feature names of the last local index of the same repo and branch, as the hub does on submit.
- **Where the links come from.** A method call goes to the method of the type its receiver is declared as, in every parsed language: a typed field, parameter or local (`OrderStore store`, `s *OrderStore`, `store: OrderStore`, `OrderStore $store`), or one set to a new value (`new OrderStore()`, `OrderStore()`, `OrderStore.new`, `OrderStore::new()`, `&OrderStore{}`, `NewOrderStore()`), also through `this`/`self` and a field of another type (`s.store.Save()` with the struct in another file). A type written with its package or module (`*billing.Service`, `crate::billing::service::Service`) goes to the type of that package, never to a same-named type beside the caller; an aliased import (`use ... as ShipService`) is left unlinked. So layers that share method names (`save`, `find`) are joined into vertical slices. A receiver whose type is not written or constructed where the call can see it (a call result, a chain through a method, an untyped Python or Ruby argument) is left unlinked, except in Go, Java, Scala and Python, where a call links to the one symbol of that name in the repo, marked as a guess; there a feature leans on its folder. A call by its name alone (`run_cmd()`, `tokens::tokenize()`) links to the one symbol of that name in every language, marked as a guess, but never to a symbol of another language, and a path that names no type or module of the repo (`Vec::new()`, `serde_json::from_str`) is a call out of the repo. A React component used as `<CartList />` is a use of that function.
- **The one name rule.** A file whose name starts with a work code (5+ capitals and digits, with a letter after a digit or five digits: `IAMF40030`, `TK12A`, not `ISO8601`) is that feature even alone. It is the same rule for every language.
- **Tests and routes.** Files under `test`, `tests`, `spec`, `specs` or `testing` folders (or named `*.test.*`, `*_test`, `test_*` and the like) join the feature of the code nearest them and never form one; the feature lists and counts them. The routes the code graph finds (axum, Express, Nest, Spring, FastAPI and the rest) count as the endpoints of the feature their handler is in.
- **On the hub, features hold still.** When the hub receives a new index of a repo, each feature keeps the code it had, and a file keeps its feature unless its links now clearly point to another (1.5 times the weight). A code that names a folder (`core`) is not kept for files outside that folder. So what the hub shows depends on the indexes it has received, not only on the last commit; `ctxhub index run` on one commit always gives the same output, and `ctxhub index submit` prints the names the hub kept (`store-auth is store-text on the hub`).
- **Naming a feature in text.** A code with digits or `-` counts as written. A one-word code (`queries`, `store`) is also an ordinary word: notes and documents count it in backticks or as `feature:queries`; a prompt counts it when the text names one to three codes (`how do orders and payments relate`). A `hub` feature question with a word that is no code goes, in order, to a code or name that is the word, codes that start with it (`plugin` → `plugin-tools`, `plugin-events`), the feature whose file names carry it (`sandbox` → the feature of `sandbox_policy.rs`), codes whose parts are its words; it answers directly when one feature is left, else lists candidates with their file counts.
- **Limits.** A folder repo is indexed up to 20,000 files. Processes per feature (flows traced from each endpoint) are not built: feature mode shows at most 3 existing flows that lie in the feature's files, one per entry, flows that start in code before those that start in a test.
- **Tested languages.** Features and call links are tested in depth on C#, TypeScript and Rust. The other parsed languages work on the same generic rules and are best-effort: in Go a type through an aliased import, in Java and Python a same-named type reached by a plain import, Express routers created with `Router()` imported by name, and code in a folder repo that is not a git repo are left unlinked or unparsed. A layered repo (`web/`, `logic/`, `data/` with no shared file names) is cut into the right vertical slices, but a slice is named by its most linked file's folder and name (`data-itemstable`), not by its entry (`checkout`). `module` on a feature row is the folder area of a cluster feature and the his-server module of a his-server one.

## MCP tools

Endpoint `/mcp` (Streamable HTTP), `Authorization: Bearer <token>`.

| Tool | Purpose |
|---|---|
| `hub` | The read tool to call first. `mode`: `find`, `symbol`, `impact`, `changes`, `recall`, `get`, `feature`, `overview`. Results carry sources and `staleness` against `head`; follow `more.cursor` for the next page |
| `fast_search` | Wide lookup that expands seeds over the code graph (`depth` 0–2) |
| `hub_note` | Write an end-of-session work note (dev/admin) |
| `hub_submit` | Submit a code index, a session note or a knowledge item (dev/admin) |
| `hub_submit_document` | Submit a spec document (.md, .txt, .docx, .pdf, up to 10 MB) |

Older single-purpose read tools are still served for existing clients. All data the hub accepts follows a versioned format: [docs/data-format.md](docs/data-format.md).

The Claude Code plugin adds local tools for the output sandbox (`hub_exec`, `hub_batch`, `hub_fetch`, `hub_index`, `hub_find_output`, `hub_resume`, `hub_stats`, `hub_doctor`, `hub_purge`). Their output store lives in `~/.config/ctxhub/sandbox/` and never goes to the server. Turn the sandbox off with `CTXHUB_SANDBOX=0` or `"sandbox": false` in `ctxhub.json`; it also turns itself off when the context-mode plugin is enabled.

## Roles

| Role | Can |
|---|---|
| `ba` | Every read tool; submit spec documents. Answers use business language |
| `dev` | As `ba`, plus submit indexes, notes and knowledge |
| `admin` | As `dev`; manage users and projects with `ctxhub admin` on the server |

## Data, backup and migration

- Everything lives under `$CTXHUB_DATA` (default `./data`): `hub.sqlite` and submitted files.
- `ctxhub admin backup <file.tar.gz>` takes a consistent snapshot while the server runs; `ctxhub admin restore <file.tar.gz>` brings it back on a new machine and issues the owner a new token.
- Coming from the earlier Bun hub (plugin 0.6, tag `v0.6.0-bun`): stop it, run `ctxhub admin backup`, then `ctxhub admin migrate`.
- Other admin commands: `user list|revoke`, `project add`, `repo list`, `submission list|delete`, `candidate list|accept|reject`, `log scrub`, `stats`. Run `ctxhub admin` for the full list.

## Security

- `ctxhub index` redacts secrets (keys, tokens, passwords, connection strings) before writing the index; the server scans every submission again and rejects it with `422 secret_found` if anything is left.
- User tokens are stored only as hashes; revoke with `ctxhub admin user revoke`. Tool logs record payload sizes, not contents.
- The hub never calls external systems (GitLab, Jira, Drive, ...). It only holds what people submit.
- `hub_exec` and `hub_batch` run arbitrary code on your machine. Claude Code asks for confirmation on each call; Bash deny/ask rules from your settings are checked on a best-effort basis (per shell segment, not inside JS/TS), and in bypass mode they are not a complete guard. `hub_fetch` refuses internal addresses unless allowed in `fetch_allow`.

Please report vulnerabilities privately (a GitHub security advisory on this repository) rather than in a public issue.

## Documentation

- [docs/usage.vi.md](docs/usage.vi.md): full usage reference (enrollment edge cases, worktrees, non-git folders, multi-repo sessions, knowledge items, Codex and Antigravity details) *(Vietnamese)*
- [docs/data-format.md](docs/data-format.md): versioned data format *(Vietnamese)*
- [docs/hook-contract.md](docs/hook-contract.md): verified hook contracts for Claude Code, Codex and Antigravity *(Vietnamese)*
- [AGENTS.md](AGENTS.md): architecture and conventions for contributors and coding agents

## Explore the code graph offline

Build a local index, then export a self-contained HTML map and a Markdown report:

```bash
ctxhub index run
ctxhub index graph export
ctxhub index graph report > GRAPH_REPORT.md
```

Open the `graph.html` that `export` prints in a browser. Select a community, or search across the entire snapshot by symbol name, ID, or source file. The inspector shows file and line, relationship direction, and confidence when available. The map shows a limited number of nodes at once and the sidebar lets you browse the rest.

```bash
ctxhub index graph explain --symbol '<symbol label or ID>'
ctxhub index graph path --from '<entry symbol>' --to '<destination symbol>'
```

`path` finds the fewest hops following edge direction. Add `--undirected` to allow walking an edge in reverse. When a label is shared, use a listed ID. These commands accept `--repo <path>` or `--index <index.json.gz>` and use the discovery graph recorded in that snapshot, including a Graphify graph imported by `index run --graph-json`.

The HTML file contains the snapshot's symbol names, relationships, and source paths and works without a server. Use `export --out <path>` to choose the output file. Export refuses to overwrite an existing file; add `--force` to replace an earlier export. It never writes over the index itself.

## Development

```bash
cd hub
cargo build --release
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
# TypeScript checks and benchmarks (need Bun) run against the built binary:
CTXHUB_BIN=hub/target/release/ctxhub bun test     # from the repo root
```

The workspace has six crates: `core` (shared types, config, redaction, index format), `index` (parsing and index building), `store` (SQLite and queries), `server` (axum, REST and MCP), `plugin` (hooks, MCP bridge, sandbox, installers) and `ctxhub` (the binary).
Issues and pull requests are welcome, including translations of the Vietnamese messages and docs. See [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## License

[Apache License 2.0](LICENSE).
