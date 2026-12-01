<p align="right"><b>English</b> · <a href="README.vi.md">Tiếng Việt</a></p>

# Context Hub

**A shared, self-hosted memory for your codebases and the coding agents working on them.**

Context Hub indexes your repositories (any language), keeps the index, the work notes and the decisions in a single SQLite-backed server, and serves all of it over [MCP](https://modelcontextprotocol.io) to Claude Code, Codex CLI, Antigravity CLI and Claude Desktop. An agent starts each session already knowing what the last session was doing, and can answer questions such as "does checkout apply the discount code before or after tax?" with sources.

It ships as one Rust binary, `ctxhub`: server, indexer, editor hooks, MCP bridge and installers.

> **Status:** 1.0.0. CLI messages, MCP tool descriptions and the agents' answering instructions are currently in **Vietnamese**. Translating them is a welcome contribution.

```
 Your machine                     Hub server                          Agents       
┌────────────────────┐ submit  ┌──────────────────────────┐   MCP    ┌──────────────────┐
│ your repos         │───────▶ │ ctxhub serve (Rust)      │ ◀─────── │ Claude Code      │
│ ctxhub index       │ index   │ /api/*  (hooks, submit)  │  /mcp    │ Codex · agy      │
│ (secrets redacted) │ .json.gz│ /mcp    (token per user) │  bearer  │ Claude Desktop   │
│ editor hooks       │ notes   │ $CTXHUB_DATA/hub.sqlite  │          │ answers + sources│
└────────────────────┘         └──────────────────────────┘          └──────────────────┘
```

## What it does

- **Code index.** `ctxhub index` parses 16 languages with tree-sitter (C#, TypeScript/TSX, JavaScript, Python, Java, Rust, Go, Kotlin, PHP, Ruby, C, C++, Swift, Scala, Bash) and collects symbols, calls, HTTP endpoints and handlers, entities, features, commit history and docs into `index.json.gz`. Repos that declare the `his-server` preset (C# server projects) get the deepest treatment (feature codes, endpoint → handler → entity flows); every other repo is indexed the `generic` way. A community graph (Louvain) is built for broad exploration; a Graphify `graph.json` (v1) can be loaded instead with `--graph-json`.
- **Session memory.** Editor hooks record which files an agent read and edited. When a turn ends with unrecorded work, the agent is asked to write a short work note (doing, done, decisions, tried and dropped, next step); the next session, on any agent, starts with that note.
- **Knowledge items.** Decisions, conventions, facts and guides that stay true across sessions, with versions, supersession and retirement. They surface automatically when an agent opens a file they reference.
- **Answers with sources.** One read tool, `hub`, answers find / symbol / impact / changes / recall / get / feature / overview questions with repo, file, line and commit, plus a staleness marker against your local `HEAD`. `fast_search` does wide, graph-expanded lookups.
- **Output sandbox (Claude Code).** Builds, test runs, raw fetches and large data reads are routed to local tools that store the full output on your machine and return only the relevant part, keeping the agent's context small.
- **Token savings.** Agents get the part they need, not the whole pile (details in [Saving tokens](#saving-tokens)).
- **Roles.** `ba`, `dev`, `admin`. BAs get answers in business language with file names only in the sources section.

## Saving tokens

The hub hands the agent the part it needs, instead of letting it grep, read long files or pour whole logs into its context.

- **Capped answers.** Every read tool replies within 4,096 bytes (`get` and `recall` 8,192; `fast_search` 6,144). The rest comes through a `more` cursor, and items are never cut in the middle.
- **Context arrives on its own.**
  - At session start the hooks inject the repo's state: which commit is indexed, unfinished work notes, active knowledge, and the handoff packet from the last session.
  - Opening a file or typing a prompt brings up related symbols, notes and knowledge, so the agent doesn't have to search for them.
- **Fewer calls.** One `hub` tool with modes. `feature` and `overview` return endpoints, handlers, tables, flows and impact in a single answer, instead of a chain of calls or greps.
- **Output sandbox (Claude Code).**
  - Builds and test runs, inline `curl`/`wget`, and reads of data files over 16 KB are intercepted and routed to `hub_exec` / `hub_batch`.
  - The full output stays on your machine (`~/.config/ctxhub/sandbox/`). The agent gets only the relevant part, and a failing command comes with an excerpt of its error lines.
  - Third-party MCP tool output over 4 KB is replaced with a pointer.
  - Look things up again with `hub_find_output`. After context compaction, `hub_resume` restores the session within 2,048 bytes.
- **Measured.** `hub_stats` (the `stats` skill) shows bytes served against source bytes.

Measured on a personal hub, 2,505 calls from 2026-11-20 to 2026-12-01: agents received 5.1 MB instead of the 186 MB of source data the answers were drawn from, a 97.3% reduction. In an 8-question benchmark, the hub alone cost the same as or less than the hub plus the context-mode plugin.

## Quick start: a hub on your own machine

Needs Rust 1.89+ and git. There are no prebuilt binaries yet.

```bash
git clone https://github.com/haringuyendev/context-hub.git && cd context-hub

# 1. build, then copy the binary to plugin/bin/ctxhub and ~/.local/bin/ctxhub
(cd hub && cargo build --release) && hub/target/release/ctxhub install plugin
export PATH="$HOME/.local/bin:$PATH"

# 2. create the local hub: database, an admin user, ~/.config/ctxhub/{config.json,token}
export CTXHUB_DATA="$HOME/.ctxhub"   # where the hub keeps its data (default ./data); admin commands read it too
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

`ctxhub.json` keys that shape the index: `conventions` is `generic` by default (no naming or layout rule from any one product); `"conventions": "his-server"` selects the preset for the MedViet C# layout. `feature_regex` is the pattern of feature codes in your tickets and code; `""` (the default) turns feature codes off, and only the `his-server` preset sets the MedViet code pattern.

### Other agents

| Agent | Install | Notes |
|---|---|---|
| Claude Code | `claude plugin install context-hub@context-hub` | Full hook set and the output sandbox |
| Codex CLI | `ctxhub install codex install --codex-home ~/.codex` | 6 hooks, MCP server and a skill; `uninstall` removes only what it added |
| Antigravity CLI (`agy`) | `ctxhub install antigravity install` | Native `agy` plugin; missing hooks are covered by rules and a skill |
| Claude Desktop (BA/PO) | `sh desktop/build.sh` → open `context-hub.mcpb` | Asks for server URL and token; not re-tested with 1.0.0; see [desktop/README.md](desktop/README.md) |

Notes written from one agent show up in the others' sessions on the same repo. What each agent can and cannot automate is listed in [docs/usage.vi.md](docs/usage.vi.md).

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
Issues and pull requests are welcome, including translations of the Vietnamese messages and docs.

## License

[Apache License 2.0](LICENSE).
