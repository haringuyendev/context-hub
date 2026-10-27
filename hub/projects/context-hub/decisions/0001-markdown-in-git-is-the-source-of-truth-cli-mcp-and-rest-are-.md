---
title: Markdown in git is the source of truth; CLI, MCP and REST are thin views
status: accepted
date: 2026-10-27
author: gina (claude-fable-5-1)
updated: 2026-10-27
---
# 0001. Markdown in git is the source of truth; CLI, MCP and REST are thin views

## Context

Context must be readable by every agent, model, user and machine, including ones with no MCP support and no network. Vendor lock-in and a database-only store would exclude those.

## Decision

Store everything as markdown with YAML frontmatter under hub/ in a git repo. src/store.ts is the only module that touches the filesystem; ctxhub CLI, the MCP server (stdio + Streamable HTTP) and the REST API all call it. Git is the sync layer between machines.

## Alternatives considered

SQLite/Postgres-backed service with API only (excludes offline/filesystem readers, needs migration tooling). Notion/Confluence (not agent-friendly, no diff/versioning, needs vendor auth).

## Consequences

Search is in-memory scoring, fine for hundreds of docs; swap to SQLite FTS5 later. Concurrent edits resolve as ordinary git conflicts.
