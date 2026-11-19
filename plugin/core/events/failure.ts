import type { AgentAdapter } from "../adapters.ts";
import { cutBytes, frameBlock, type FrameLine } from "../frame.ts";
import { hub } from "../hub.ts";
import { loadJournal, updateJournal } from "../journal.ts";
import { cachedContext, realPath, rootOfDir } from "../repo.ts";
import { NO_SESSION } from "./session-start.ts";

/** The hub gets this long; later, the failure goes on without a hint. */
export const FAILURE_BUDGET_MS = 150;
/** The whole block, frame included. */
export const FAILURE_BYTES = 1024;
/** The error line sent to the hub is cut here (bytes). */
const ERROR_LINE_BYTES = 300;

/** Lines that only restate that the command failed: nothing a past session can be matched on. */
const GENERIC = /^(exit code:?\s*-?\d+|command (failed|exited|interrupted).*|error|failed|aborted)\.?$/i;

/**
 * The line of a failed command's output that names the error: the last line that reads like an error, else the last
 * line; null when the output only says that the command failed (an exit code, "Command failed").
 */
export function errorLineOf(output: string): string | null {
  const lines = output.split(/\r?\n/).map((l) => l.trim()).filter((l) => l !== "" && !GENERIC.test(l));
  const line = [...lines].reverse().find((l) => /error|lỗi|fail|exception|fatal|cannot|not found|denied|refused/i.test(l)) ?? lines[lines.length - 1];
  return line ? cutBytes(line, ERROR_LINE_BYTES) : null;
}

/** The error line of a shell command that exited non-zero, or null (it passed, was interrupted, left no exit code, or printed nothing specific). */
export function failedError(a: AgentAdapter, input: any): string | null {
  const cmd = a.command?.(input);
  if (!cmd || cmd.exit_code === undefined || cmd.exit_code === 0) return null;
  const out = a.errorText?.(input);
  return out ? errorLineOf(out) : null;
}

type ErrorHint = { lines: string[]; signature: string };

/**
 * After a shell command that exited non-zero with a specific error line, the commands earlier sessions ran right after the same
 * error and that fixed it (at most two). One network call to the hub, held to 150 ms, from the cached repo only (no git); no
 * cached repo, no journal, a line already shown in the session, no match or a slow hub give null. Never touches the agent's command.
 */
export async function onFailure(a: AgentAdapter, input: any, errorLine: string): Promise<string | null> {
  try {
    if (a.toolContext === false) return null;
    const cwd = a.cwd(input);
    if (!cwd) return null;
    const root = rootOfDir(realPath(cwd));
    const ctx = root ? cachedContext(root) : null;
    if (!ctx) return null;
    const sessionId = a.sessionId(input) || NO_SESSION;
    if (!loadJournal(ctx, sessionId)) return null;
    const query = `kind=error&project=${encodeURIComponent(ctx.cfg.project)}&repo=${encodeURIComponent(ctx.cfg.repo)}&error_line=${encodeURIComponent(errorLine)}`;
    const found = await hub<ErrorHint>("GET", `/api/hint?${query}`, undefined, FAILURE_BUDGET_MS);
    if (!found || !Array.isArray(found.lines) || !found.lines.length || typeof found.signature !== "string") return null;
    const key = `action:error:${found.signature}`;
    let fresh = false;
    updateJournal(ctx, sessionId, (j) => {
      if (j.injected.includes(key)) return;
      j.injected.push(key);
      fresh = true;
    });
    if (!fresh) return null;
    const lines: FrameLine[] = [{ label: "tool", text: "Lỗi này từng gặp; lệnh các phiên trước chạy ngay sau đó và lỗi không lặp lại:" }];
    for (const c of found.lines.slice(0, 2)) if (typeof c === "string" && c) lines.push({ label: "tool", text: `- ${c}` });
    if (lines.length === 1) return null;
    return a.context("tool", frameBlock("action", lines, FAILURE_BYTES), input);
  } catch {
    return null;
  }
}
