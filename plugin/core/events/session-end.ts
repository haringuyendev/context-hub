import { resolve } from "node:path";
import type { AgentAdapter } from "../adapters.ts";
import { loadJournal } from "../journal.ts";
import type { RepoContext } from "../repo.ts";
import { noteRefs, sessionWork, unnoted } from "../work.ts";
import { NO_SESSION } from "./session-start.ts";
import { cleanRefs, collectPendingNote, loadSecrets, markNoted, noteBase, submitNote, touchedRepos, withNoteFields } from "./stop.ts";

const HOOK_FILE = resolve(import.meta.dir, "..", "..", "hooks", "hook.ts");

/** The agent gives a session-end hook about a second, so the work runs in a detached process and the hook returns at once. */
export async function onSessionEnd(a: AgentAdapter, input: any): Promise<null> {
  try {
    const job = Bun.spawn([process.execPath, HOOK_FILE, "--session-end-job", a.cwd(input), a.sessionId(input) || NO_SESSION, a.id], {
      detached: true, stdin: "ignore", stdout: "ignore", stderr: "ignore",
    });
    job.unref();
  } catch { /* no job is no reason to fail a hook */ }
  return null;
}

/**
 * The body of the detached process, for the session folder's repo and every repo the session touched (no cap: there is
 * no hook budget here), each on its own so one failing repo does not stop the others. `agent`: the adapter id the notes carry.
 */
export async function runSessionEndJob(cwd: string, sessionId: string, agent?: string): Promise<void> {
  const repos = await touchedRepos(cwd, sessionId);
  await Promise.all(repos.map((ctx) => endRepo(ctx, sessionId, agent).catch(() => {})));
}

/** Submit the repo's pending note file, then record what is still un-noted as an automatic note. */
async function endRepo(ctx: RepoContext, sessionId: string, agent?: string): Promise<void> {
  const j = loadJournal(ctx, sessionId);
  if (!j) return;
  await collectPendingNote(ctx, j, true, agent);
  const fresh = loadJournal(ctx, sessionId);
  if (!fresh) return;
  const journal = withNoteFields(fresh);
  const work = unnoted(await sessionWork(ctx, journal), journal);
  if (work.files.length === 0 && work.commits.length === 0) return;
  const refs = cleanRefs(await noteRefs(ctx, work), await loadSecrets());
  await submitNote(ctx, { ...noteBase(ctx, journal, work, refs, agent), auto: true });
  markNoted(ctx, journal, work);
}
