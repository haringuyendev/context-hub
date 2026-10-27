---
title: Context Hub
status: active
summary: Shared project context for every agent, model, user and machine. Git-backed markdown exposed via CLI, MCP and REST.
owner: Hai (ai@hq.medviet.vn)
repo: ~/Workspace/context_hub (no remote yet)
stack: [bun, typescript, hono, "@modelcontextprotocol/sdk"]
tags: [infra, agents, knowledge]
created: 2026-10-27
---
# Context Hub

One place where the context of every project lives, so that any agent (Claude, Codex, Gemini, Cursor…), any model, any person, on any machine, can read it and be up to speed in a single call — without asking someone else.

## Goals

- Single source of truth per project: overview, current state, decisions, conventions, glossary, journal.
- Readable by anything: the data is plain markdown in a git repo. `cat` works. No lock-in.
- One-call onboarding: `brief <project>` compiles a token-budgeted context pack.
- Writable by agents: every agent logs what it did and records decisions, so the next one does not repeat the work.
- Works across machines: git is the sync layer; a small HTTP server exposes MCP + REST for remote agents.

## Non-goals

- Replacing Jira / GitLab / design docs. The hub links to them and summarises what an agent must know.
- Storing code or large files.
- Being a chat memory for one person's one session (that is the agent's own memory).

## Key links

- Repo: ~/Workspace/context_hub
- Tracker: —
- Docs: README.md, HUB-PROTOCOL.md in the repo

## People

| Role | Who |
|------|-----|
| Owner | Hai |
