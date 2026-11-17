import { existsSync, realpathSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import type { AgentAdapter } from "../adapters.ts";
import { hub } from "../hub.ts";
import { loadJournal, startJournal, updateJournal } from "../journal.ts";
import { renderFileHint } from "../render.ts";
import { resolveRepo } from "../repo.ts";
import type { FileView } from "../types.ts";
import { NO_SESSION } from "./session-start.ts";

/** The real path of `p`; for a file or directories that are gone, the real path of the nearest existing parent plus the rest. */
function realPath(p: string): string {
  try { return realpathSync.native(p); } catch { /* deleted, or not there yet */ }
  const parent = dirname(p);
  return parent === p ? p : join(realPath(parent), basename(p));
}

/** `path` relative to `base` with `/` separators; null when it is `base` itself or lies outside it. */
function inside(base: string, path: string): string | null {
  const rel = relative(base, path);
  if (rel === "" || rel === ".." || rel.startsWith(`..${sep}`) || isAbsolute(rel)) return null;
  return rel.split(sep).join("/");
}

/** Whether a directory between `path` and `root` (root excluded) has a `.git` entry: the file belongs to a nested repo. File system only, no process. */
function inNestedRepo(root: string, path: string): boolean {
  for (let dir = dirname(path); dir !== root && dir !== dirname(dir); dir = dirname(dir)) {
    if (existsSync(join(dir, ".git"))) return true;
  }
  return false;
}

/** Records edits in the journal and, the first time a file is touched in the session, shows what the hub knows about it. */
export async function onTool(a: AgentAdapter, input: any): Promise<string | null> {
  const touched = a.tool(input);
  if (!touched) return null;
  const cwd = a.cwd(input);
  const ctx = await resolveRepo(cwd);
  if (!ctx) return null;
  const real = realPath(resolve(cwd, touched.path));
  const rel = inside(ctx.root, real);
  if (!rel || inside(realPath(ctx.workdir), real)) return null;
  if (ctx.git === false && inNestedRepo(ctx.root, real)) return null; // a nested repo's file is that repo's, not the folder's

  const sessionId = a.sessionId(input) || NO_SESSION;
  if (!loadJournal(ctx, sessionId)) await startJournal(ctx, sessionId);
  // before any hub call: an edit counts even when the hub is down
  const journal = updateJournal(ctx, sessionId, (j) => {
    if (touched.kind === "edit" && !j.edited.includes(rel)) j.edited.push(rel);
  });
  if (!journal || journal.file_hinted.includes(rel)) return null;

  const query = `project=${encodeURIComponent(ctx.cfg.project)}&repo=${encodeURIComponent(ctx.cfg.repo)}&path=${encodeURIComponent(rel)}`;
  const file = await hub<FileView>("GET", `/api/file?${query}`);
  if (!file?.notes?.length) return null; // the hint is for work-notes; commits only fill the room they leave
  updateJournal(ctx, sessionId, (j) => { if (!j.file_hinted.includes(rel)) j.file_hinted.push(rel); });
  return a.context("tool", await renderFileHint(ctx, file));
}
