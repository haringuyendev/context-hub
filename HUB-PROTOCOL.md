# How agents use the Context Hub

You are reading this because you are an AI agent (any model, any tool) working on a project that keeps its shared context in this hub. Follow this protocol so every other agent and person stays in sync.

## 1. Start of a session: read

1. `hub_projects` (or `ctxhub projects`) if you do not know the project slug.
2. `hub_brief <project>` (or `ctxhub brief <project>`). This one call gives you: overview, current state, all decisions, conventions, the last 3 days of log. Read all of it before doing anything.
3. `hub_search` / `hub_get` for anything deeper. Decisions are in `projects/<slug>/decisions/`.

Treat the hub as authoritative over your own assumptions. If the code contradicts the hub, say so and fix the hub.

## 2. During work: respect it

- Follow `conventions.md`. Do not relitigate accepted decisions; if one must change, record a new superseding decision with `hub_decide`.
- When you make a choice that future agents must respect (library, pattern, data shape, process), record it immediately with `hub_decide`: context, decision, alternatives, consequences.

## 3. End of a session: write

1. `hub_log <project>` with a short entry: **done / learned / next / blockers**. Facts, file paths, links. Identify yourself as author, e.g. `claude-fable-5-1 (gina)` or `codex (nova)`.
2. If the situation changed, update `state.md` with `hub_put` (read it first with `hub_get`, then write the whole file). Keep it short and current.
3. `hub_sync` (or `ctxhub sync`) so other machines receive it. Servers with `CTXHUB_AUTO_SYNC=1` do this for you.

## Writing style

- Write for a reader with zero context: full names, absolute dates, links, file paths.
- One idea per line. No "as discussed", no "the usual way".
- Vietnamese or English both fine; be consistent within a file.

## Interfaces

| You have…                      | Use                                                      |
|--------------------------------|----------------------------------------------------------|
| MCP support (Claude Code, Codex, Cursor, Gemini CLI, …) | the `context-hub` MCP server: tools `hub_brief`, `hub_search`, `hub_get`, `hub_put`, `hub_log`, `hub_decide`, `hub_projects`, `hub_sync` |
| a shell                        | `ctxhub …` (same commands)                               |
| only HTTP                      | REST at `$CTXHUB_URL` with `Authorization: Bearer …`     |
| nothing but a filesystem       | read the markdown under `hub/` directly                  |
