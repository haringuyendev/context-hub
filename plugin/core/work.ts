import { isAbsolute, relative, resolve } from "node:path";
import { dirtyFiles, type Journal } from "./journal.ts";
import { gitQuick, type RepoContext } from "./repo.ts";
import type { NoteRefs } from "./types.ts";

export type SessionWork = { files: string[]; commits: string[]; dirty: boolean };

const TICKET = /(?<![A-Za-z0-9])[A-Z][A-Z0-9]+-[0-9]+(?![0-9])/g;
const COMMIT_MARK = "\u0001";

const unique = (xs: string[]) => [...new Set(xs)];

/** Repo-relative form of `path`, or null when it lies outside the repo or inside the plugin's own workdir. */
function repoRelative(ctx: RepoContext, path: string): string | null {
  const rel = relative(ctx.root, isAbsolute(path) ? path : resolve(ctx.root, path));
  if (rel === "" || rel.startsWith("..") || isAbsolute(rel)) return null;
  const work = relative(ctx.root, ctx.workdir);
  if (work !== "" && !work.startsWith("..") && (rel === work || rel.startsWith(`${work}/`))) return null;
  return rel;
}

/**
 * Commits in `start_head..HEAD` made by this user (committer email) and authored since the session began, newest first,
 * with their files. Merges are a pull's, not work; the author date survives a rebase, so a replayed older commit stays out.
 */
async function ownCommits(ctx: RepoContext, j: Journal): Promise<{ hashes: string[]; files: string[] }> {
  const none = { hashes: [], files: [] };
  const email = await gitQuick(ctx.root, ["config", "user.email"]);
  if (!email) return none;
  // quotePath off: a non-ASCII path comes back as itself, not as a C-quoted string
  const log = await gitQuick(ctx.root, ["-c", "core.quotePath=false", "log", "--no-merges", `${j.start_head}..HEAD`,
    "--name-only", `--format=${COMMIT_MARK}%H\t%ce\t%aI`]);
  if (!log) return none;
  const since = Math.floor(Date.parse(j.started_at) / 1000) * 1000; // commit dates have whole seconds
  const hashes: string[] = [];
  const files: string[] = [];
  for (const block of log.split(COMMIT_MARK).slice(1)) {
    const [head, ...paths] = block.split("\n");
    const [hash, committer, date] = head.split("\t");
    if (committer !== email || !(Date.parse(date) >= since)) continue;
    hashes.push(hash);
    files.push(...paths.filter(Boolean));
  }
  return { hashes, files };
}

/** What this session changed: files it edited through tools, files that became dirty since it began, and its own commits. */
export async function sessionWork(ctx: RepoContext, j: Journal): Promise<SessionWork> {
  if (ctx.git === false) { // a folder: only what the tools edited, and no git to ask
    return { files: unique(j.edited.map((p) => repoRelative(ctx, p)).filter((p): p is string => p !== null)), commits: [], dirty: false };
  }
  const before = new Set(j.start_dirty);
  const nowDirty = (await dirtyFiles(ctx.root)).filter((p) => !before.has(p));
  const commits = await ownCommits(ctx, j);
  const files = unique([...j.edited, ...nowDirty, ...commits.files]
    .map((p) => repoRelative(ctx, p)).filter((p): p is string => p !== null));
  const dirtyNow = new Set(nowDirty);
  return { files, commits: commits.hashes, dirty: files.some((f) => dirtyNow.has(f)) };
}

/** `work` without what the last note already covered: its files, and commits up to `noted_head` (commits are newest first). */
export function unnoted(work: SessionWork, j: Journal): SessionWork {
  const noted = new Set(j.noted_files);
  const files = work.files.filter((f) => !noted.has(f));
  const at = j.noted_head ? work.commits.indexOf(j.noted_head) : -1;
  const commits = at < 0 ? work.commits : work.commits.slice(0, at);
  return { files, commits, dirty: work.dirty && files.length > 0 };
}

/** References for a note: the files, plus feature codes and tickets found in branch name, commit messages and paths. */
export async function noteRefs(ctx: RepoContext, work: SessionWork): Promise<NoteRefs> {
  const messages = work.commits.length
    ? (await gitQuick(ctx.root, ["log", "--no-walk=unsorted", "--format=%B", ...work.commits])) ?? ""
    : "";
  const text = [ctx.branch, messages, ...work.files].join("\n");
  let features: string[] = [];
  try {
    if (ctx.cfg.feature_regex) features = [...text.matchAll(new RegExp(ctx.cfg.feature_regex, "g"))].map((m) => m[0]);
  } catch { /* a broken feature_regex only costs the feature codes */ }
  return {
    files: work.files, symbols: [], features: unique(features),
    tickets: unique([...text.matchAll(TICKET)].map((m) => m[0])),
  };
}
