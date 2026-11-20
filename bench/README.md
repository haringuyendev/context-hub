# Benchmark runner

Runs the same questions through Claude Code and Codex under three configurations and prints one comparison table.

- `none`: no plugin or MCP server.
- `hub`: only the Context Hub plugin (Claude) or MCP server (Codex).
- `real`: the hub plus the extra plugins or servers you name.

Agents run read-only; Claude Bash calls pass through the git guard (`bench/guard-git.ts`), which refuses anything but read-only git.

## Usage

```
bun bench/run.ts --questions <file> --out <dir> --cwd <dir> [--runs 5] [--warmup 1] [--web-fixture true] [--agents claude,codex] [--configs none,hub,real] \
  [--hub-url <url> --hub-token <token>] [--seed <file>]
  [--hub-plugin <dir>] [--extra-plugins a,b] [--codex-home <dir>] [--hub-server <name>] [--extra-servers a,b]
```

| Flag | Meaning |
|---|---|
| `--questions` | JSON array of `{ "key", "text", "expected"? }`. `expected` lists strings the answer must contain; the score is the share found. Keep the file outside the repository the agents read. |
| `--out` | Output directory. |
| `--cwd` | Repository the agents work in. |
| `--runs` | Counted runs per question, default 5. Runs are interleaved: round 1 runs every question under every configuration, then round 2, so no configuration runs alone while the prompt cache is warm. |
| `--warmup` | Uncounted warm-up runs per configuration (the first question), default 1, before the counted runs. Raw output goes to `raw/<agent>-<config>-warmup.txt`. |
| `--web-fixture` | `true` starts a tiny local Bun server (127.0.0.1, free port) for questions that contain `{{PAGE_URL}}`; without it those questions are skipped. |
| `--agents` | `claude`, `codex` or both (default both). |
| `--configs` | Subset of `none,hub,real` (default all). |
| `--hub-url`, `--hub-token` | Hub base URL and a dev/admin bearer token, used to seed sessions. Runs of a question without `seed` get `CTXHUB_SESSION_LOG=0` in the environment, so the plugin's session log stays off (nothing is recorded or sent to the hub, no handoff packet is injected) and the run neither fills the real log nor sees an earlier run; runs of a seeded question keep the session log on so the seeded handoff is delivered (defaults: env `CTXHUB_URL`, `CTXHUB_TOKEN`). |
| `--seed` | Seed file that replaces the `seed` of every seeded question (see below). |
| `--hub-plugin` | Claude plugin directory of the hub. Required for `hub` and `real` with claude. |
| `--extra-plugins` | Comma-separated Claude plugin directories added in `real`. |
| `--codex-home` | Your Codex home to copy server definitions and `auth.json` from (default `~/.codex`). |
| `--hub-server` | Name of the hub MCP server in the Codex config (default `context-hub`). |
| `--extra-servers` | Comma-separated Codex MCP servers added in `real`. |

## Claude MCP isolation and permissions

Claude runs use `--setting-sources ""` (no user or project settings) but not `--strict-mcp-config`, which would also drop the MCP servers that plugins bring in their `.mcp.json`. Caveat: MCP servers defined at user scope in `~/.claude.json` may still load. To check what a run really had, read the `init` event at the top of its raw output: its `tools` and `mcp_servers` lists show every tool Claude saw. Compare the `none` run with the others.

Headless runs cannot ask for permission, so `--allowedTools` names the MCP tools they may call, as `mcp__plugin_<pluginName>_<serverKey>__<tool>`. The plugin name comes from the plugin directory's `.claude-plugin/plugin.json` and the server keys from its `.mcp.json`. `none` allows none. `hub` allows only the hub read tools (`hub_projects`, `hub_features`, `hub_feature`, `hub_search`, `hub_symbol`, `hub_impact`, `hub_timeline`, `hub_state`, `hub_file`, `hub_get`, `hub`) plus the plugin's local sandbox tools `hub_exec`, `hub_batch`, `hub_index`, `hub_fetch`, `hub_find_output`, `hub_resume`, `hub_stats` and `hub_doctor`; the write tools (`hub_note`, `hub_submit`, `hub_submit_document`) are never allowed. `real` adds `mcp__plugin_<name>_<serverKey>__*` for every server of each extra plugin: all their tools, including any that execute code in their own sandbox (for example context-mode). That is acceptable for the measurement, but it is not read-only.

## Output

- `<out>/raw/<agent>-<config>-<question>-run<N>.txt`: raw agent output of every run.
- `<out>/setup/`: generated Claude settings (`claude-settings.json`, the git guard hook) and one isolated Codex home per configuration (`codex/<config>/`).
- `<out>/report.md`: the table, also printed. One row per agent, configuration and question; each figure is the median over runs with (min-max). Wall time is measured by the runner for both agents. A run with a non-zero exit code or no completed result counts as broken.

`bench/sample-questions.json` holds six questions on `tests/fixtures/mini-his` (no project data). Three need large output: `failing-test-log` (run `bun scripts/run-tests.ts`, a fixture script that prints a 400-line log with one failure), `big-log-line` (`{{BIG_LOG}}` is a 20k-line log generated into `<out>/fixtures/big.log` at setup, not committed) and `local-web-page` (`{{PAGE_URL}}` is a long page served by the local server of `--web-fixture true`; skipped without the flag). `big-log-line` asks for an aggregate (distinct workers, worker with most WARN lines) so one `grep` cannot answer it. The `none` configuration cannot run `bun`, so for the failing-test and web questions it is a no-tool baseline. The total line appends `broken n` when any run of that configuration failed. The report ends with one line per agent and configuration: the median (min-max) over rounds of the cost summed over all questions. Example:

```
bun bench/run.ts --questions bench/sample-questions.json --out /tmp/bench-out --cwd tests/fixtures/mini-his --configs none
```

## Seeded sessions ("continue" questions)

A question may carry `"seed": "<file>"`: a JSON `{ project, repo, branch, head, records }` (records are session records without `seq`/`epoch`, which the bench fills in). Before the question first runs, the bench posts it to `POST /api/session/records` with the bearer token, so the hub already holds a prior session. A relative path resolves against the questions file. If seeding fails (no hub flags, non-2xx reply, any rejected record), the question is not run: its row shows `broken` and `raw/<agent>-<config>-<key>-run1.txt` holds the reason; other questions go on. The hub project named in the seed must exist.

`bench/seeds/continue-mini-his.json` seeds the sample question `continue-prescription` in `bench/sample-continue-questions.json` (kept apart from `sample-questions.json`, whose answer keys need no hub session) and uses only the synthetic `tests/fixtures/mini-his` (`M02F00720Service.cs`). Seeds, questions and answer keys about real (MedViet) repos must stay outside this repository: keep them elsewhere and pass `--questions` and `--seed` pointing there.
