---
title: Context Hub — conventions
---
# Conventions

## Code

- Bun + TypeScript, no build step. `src/store.ts` is the only place that touches the filesystem; CLI, MCP and REST are thin wrappers over it.
- Keep the tool surface small. A new capability goes into store.ts first, then is exposed in all three interfaces.

## Writing to the hub

- `state.md` is overwritten and kept current. `log/` is append-only.
- Every write names its author (user name or agent name + model), so history is attributable.
- Decisions are never edited after acceptance; add a new one that supersedes.

## Testing / verification

- `bun test` must pass. Tests run against a temp hub (`CTXHUB_ROOT`), never the real one.

## Things that always go wrong (read this)

- `python` and `timeout` are not installed on this Mac. Use `bun`/`node` and `hcom listen N` instead.
