---
title: Context Hub — state
---
# Current state

## Where we are

- v0.1 scaffolded 2026-10-27: store, CLI, MCP (stdio + HTTP), REST, git sync, templates.
- No git remote yet, so the hub is local only. Pushing to a shared remote (GitLab) is the next step to make it multi-machine.

## In progress

| What | Who | Since | Notes |
|------|-----|-------|-------|
| Decide where the shared remote lives | Hai | 2026-10-27 | GitLab group repo is the likely answer |

## Blockers / open questions

- Auth model for the HTTP server: a single bearer token for now. Per-user tokens later if needed.
- Search is a simple in-memory scorer. Fine up to a few hundred docs; move to SQLite FTS5 if it gets slow.

## Next up

- Push to a remote, clone on a second machine, verify `ctxhub sync` round-trip.
- Register the MCP server in each agent (see README).
- Add the first real MedViet projects.
