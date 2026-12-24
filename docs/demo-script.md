# Context Hub demo recording script

Target length: 75–90 seconds. Record a real run; do not add simulated terminal output or fabricated benchmark results.

## Storyboard

### 0:00–0:10 — The problem

Show two separate coding-agent sessions. Narration: “A new coding session usually starts without the decisions and investigation from the previous one. Context Hub keeps that working memory available across sessions and agents.”

### 0:10–0:25 — One local hub

Show the Quick Start commands from the README. Use a clean test machine and a disposable repository; do not show real source code, tokens, personal paths or customer data.

```bash
(cd hub && cargo build --release)
hub/target/release/ctxhub install plugin
export CTXHUB_DATA="$HOME/.ctxhub/data"
ctxhub admin init --owner demo
HOST=127.0.0.1 PORT=7777 ctxhub serve
```

Run the enrollment command in a second terminal using a small public demo repository:

```bash
ctxhub index enroll --project demo --all "$HOME/demo-repos" --git-hooks
```

### 0:25–0:45 — Ask the codebase

Open Claude Code in the enrolled demo repository. Ask a question that requires finding a real symbol or tracing a real feature. Show the `hub` tool call and its source references (repository, file, line and commit).

### 0:45–1:05 — Cross-session continuity

Finish a small task and let the agent save a session note. Start a fresh session (or switch to another configured agent) and ask what was done and what remains. Show the retrieved note and next step. Use only a flow that has been tested on the release candidate.

### 1:05–1:20 — Bounded context

Show a real response with its source references and the output sandbox keeping long command output local. If showing token savings, use the measured README chart and state its scope: one personal hub, Nov 20–Dec 1, 3,401 tool calls, 96.9% fewer bytes sent than the source data read. Do not present this as a universal benchmark.

### 1:20–1:30 — Call to action

Show the repository, installation instructions and release page. Invite developers to try it on a disposable repo, report issues and contribute.

## Capture checklist

- [ ] Record a clean, reproducible setup from the README.
- [ ] Verify the exact commands against the release binary before recording.
- [ ] Use a public demo repository and synthetic notes only.
- [ ] Hide bearer tokens, local usernames, private repository names and environment variables.
- [ ] Capture real MCP tool calls and source citations.
- [ ] Show a fresh session retrieving the previous session's note.
- [ ] Keep the 96.9% claim scoped to the measurement described in the README.
- [ ] Add English captions and a short Vietnamese subtitle track.
- [ ] Link the exact release tag used for the recording.

## Publication assets

Suggested title: “Context Hub — persistent memory and codebase intelligence across coding-agent sessions”.

Suggested thumbnail: two coding-agent sessions connected through one small Context Hub node; use the repository's actual logo/visual identity if available.