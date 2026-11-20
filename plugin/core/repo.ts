import { appendFileSync, existsSync, mkdirSync, readFileSync, realpathSync, renameSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { readConfig } from "./config.ts";
import { hubCall } from "./hub.ts";
import type { RepoConfig } from "./types.ts";

/**
 * `git` is false for a folder that is not a git repo: `branch` and `head` are empty and no hook may run git there.
 * Only `false` means a folder; a context built without the field (older callers) is a git repo.
 */
export type RepoContext = { root: string; workdir: string; git?: boolean; branch: string; head: string; cfg: RepoConfig };

const FRESH_MS = 24 * 60 * 60 * 1000;
const DEFAULT_EXCLUDE = [
  ".env*", "*.pem", "*.key", "appsettings.*.json", "Deploy/Data/**",
  "bin/**", "obj/**", ".gitnexus/**", ".git/**", "node_modules/**",
];
const GENERIC_EXCLUDE = [...DEFAULT_EXCLUDE, "dist/**", "build/**", ".next/**", "coverage/**"];
const FOLDER_EXCLUDE = [...GENERIC_EXCLUDE, ".ctxhub/**"];
const DEFAULT_FEATURE_REGEX = "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])";

/** Runs git in `root`; stdout without trailing whitespace, or null on failure, timeout or non-zero exit. */
export async function gitQuick(root: string, args: string[], timeoutMs = 1500): Promise<string | null> {
  try {
    const proc = Bun.spawn(["git", ...args], { cwd: root, stdout: "pipe", stderr: "ignore", stdin: "ignore" });
    const timer = setTimeout(() => proc.kill(), timeoutMs);
    try {
      const out = await new Response(proc.stdout).text();
      // Only the trailing newline goes: `status --porcelain` lines begin with a meaningful space.
      return (await proc.exited) === 0 ? out.replace(/\s+$/, "") : null;
    } finally {
      clearTimeout(timer);
    }
  } catch {
    return null;
  }
}

const str = (v: unknown): v is string => typeof v === "string" && v !== "";

function readJson(file: string): Record<string, unknown> | null {
  try {
    const raw = JSON.parse(readFileSync(file, "utf8"));
    return raw !== null && typeof raw === "object" && !Array.isArray(raw) ? raw : null;
  } catch {
    return null;
  }
}

/** A config from `ctxhub.json`-style fields; defaults as in engine/config.ts. */
function toConfig(o: Record<string, unknown>, root: string, origin: string): RepoConfig {
  const name = basename(root);
  const conventions = o.conventions === "generic" || o.conventions === "folder" ? o.conventions : "his-server";
  const exclude = Array.isArray(o.exclude) && o.exclude.every((x) => typeof x === "string")
    ? (o.exclude as string[]) : [...(conventions === "folder" ? FOLDER_EXCLUDE : conventions === "generic" ? GENERIC_EXCLUDE : DEFAULT_EXCLUDE)];
  return {
    project: str(o.project) ? o.project : name,
    repo: str(o.repo) ? o.repo : name,
    origin,
    ...(str(o.local_path) ? { local_path: o.local_path } : {}),
    conventions,
    default_branch: str(o.default_branch) ? o.default_branch : "main",
    exclude,
    feature_regex: str(o.feature_regex) ? o.feature_regex : DEFAULT_FEATURE_REGEX,
  };
}

function writeAtomic(file: string, content: string): void {
  mkdirSync(dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
  writeFileSync(tmp, content);
  renameSync(tmp, file);
}

/**
 * The git directory shared by the repo at `root` and its linked worktrees, found from its `.git` without running git (this runs
 * in every hook): a `.git` folder, or a `.git` file naming the gitdir, whose `commondir` leads a worktree to the main repo.
 * `linked` is true for a linked worktree. Null when unsure.
 */
function commonGitDir(root: string): { dir: string; linked: boolean } | null {
  const dotGit = join(root, ".git");
  try {
    if (statSync(dotGit).isDirectory()) return { dir: dotGit, linked: false };
    const gitdir = readFileSync(dotGit, "utf8").match(/^gitdir:\s*(.+?)\s*$/m)?.[1];
    if (!gitdir) return null;
    const dir = resolve(root, gitdir);
    try { return { dir: resolve(dir, readFileSync(join(dir, "commondir"), "utf8").trim()), linked: true }; } catch { return { dir, linked: false }; } // no commondir: a submodule, not a worktree
  } catch {
    return null;
  }
}

const excludeFile = (root: string): string | null => {
  const common = commonGitDir(root);
  return common ? join(common.dir, "info", "exclude") : null;
};

/**
 * The root of the main worktree of the repo at `root` (its real path), which is every worktree's identity when the repo has no
 * remote: the folder holding the shared `.git`, or the shared git directory itself for a bare repo. `root` itself when it is not a
 * linked worktree. No process is started.
 */
export function mainWorktreeRoot(root: string): string {
  const common = commonGitDir(root);
  const main = common?.linked ? (basename(common.dir) === ".git" ? dirname(common.dir) : common.dir) : root;
  try { return realpathSync.native(main); } catch { return root; } // the main repo moved away: this folder stands alone
}

/** Puts `.ctxhub/` into the repo's private exclude file (worktree-safe); skipped for a workdir outside the repo. */
async function ensureGitExcluded(root: string, workdir: string): Promise<void> {
  const rel = relative(root, workdir);
  if (rel.startsWith("..") || isAbsolute(rel)) return;
  const path = excludeFile(root) ?? await gitQuick(root, ["rev-parse", "--git-path", "info/exclude"]);
  if (!path) return;
  const file = resolve(root, path);
  const line = ".ctxhub/";
  let current = "";
  try { current = readFileSync(file, "utf8"); } catch { /* no file yet */ }
  if (current.split(/\r?\n/).some((l) => l === line)) return;
  mkdirSync(dirname(file), { recursive: true });
  appendFileSync(file, (current === "" || current.endsWith("\n") ? "" : "\n") + line + "\n");
}

/** The real path with the case the disk has: two spellings of one folder must give one identity (macOS keeps the typed case otherwise). */
const identityPath = (path: string): string => realpathSync.native(path);

/**
 * The enrolled folder (not a git repo) holding `cwd`, found without running git: walk up to the first directory that has a
 * `.git` entry (a git repo, which wins) or a cache `repo.json` with the `folder` convention whose `local_path` is that
 * directory's own real path. Null when there is none. Enrolment writes that cache.
 */
export function folderRoot(cwd: string): string | null {
  let dir = resolve(cwd);
  for (;;) {
    if (existsSync(join(dir, ".git"))) return null;
    const cache = readJson(join(process.env.CTXHUB_WORKDIR || join(dir, ".ctxhub"), "repo.json"));
    if (cache && cache.conventions === "folder" && str(cache.local_path)) {
      try {
        const real = identityPath(dir);
        if (cache.local_path === real) return real;
      } catch { /* the folder vanished */ }
    }
    const parent = dirname(dir);
    if (parent === dir) return null;
    dir = parent;
  }
}

/** The real path of `p`; for a file or directories that are gone, the real path of the nearest existing parent plus the rest. */
export function realPath(p: string): string {
  try { return realpathSync.native(p); } catch { /* deleted, or not there yet */ }
  const parent = dirname(p);
  return parent === p ? p : join(realPath(parent), basename(p));
}

/** The nearest directory at or above `dir` with a `.git` entry or a `.ctxhub/repo.json`; null at the top of the disk. No process. */
export function rootOfDir(dir: string): string | null {
  for (let d = realPath(resolve(dir)); ; d = dirname(d)) {
    if (existsSync(join(d, ".git")) || existsSync(join(d, ".ctxhub", "repo.json"))) return d;
    if (dirname(d) === d) return null;
  }
}

/** The root of the repo or enrolled folder that holds `file` (symlinks resolved): the nearest root wins, so a nested repo owns its files. */
export const repoRootOf = (file: string): string | null => rootOfDir(dirname(realPath(resolve(file))));

/** Which hub repo does `cwd` belong to? Null when unknown; then nothing is written. */
export function resolveRepo(cwd: string): Promise<RepoContext | null> {
  return resolveIn(cwd, { unknown: false });
}

async function resolveIn(cwd: string, verdict: { unknown: boolean }): Promise<RepoContext | null> {
  try {
    const folder = folderRoot(cwd);
    const root = folder ?? await gitQuick(cwd, ["rev-parse", "--show-toplevel"]);
    if (!root) return null;
    const isGit = folder === null;
    const workdir = process.env.CTXHUB_WORKDIR || join(root, ".ctxhub");
    const [branch, head, originOut] = isGit ? await Promise.all([
      gitQuick(root, ["rev-parse", "--abbrev-ref", "HEAD"]),
      gitQuick(root, ["rev-parse", "HEAD"]),
      gitQuick(root, ["config", "--get", "remote.origin.url"]),
    ]) : [null, null, null]; // a folder has no git: no process is started
    // a user, password or token in the remote URL is dropped here, before anything sends, writes or prints it
    const origin = (originOut ?? "").replace(/^([a-z][a-z0-9+.-]*:\/\/)[^/]*@/i, "$1");
    // a repo without a remote is known to the hub by the path of its main worktree (symlinks resolved), never by anything the hub could send back
    let real = root;
    try { real = mainWorktreeRoot(identityPath(root)); } catch { /* keep the path git printed */ }
    const make = (cfg: RepoConfig): RepoContext => ({ root, workdir, git: isGit, branch: branch ?? "", head: head ?? "", cfg });
    // a folder is identified by the hub and its cache alone; a ctxhub.json inside it names nobody
    const ensureExcluded = isGit ? ensureGitExcluded : async () => {};

    const own = isGit ? readJson(join(root, "ctxhub.json")) : null;
    if (own) {
      await ensureExcluded(root, workdir);
      return make(toConfig(own, root, origin));
    }

    const cacheFile = join(workdir, "repo.json");
    const cached = readJson(cacheFile);
    // a cache that names another folder was copied or moved here: the hub must say who this folder is
    const usable = cached !== null && str(cached.project) && str(cached.repo) && (!("local_path" in cached) || cached.local_path === real);
    const cachedAt = cached && typeof cached.fetched_at === "string" ? Date.parse(cached.fetched_at) : NaN;
    if (usable && Date.now() - cachedAt < FRESH_MS) {
      await ensureExcluded(root, workdir); // enrol wrote this cache; the first session start makes sure git ignores it
      return make(toConfig(cached, root, origin));
    }

    let answered = true; // every hub question got an answer (a 404 is an answer); false after a refusal or timeout
    const ask = async (query: string) => {
      const r = await hubCall<RepoConfig>("GET", `/api/repo?${query}`);
      if (r.status === null || r.status >= 500) answered = false;
      return r.body;
    };
    const byPath = () => ask(`path=${encodeURIComponent(real)}`);
    let found = origin ? await ask(`origin=${encodeURIComponent(origin)}`) : await byPath();
    // a repo enrolled by path that has since gained a remote: the cache remembers it, so ask by path too
    if (!found && origin && usable && str(cached!.local_path)) found = await byPath();
    if (found && str(found.project) && str(found.repo)) {
      const cfg = toConfig(found as unknown as Record<string, unknown>, root, origin);
      writeAtomic(cacheFile, JSON.stringify({
        project: cfg.project, repo: cfg.repo, ...(cfg.local_path ? { local_path: cfg.local_path } : {}), conventions: cfg.conventions, default_branch: cfg.default_branch,
        exclude: cfg.exclude, feature_regex: cfg.feature_regex, server_url: readConfig()?.server_url,
        fetched_at: new Date().toISOString(),
      }, null, 2));
      await ensureExcluded(root, workdir);
      return make(cfg);
    }
    if (!usable) {
      verdict.unknown = answered;
      return null;
    }
    await ensureExcluded(root, workdir);
    return make(toConfig(cached, root, origin));
  } catch {
    return null;
  }
}

/** As `resolveRepo`; `unknown` is true only when the hub answered that it does not know the repo (not when it was down). */
export async function resolveRepoAnswer(cwd: string): Promise<{ ctx: RepoContext | null; unknown: boolean }> {
  const verdict = { unknown: false };
  const ctx = await resolveIn(cwd, verdict);
  return { ctx, unknown: ctx === null && verdict.unknown };
}

/**
 * The repo context from the cache file alone, at any age: no process, no hub call. For a root the session already
 * resolved, when only its name, workdir and kind are needed. Null without a usable cache.
 */
export function cachedContext(root: string): RepoContext | null {
  const workdir = process.env.CTXHUB_WORKDIR || join(root, ".ctxhub");
  const cached = readJson(join(workdir, "repo.json"));
  if (!cached || !str(cached.project) || !str(cached.repo)) return null;
  return { root, workdir, git: existsSync(join(root, ".git")), branch: "", head: "", cfg: toConfig(cached, root, "") };
}
