# Context Hub

Shared project context for **every agent, every model, every user, every machine**. Anyone who can reach the hub understands the project without asking someone else.

```
                 ┌──────────────── hub/ (markdown in git) ────────────────┐
                 │ projects/<slug>/ index · state · conventions · glossary │
                 │                  decisions/ · log/                      │
                 │ org/                                                    │
                 └───────────────────────┬─────────────────────────────────┘
                                         │ src/store.ts
          ┌──────────────┬───────────────┼────────────────┬───────────────┐
      ctxhub CLI     MCP (stdio)    MCP (HTTP /mcp)    REST API      plain files
      humans, shell  local agents   remote agents      any language   cat / grep
```

Design in one sentence: **plain markdown in a git repo is the source of truth**; the CLI, MCP server and REST API are thin, identical views over it. Git is the sync layer between machines.

## Quick start

```bash
bun install
bun src/cli.ts projects                 # list projects
bun src/cli.ts brief context-hub        # the one-call context pack
bun src/cli.ts search "git sync"
bun src/cli.ts new-project emr "MedViet EMR" --summary "..."
bun src/cli.ts log emr "Done: ... Learned: ... Next: ..." --author hai
bun src/cli.ts decide emr "Use Postgres" --context "..." --decision "..."
bun src/cli.ts sync                     # commit + pull --rebase + push
```

Make `ctxhub` global: `ln -s "$PWD/src/cli.ts" ~/.local/bin/ctxhub` (needs bun on PATH).

Env: `CTXHUB_ROOT` (hub dir, default `./hub`), `CTXHUB_AUTHOR` (default author for CLI writes).

## MCP: register in your agent

**Local (stdio)** — Claude Code:

```bash
claude mcp add --scope user context-hub -- bun /Users/<you>/Workspace/context_hub/src/mcp.ts
```

Codex (`~/.codex/config.toml`):

```toml
[mcp_servers.context-hub]
command = "bun"
args = ["/Users/<you>/Workspace/context_hub/src/mcp.ts"]
```

Cursor / Gemini CLI / others: same `command` + `args` in their MCP JSON.

**Remote (Streamable HTTP)** — any machine that can reach the server:

```bash
claude mcp add --transport http context-hub http://hub.internal:7777/mcp --header "Authorization: Bearer $CTXHUB_TOKEN"
```

Tools exposed: `hub_projects`, `hub_brief` (start here), `hub_search`, `hub_get`, `hub_put`, `hub_log`, `hub_decide`, `hub_new_project`, `hub_sync`.

Then tell the agent what to do with them: copy [HUB-PROTOCOL.md](HUB-PROTOCOL.md) into your project's `AGENTS.md` / `CLAUDE.md`, or add one line: *"Before starting, call hub_brief <slug>; at the end, call hub_log."*

## Server (REST + MCP over HTTP)

```bash
CTXHUB_TOKEN=change-me CTXHUB_AUTO_SYNC=1 CTXHUB_PULL_INTERVAL_SEC=60 bun src/server.ts
# or
docker compose up -d
```

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/projects` | list |
| GET | `/projects/:slug/brief?max_chars=&log_days=` | context pack (text) |
| GET | `/search?q=&project=&limit=` | ranked hits |
| GET / PUT | `/docs/<path>` | read / write one doc |
| POST | `/projects/:slug/log` `{text, author}` | journal entry |
| POST | `/projects/:slug/decide` `{title, context, decision, …}` | ADR |
| POST | `/projects` `{slug, title, summary}` | scaffold |
| POST | `/sync` | git sync |
| ALL | `/mcp` | MCP Streamable HTTP |

`CTXHUB_AUTO_SYNC=1` commits and pushes after every write; `CTXHUB_PULL_INTERVAL_SEC` pulls periodically so the server sees edits made elsewhere.

## Multi-machine setup

1. Push this repo to a shared remote (GitLab group recommended).
2. Each machine: clone it, register the MCP server (stdio) pointing at its own clone, run `ctxhub sync` at session end (or let the agent call `hub_sync`).
3. Optionally run one server instance (docker) for agents that cannot clone (CI, cloud agents, phones): they use `/mcp` or REST.

Conflicts are ordinary git conflicts on markdown. `state.md` is the only file that is regularly overwritten; logs and decisions are append-only, so conflicts are rare.

## Content model

See [hub/_schema/README.md](hub/_schema/README.md). Short version: `index.md` (what/why), `state.md` (now), `conventions.md` (rules), `glossary.md`, `decisions/` (ADRs, immutable), `log/` (daily journal, append-only).

## Development

```bash
bun test
```
