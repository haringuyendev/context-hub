import { isAbsolute, relative, resolve, sep } from "node:path";
import type { AgentAdapter, ToolTouch } from "../adapters.ts";
import { hub } from "../hub.ts";
import { loadJournal, startJournal, updateJournal, type Journal } from "../journal.ts";
import { renderFileHint } from "../render.ts";
import { realPath, repoRootOf, resolveRepoAnswer, rootOfDir, type RepoContext } from "../repo.ts";
import { stageRecords, toRecord } from "../session-log.ts";
import { claimStateAttempt, markStateShown, markUnknown, recentlyUnknown, touchRepo } from "../session-index.ts";
import type { FileView } from "../types.ts";
import { failedError, onFailure } from "./failure.ts";
import { onSearch } from "./search.ts";
import { NO_SESSION, repoStateBlock } from "./session-start.ts";

/** `path` relative to `base` with `/` separators; null when it is `base` itself or lies outside it. */
function inside(base: string, path: string): string | null {
  const rel = relative(base, path);
  if (rel === "" || rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel)) return null;
  return rel.split(sep).join("/");
}

/**
 * Records edits in the journal of the repo that holds the file (not of the session folder) and, the first time a file
 * is touched in the session, shows what the hub knows about it. The first touch of a repo other than the session
 * folder's also shows that repo's state block, as a session start there would.
 */
export async function onTool(a: AgentAdapter, input: any): Promise<string | null> {
  const touches = a.tools ? a.tools(input) : [a.tool(input)].filter((t): t is ToolTouch => t !== null);
  if (!touches.length) {
    const error = failedError(a, input); // a command that failed with a specific error: fixes earlier sessions found (the event's one hub call)
    if (error) return onFailure(a, input, error);
    return a.search?.(input) ? onSearch(a, input) : null; // the agent's own search: index lines for the name
  }
  const cwd = a.cwd(input);
  const sessionId = a.sessionId(input) || NO_SESSION;
  const now = new Date();
  const answers = new Map<string, Promise<RepoContext | null>>(); // one hub question per repo per event
  const recorded: Recorded[] = [];
  // first every path is journaled, then the hub is asked for context: a slow hint never costs a later file's edit
  for (const touched of touches) {
    const r = await record(touched, cwd, sessionId, now, answers);
    if (r) recorded.push(r);
  }
  if (a.toolContext === false) return null; // no way to hand context to the model from here: the edit and the touch are all this event does
  const parts: string[] = [];
  for (const [i, { ctx, root, rel, journal }] of recorded.entries()) {
    // later paths of one event add context only while it stays short; what is skipped is not marked, it comes next time
    if (i > 0 && Buffer.byteLength(parts.join("\n\n")) >= MORE_PATHS_CONTEXT_BYTES) break;
    // the session folder's own repo had its block at session start; another repo's comes until one fetch succeeds
    const due = root !== rootOfDir(cwd) && claimStateAttempt(sessionId, ctx.root, now);
    const state = due ? await firstTouchState(ctx, sessionId) : null;
    const hint = journal.file_hinted.includes(rel) ? null : await fileHint(ctx, sessionId, rel);
    parts.push(...[state, hint].filter((p): p is string => p !== null));
  }
  return parts.length ? a.context("tool", parts.join("\n\n"), input) : null;
}

/** Above this, a tool event that touched several paths fetches no context for its remaining paths. */
const MORE_PATHS_CONTEXT_BYTES = 2048;

type Recorded = { ctx: RepoContext; root: string; rel: string; journal: Journal };

/** Journals one touched path in the repo that holds it; null when no enrolled repo holds it. */
async function record(
  touched: ToolTouch, cwd: string, sessionId: string, now: Date, answers: Map<string, Promise<RepoContext | null>>,
): Promise<Recorded | null> {
  const real = realPath(resolve(cwd, touched.path));
  const root = repoRootOf(real);
  if (!root) return null;
  if (recentlyUnknown(sessionId, root, now)) return null; // no git and no hub call for a repo the hub just said it does not know
  if (!answers.has(root)) {
    answers.set(root, resolveRepoAnswer(root).then(({ ctx, unknown }) => {
      if (!ctx && unknown) markUnknown(sessionId, root, now); // a hub that did not answer silences nothing
      return ctx;
    }));
  }
  const ctx = await answers.get(root)!;
  if (!ctx) return null;
  const rel = inside(ctx.root, real);
  if (!rel || inside(realPath(ctx.workdir), real)) return null;

  touchRepo(sessionId, ctx.root, now);
  if (!loadJournal(ctx, sessionId)) await startJournal(ctx, sessionId);
  // before any hub call: an edit counts even when the hub is down
  const journal = updateJournal(ctx, sessionId, (j) => {
    if (touched.kind === "edit" && !j.edited.includes(rel)) j.edited.push(rel);
    const edit = touched.kind === "edit" ? toRecord("edit", { file: rel, line: touched.line, end_line: touched.end_line }) : null;
    if (edit) stageRecords(j, [edit]); // the file and line range only, never what changed
  });
  return journal ? { ctx, root, rel, journal } : null;
}

/** The state block of a repo the session reaches for the first time from another folder. */
async function firstTouchState(ctx: RepoContext, sessionId: string): Promise<string | null> {
  const block = await repoStateBlock(ctx, sessionId);
  if (block) markStateShown(sessionId, ctx.root);
  return block;
}

/** The one decision or check-command line asks no more than this; the file view keeps its own timeout. */
const ACTION_LINE_BUDGET_MS = 150;

async function fileHint(ctx: RepoContext, sessionId: string, rel: string): Promise<string | null> {
  const query = `project=${encodeURIComponent(ctx.cfg.project)}&repo=${encodeURIComponent(ctx.cfg.repo)}&path=${encodeURIComponent(rel)}`;
  // the line is asked beside the file view, not after it: a hub that answers the view in time answers the line in time
  const [file, action] = await Promise.all([
    hub<FileView>("GET", `/api/file?${query}`),
    hub<{ line?: unknown }>("GET", `/api/hint?kind=file&${query}`, undefined, ACTION_LINE_BUDGET_MS),
  ]);
  const key = `action:file:${rel}`;
  let line = typeof action?.line === "string" && action.line ? action.line : null;
  if (line && loadJournal(ctx, sessionId)?.injected.includes(key)) line = null; // once per session
  if (line && file?.knowledge?.some((k) => line!.includes(k.title))) line = null; // the file view already says it
  // the hint is for work notes and knowledge items; commits only fill the room they leave
  const hasView = !!(file?.notes?.length || file?.knowledge?.length);
  if (!hasView && !line) return null;
  updateJournal(ctx, sessionId, (j) => {
    if (!j.file_hinted.includes(rel)) j.file_hinted.push(rel);
    if (line && !j.injected.includes(key)) j.injected.push(key);
  });
  const view: FileView = hasView ? file! : { path: rel, notes: [], commits: [], features: file?.features ?? [], symbols: [] };
  return renderFileHint(ctx, view, line ?? undefined);
}
