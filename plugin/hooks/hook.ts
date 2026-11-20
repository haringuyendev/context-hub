import { ADAPTERS, type AgentAdapter, type CanonicalEvent } from "../core/adapters.ts";
import { onPrompt } from "../core/events/prompt.ts";
import { recordSignals } from "../core/events/record.ts";
import { onSessionEnd, runSessionEndJob } from "../core/events/session-end.ts";
import { onSessionStart, runIndexJob } from "../core/events/session-start.ts";
import { onPostTool, onToolPre } from "../core/events/sandbox.ts";
import { trackSession } from "../core/session-track.ts";

/** Whole-run budget: the hub is down or slow, the hook still ends before the 2 seconds R17 allows. */
const BUDGET_MS = 1700;

const HANDLERS: Partial<Record<CanonicalEvent, (a: AgentAdapter, input: any) => Promise<string | null>>> = {
  session_start: onSessionStart,
  prompt: onPrompt,
  tool: onPostTool,
  tool_pre: onToolPre,
  session_end: onSessionEnd,
};

async function main(): Promise<string | null> {
  const args = process.argv.slice(2);
  const job = args.indexOf("--index-job");
  if (job >= 0) { // the detached process the session-start hook starts
    await runIndexJob(args[job + 1] ?? "", args[job + 2] ?? "");
    return null;
  }
  const endJob = args.indexOf("--session-end-job");
  if (endJob >= 0) { // the detached process the session-end hook starts
    await runSessionEndJob(args[endJob + 1] ?? "", args[endJob + 2] ?? "", args[endJob + 3]);
    return null;
  }
  const agent = args[args.indexOf("--agent") + 1];
  const adapter = agent ? ADAPTERS[agent] : undefined;
  if (!adapter) return null;
  const input = JSON.parse((await Bun.stdin.text()) || "{}");
  const event = adapter.eventOf(input);
  const handler = event ? HANDLERS[event] : undefined;
  // the session log is written beside the handler: commands and compactions are no event of its own, and a failure here costs nothing
  // ...and so is the note of which session is live here, which hub_resume reads
  const [out] = await Promise.all([handler ? handler(adapter, input) : null, recordSignals(adapter, input).catch(() => {}), trackSession(adapter, input, event)]);
  return out;
}

const isJob = process.argv.includes("--index-job") || process.argv.includes("--session-end-job");
try {
  const out = isJob ? await main() : await Promise.race([main(), new Promise<null>((r) => setTimeout(() => r(null), BUDGET_MS))]);
  if (out) await Bun.write(Bun.stdout, out + "\n");
} catch {
  // a hook must never break the session
}
process.exit(0);
