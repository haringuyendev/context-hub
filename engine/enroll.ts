import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, renameSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { workdirOf } from "./cache.ts";
import { DEFAULT_FEATURE_REGEX, defaultExclude, FOLDER_EXCLUDE, type Conventions } from "./config.ts";
import { git, repoName } from "./git.ts";
import { defaultBranch, excludeWorkdir, gitPath, hookText } from "./setup.ts";
import { configDir, readToken } from "./submit.ts";

const TIMEOUT_MS = 30_000;
const SCAN_LEVELS = 3;
const SKIPPED_DIRS = new Set([".git", "node_modules"]);
const HOOKS = ["post-commit", "post-merge", "post-rewrite"];

export type EnrollOptions = { project: string; repo?: string; all?: string; conventions?: Conventions; gitHooks: boolean; name?: string; move?: boolean };

/** `dir` itself when it is a git repo, then the repos below it, at most `SCAN_LEVELS` folders deep; a `.git` file (worktree) counts like a `.git` folder. */
export function findRepos(dir: string): string[] {
  const found: string[] = existsSync(join(dir, ".git")) ? [dir] : [];
  const walk = (folder: string, level: number): void => {
    let entries: string[];
    try {
      entries = readdirSync(folder, { withFileTypes: true }).filter((e) => e.isDirectory() && !SKIPPED_DIRS.has(e.name)).map((e) => e.name).sort();
    } catch {
      return; // unreadable folder: nothing to enrol there
    }
    for (const name of entries) {
      const path = join(folder, name);
      if (existsSync(join(path, ".git"))) found.push(path);
      else if (level < SCAN_LEVELS) walk(path, level + 1);
    }
  };
  walk(dir, 1);
  return found;
}

/** `url` without the user, password or token of a `scheme://userinfo@host/…` remote; other forms are returned as they are. */
export function withoutUserinfo(url: string): string {
  return url.replace(/^([a-z][a-z0-9+.-]*:\/\/)[^/]*@/i, "$1");
}

function hubUrl(): string | undefined {
  if (process.env.CTXHUB_URL) return process.env.CTXHUB_URL.replace(/\/+$/, "");
  try {
    const url = JSON.parse(readFileSync(join(configDir(), "config.json"), "utf8")).server_url;
    return typeof url === "string" && url !== "" ? url.replace(/\/+$/, "") : undefined;
  } catch {
    return undefined;
  }
}

/** The real path with the case the disk has, so two spellings of one folder are one repo (macOS keeps the case the user typed otherwise). */
const identityPath = (path: string): string => realpathSync.native(path);

/** The top of the git work tree holding `path`; null when it is in none. */
async function gitTop(path: string): Promise<string | null> {
  try {
    return (await git(path, ["rev-parse", "--show-toplevel"])).trim();
  } catch {
    return null;
  }
}

type EnrolBody = { project: string; repo: string; origin: string; local_path?: string; conventions: Conventions; default_branch: string; exclude: string[]; feature_regex: string };

/** Sends the config to the hub; true when the hub created the repo. */
async function postRepo(body: EnrolBody, opts: EnrollOptions, hub: { url: string; token: string }): Promise<boolean> {
  let res: Response;
  try {
    res = await fetch(`${hub.url}/api/repos`, {
      method: "POST",
      headers: { authorization: `Bearer ${hub.token}`, "content-type": "application/json" },
      body: JSON.stringify(opts.move ? { ...body, move: true } : body),
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch (e) {
    throw new Error(`không kết nối được hub ${hub.url}: ${(e as Error).message}`);
  }
  const answer = (await res.json().catch(() => undefined)) as { created?: boolean; reason?: string } | undefined;
  if (!res.ok) throw new Error(`hub từ chối: ${res.status} ${answer?.reason ?? res.statusText}`);
  return answer?.created === true;
}

/** The hub holds the configuration; this file is only the cache the plugin reads, so no ctxhub.json is written. Returns the workdir. */
function writeCache(root: string, body: EnrolBody, hub: { url: string; token: string }): string {
  const workdir = workdirOf(root);
  mkdirSync(workdir, { recursive: true });
  const { origin: _origin, ...cached } = body;
  const file = join(workdir, "repo.json");
  const partial = `${file}.${process.pid}.tmp`;
  writeFileSync(partial, JSON.stringify({ ...cached, server_url: hub.url, fetched_at: new Date().toISOString() }, null, 2));
  renameSync(partial, file);
  return workdir;
}

/** Enrols a folder that is in no git repo, by its path, with the `folder` convention. No git hook, no `.gitignore`. */
async function enrollFolder(path: string, top: string | null, opts: EnrollOptions, hub: { url: string; token: string }): Promise<string> {
  if (top !== null) throw new Error(`thư mục nằm trong repo git ${identityPath(top)}`);
  if (opts.conventions && opts.conventions !== "folder") throw new Error("thư mục không phải repo git chỉ dùng quy ước folder");
  const real = identityPath(path);
  const name = opts.name ?? basename(real);
  const body = {
    project: opts.project, repo: name, origin: "", local_path: real, conventions: "folder" as const, default_branch: "main",
    exclude: FOLDER_EXCLUDE, feature_regex: DEFAULT_FEATURE_REGEX,
  };
  const created = await postRepo(body, opts, hub);
  writeCache(real, body, hub);
  return `đã ghi danh ${real} -> ${opts.project}/${name} (${created ? "mới" : "cập nhật"}, folder)`;
}

async function enrollOne(path: string, opts: EnrollOptions, hub: { url: string; token: string }): Promise<string> {
  let isDir = false;
  try { isDir = statSync(path).isDirectory(); } catch { /* missing */ }
  if (!isDir) throw new Error("không phải thư mục");
  const top = await gitTop(path);
  // a git repo is enrolled at its top; a folder under a repo is refused; anywhere else it is a folder
  if (top === null || identityPath(top) !== identityPath(path)) return enrollFolder(path, top, opts, hub);
  const root = top;
  try {
    await git(root, ["rev-parse", "--verify", "HEAD"]);
  } catch {
    throw new Error("chưa có commit");
  }
  let origin: string;
  try {
    origin = (await git(root, ["config", "--get", "remote.origin.url"])).trim();
  } catch {
    origin = "";
  }
  origin = withoutUserinfo(origin); // a token in the remote URL never leaves this machine
  // No remote: the hub knows this repo by its real path, on this machine and at this location only.
  const localPath = origin ? undefined : identityPath(root);

  const name = opts.name ?? await repoName(root);
  const conventions = opts.conventions ?? (name === "his-server" ? "his-server" : "generic");
  const body = {
    project: opts.project, repo: name, origin, ...(localPath ? { local_path: localPath } : {}), conventions, default_branch: await defaultBranch(root),
    exclude: defaultExclude(conventions), feature_regex: DEFAULT_FEATURE_REGEX,
  };
  const created = await postRepo(body, opts, hub);
  const workdir = writeCache(root, body, hub);
  const rel = relative(root, workdir);
  if (!rel.startsWith("..") && !isAbsolute(rel)) await excludeWorkdir(root); // a workdir outside the repo needs no exclude

  const parts = [`đã ghi danh ${root} -> ${opts.project}/${name} (${created ? "mới" : "cập nhật"}, ${conventions})`];
  if (opts.gitHooks) parts.push(await installHooks(root));
  return parts.join("; ");
}

/** Installs the three git hooks; a hook that already exists is left as it is. */
async function installHooks(root: string): Promise<string> {
  const text = await hookText(root);
  const installed: string[] = [];
  const kept: string[] = [];
  for (const name of HOOKS) {
    const file = await gitPath(root, `hooks/${name}`);
    if (existsSync(file)) {
      kept.push(name);
      continue;
    }
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
    chmodSync(file, 0o755);
    installed.push(name);
  }
  return `hook cài: ${installed.join(", ") || "không"}${kept.length ? `; giữ nguyên: ${kept.join(", ")}` : ""}`;
}

/** `ctxhub-index enroll`: one line per repo; 0 when every repo was enrolled, 1 when any failed or none was found. */
export async function enroll(opts: EnrollOptions): Promise<number> {
  const token = readToken();
  const url = hubUrl();
  if (!token || !url) {
    console.error(`thiếu token hoặc địa chỉ hub: chạy "bun src/admin.ts init" hoặc đặt CTXHUB_URL và CTXHUB_TOKEN (cấu hình ở ${configDir()})`);
    return 1;
  }
  let paths: string[];
  if (opts.all) {
    paths = findRepos(resolve(opts.all));
    if (paths.length === 0) {
      console.error(`không có repo git nào dưới ${resolve(opts.all)} (quét tới ${SCAN_LEVELS} cấp)`);
      return 1;
    }
  } else {
    paths = [resolve(opts.repo!)];
  }

  let failed = 0;
  for (const path of paths) {
    try {
      console.log(await enrollOne(path, opts, { url, token }));
    } catch (e) {
      failed++;
      console.error(`lỗi ${path}: ${(e as Error).message}`);
    }
  }
  return failed === 0 ? 0 : 1;
}
