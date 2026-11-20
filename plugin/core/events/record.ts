import type { AgentAdapter } from "../adapters.ts";
import { errorLineOf } from "../error-line.ts";
import { cut, lastParagraph, recordAtCwd, toRecord, type SessionRecord } from "../session-log.ts";
import { NO_SESSION } from "./session-start.ts";

/**
 * Records what a hook event carries that no other handler keeps: a shell command with its exit code, a context
 * compaction, and (at Stop) the last paragraph of the agent's answer. Runs beside the event's own handler and
 * independently of `eventOf`, so an event the handlers ignore can still be journaled. Silent in an unenrolled folder.
 */
export async function recordSignals(a: AgentAdapter, input: any, atStop = false): Promise<void> {
  const recs: SessionRecord[] = [];
  const cmd = atStop ? null : a.command?.(input);
  if (cmd) {
    const rec = toRecord("command", { text: cmd.command, exit_code: cmd.exit_code });
    // a failed command carries the line that names its error, so a later session can match the same error; the hub masks it
    const line = rec && cmd.exit_code !== undefined && cmd.exit_code !== 0 ? errorLineOf(a.errorText?.(input) ?? "") : null;
    if (rec && line) rec.text = cut(`${rec.text}\n${line}`);
    if (rec) recs.push(rec);
  }
  const summary = atStop ? null : a.compaction?.(input);
  if (summary) recs.push(...[toRecord("compaction", { text: summary })].filter((r) => r !== null));
  const answer = atStop ? a.conclusion?.(input) : null;
  if (answer) recs.push(...[toRecord("conclusion", { text: lastParagraph(answer) })].filter((r) => r !== null));
  await recordAtCwd(a.cwd(input), a.sessionId(input) || NO_SESSION, recs);
}
