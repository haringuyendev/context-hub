# Context Hub launch kit

Use this kit only after the release workflow has completed successfully and the downloadable assets have been verified.

## Positioning

**Context Hub gives coding agents persistent working memory and source-grounded codebase intelligence across sessions.** It is self-hosted, uses SQLite, and exposes its capabilities through MCP and agent integrations.

Do not position it as a generic “memory MCP”. Lead with the concrete workflow: one session investigates and records; the next session or another agent resumes with the relevant notes, code references and next steps.

## Show HN draft

**Title:** Show HN: Context Hub – persistent memory and codebase intelligence for coding agents

**Body:**

Every new coding-agent session tends to repeat repository discovery and lose the decisions made in earlier sessions. I built Context Hub to keep that working context available across sessions and agents.

It is a self-hosted Rust application with SQLite storage, an MCP endpoint and integrations for coding agents. It indexes repositories, provides symbol/feature/impact lookup with source references, and stores short session notes and durable knowledge so another session can pick up where the last one stopped.

The README includes a measured usage snapshot from one personal hub (not a universal benchmark): 3,401 tool calls drew on 186.2 MB of source data and sent 5.8 MB to the agent between Nov 20 and Dec 1.

I would especially value feedback on first-time installation, MCP interoperability, and whether the cross-session workflow is useful in real projects.

Repository: https://github.com/haringuyendev/context-hub

## Reddit / developer community draft

**Title:** I built a self-hosted memory layer so coding agents can resume work across sessions

**Body:**

I kept running into the same problem: a fresh coding-agent session would re-read the same files and lose the reasoning from yesterday. Context Hub is my attempt to solve that with persistent session notes plus codebase indexing and source-grounded lookup.

It runs locally/self-hosted, stores data in SQLite and exposes MCP tools. I am looking for practical feedback from people using Claude Code, Codex or other MCP-compatible agents. In particular: is the setup clear, and what would stop you using it on a real repository?

Repo: https://github.com/haringuyendev/context-hub

Before posting, adapt the message to each community's rules, disclose that you are the author, and do not cross-post identical promotional content.

## DEV.to article outline

1. The repeated-context problem in multi-session coding agents
2. What Context Hub stores: session notes, durable knowledge and code indexes
3. Architecture: Rust, SQLite, MCP and local output sandbox
4. A real walkthrough: index a repo, ask a source-grounded question, resume in a fresh session
5. What the token-usage snapshot measures—and what it does not
6. Installation friction and lessons from building the first release
7. Open questions and invitation to contribute

## Launch checklist

- [ ] CI green on the exact release commit.
- [ ] Linux x86_64, macOS Intel and Apple Silicon archives exist and download successfully.
- [ ] SHA-256 checksums verify against downloaded archives.
- [ ] `ctxhub --version` reports the expected release version.
- [ ] Fresh-machine installation tested on each supported platform.
- [ ] Claude Code quick start tested; Codex and Antigravity claims checked against actual release behavior.
- [ ] Demo recording shows real behavior and no secrets.
- [ ] README release links and compatibility notes are accurate.
- [ ] Announcements disclose author affiliation and follow each community's rules.
- [ ] Track stars, unique visitors, clones, downloads, issues and first-time contributors weekly.

## Success metrics

Measure adoption, not only stars:

- README visitors to release downloads
- successful first-run installs
- unique users returning within 7 days (if privacy-respecting telemetry is available; do not add invasive tracking for launch)
- issues reporting successful use cases
- external contributors and merged pull requests

Never buy stars, use star exchanges, or ask users to star in return for access.