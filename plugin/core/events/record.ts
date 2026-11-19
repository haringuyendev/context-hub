import type { AgentAdapter } from "../adapters.ts";
import { lastParagraph, recordAtCwd, toRecord, type SessionRecord } from "../session-log.ts";
import { NO_SESSION } from "./session-start.ts";

/**
 * Records what a hook event carries that no other handler keeps: a shell command with its exit code, a context
 * compaction, and (at Stop) the last paragraph of the agent's answer. Runs beside the event's own handler and
 * independently of `eventOf`, so an event the handlers ignore can still be journaled. Silent in an unenrolled folder.
 */
export async function recordSignals(a: AgentAdapter, input: any, atStop = false): Promise<void> {
  const recs: SessionRecord[] = [];
  const cmd = atStop ? null : a.command?.(input);
  if (cmd) recs.push(...[toRecord("command", { text: cmd.command, exit_code: cmd.exit_code })].filter((r) => r !== null));
  const summary = atStop ? null : a.compaction?.(input);
  if (summary) recs.push(...[toRecord("compaction", { text: summary })].filter((r) => r !== null));
  const answer = atStop ? a.conclusion?.(input) : null;
  if (answer) recs.push(...[toRecord("conclusion", { text: lastParagraph(answer) })].filter((r) => r !== null));
  await recordAtCwd(a.cwd(input), a.sessionId(input) || NO_SESSION, recs);
}
