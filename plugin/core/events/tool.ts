import { isAbsolute, relative, resolve, sep } from "node:path";
import type { AgentAdapter } from "../adapters.ts";
import { hub } from "../hub.ts";
import { loadJournal, startJournal, updateJournal } from "../journal.ts";
import { renderFileHint } from "../render.ts";
import { realPath, repoRootOf, resolveRepo, rootOfDir, type RepoContext } from "../repo.ts";
import { markStateShown, markUnknown, recentlyUnknown, touchRepo } from "../session-index.ts";
import type { FileView } from "../types.ts";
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
  const touched = a.tool(input);
  if (!touched) return null;
  const cwd = a.cwd(input);
  const real = realPath(resolve(cwd, touched.path));
  const root = repoRootOf(real);
  if (!root) return null;
  const sessionId = a.sessionId(input) || NO_SESSION;
  const now = new Date();
  if (recentlyUnknown(sessionId, root, now)) return null; // no git and no hub call for a repo the hub just said it does not know
  const ctx = await resolveRepo(root);
  if (!ctx) {
    markUnknown(sessionId, root, now);
    return null;
  }
  const rel = inside(ctx.root, real);
  if (!rel || inside(realPath(ctx.workdir), real)) return null;

  const { first } = touchRepo(sessionId, ctx.root, now);
  if (!loadJournal(ctx, sessionId)) await startJournal(ctx, sessionId);
  // before any hub call: an edit counts even when the hub is down
  const journal = updateJournal(ctx, sessionId, (j) => {
    if (touched.kind === "edit" && !j.edited.includes(rel)) j.edited.push(rel);
  });
  if (!journal) return null;

  const state = first && root !== rootOfDir(cwd) ? await firstTouchState(ctx, sessionId) : null;
  const hint = journal.file_hinted.includes(rel) ? null : await fileHint(ctx, sessionId, rel);
  const parts = [state, hint].filter((p): p is string => p !== null);
  return parts.length ? a.context("tool", parts.join("\n\n")) : null;
}

/** The state block of a repo the session reaches for the first time from another folder. */
async function firstTouchState(ctx: RepoContext, sessionId: string): Promise<string | null> {
  const block = await repoStateBlock(ctx, sessionId);
  if (block) markStateShown(sessionId, ctx.root);
  return block;
}

async function fileHint(ctx: RepoContext, sessionId: string, rel: string): Promise<string | null> {
  const query = `project=${encodeURIComponent(ctx.cfg.project)}&repo=${encodeURIComponent(ctx.cfg.repo)}&path=${encodeURIComponent(rel)}`;
  const file = await hub<FileView>("GET", `/api/file?${query}`);
  if (!file?.notes?.length) return null; // the hint is for work-notes; commits only fill the room they leave
  updateJournal(ctx, sessionId, (j) => { if (!j.file_hinted.includes(rel)) j.file_hinted.push(rel); });
  return renderFileHint(ctx, file);
}
