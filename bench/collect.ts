// Turns the JSON-lines output of `claude -p --output-format stream-json` and `codex exec --json` into RunStats.
import { decideBash } from "./guard-git";
import type { RunStats } from "./report";

function events(text: string): any[] {
  const out: any[] = [];
  for (const line of text.split("\n")) {
    try {
      const e = JSON.parse(line);
      if (e && typeof e === "object") out.push(e);
    } catch { /* not JSON (stderr noise, blank line) */ }
  }
  return out;
}

const blank = (): RunStats => ({
  wallSeconds: 0, rounds: 0, inputTokens: 0, cachedTokens: 0, outputTokens: 0, cost: 0,
  costKind: "usd", toolCalls: {}, gitDenied: 0, broken: false, answer: "",
});

const DENIAL = /denied|blocked|refus|not allowed|hook|permission/i;
const asText = (content: unknown) => (typeof content === "string" ? content : JSON.stringify(content ?? ""));

/**
 * Claude Code: cost is the reported `total_cost_usd`; input is fresh plus cache-write tokens, cache reads are kept apart.
 * A Bash call that mentions git and comes back denied counts in `gitDenied`; if the guard itself would have
 * allowed that command (read-only git) the run is `broken`, since the guard or the allow-list misfired.
 */
export function parseClaudeStream(text: string): RunStats {
  const stats = blank();
  const bashCommands = new Map<string, string>();
  let result: any = null;
  for (const e of events(text)) {
    if (e.type === "assistant") {
      for (const c of e.message?.content ?? []) {
        if (c.type !== "tool_use") continue;
        stats.toolCalls[c.name] = (stats.toolCalls[c.name] ?? 0) + 1;
        if (c.name === "Bash" && typeof c.input?.command === "string") bashCommands.set(c.id, c.input.command);
      }
    } else if (e.type === "user") {
      for (const c of e.message?.content ?? []) {
        if (c.type !== "tool_result" || !c.is_error) continue;
        const command = bashCommands.get(c.tool_use_id);
        if (command === undefined || !/\bgit\b/.test(command) || !DENIAL.test(asText(c.content))) continue;
        stats.gitDenied++;
        if (decideBash(command).allow) stats.broken = true;
      }
    } else if (e.type === "result") result = e;
  }
  if (!result || result.is_error) {
    stats.broken = true;
  }
  if (result) {
    const u = result.usage ?? {};
    stats.wallSeconds = (result.duration_ms ?? 0) / 1000;
    stats.rounds = result.num_turns ?? 0;
    stats.inputTokens = (u.input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0);
    stats.cachedTokens = u.cache_read_input_tokens ?? 0;
    stats.outputTokens = u.output_tokens ?? 0;
    stats.cost = result.total_cost_usd ?? 0;
    stats.answer = String(result.result ?? "");
  }
  return stats;
}

/**
 * Codex: cost is uncached input plus output tokens (cached input is reported separately and not billed into `cost`).
 * Rounds = `reasoning` plus `agent_message` items. The stream has no clock, so wallSeconds stays 0 for the runner to fill.
 */
export function parseCodexStream(text: string): RunStats {
  const stats: RunStats = { ...blank(), costKind: "tokens" };
  let completed = false;
  for (const e of events(text)) {
    if (e.type === "turn.completed") {
      completed = true;
      const u = e.usage ?? {};
      const cached = u.cached_input_tokens ?? 0;
      stats.inputTokens += (u.input_tokens ?? 0) - cached;
      stats.cachedTokens += cached;
      stats.outputTokens += u.output_tokens ?? 0;
    } else if (e.type === "item.completed" && e.item) {
      const item = e.item;
      if (item.type === "reasoning") stats.rounds++;
      else if (item.type === "agent_message") {
        stats.rounds++;
        stats.answer = String(item.text ?? stats.answer);
      } else if (item.type === "mcp_tool_call" || item.type === "command_execution") {
        const name = item.type === "mcp_tool_call" ? `mcp__${item.server}__${item.tool}` : "command_execution";
        stats.toolCalls[name] = (stats.toolCalls[name] ?? 0) + 1;
      }
    }
  }
  stats.cost = stats.inputTokens + stats.outputTokens;
  stats.broken = !completed;
  return stats;
}
