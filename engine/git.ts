import { basename, resolve } from "node:path";
import type { CtxhubConfig } from "./config.ts";
import { extractFeatureCodes } from "./features.ts";
import type { Commit } from "./types.ts";

const JIRA_RE = /\b[A-Z]{2,10}-[0-9]+\b/g;
const RS = "\x1e";
const US = "\x1f";

export type GitInfo = { repo: string; branch: string; commit: string; ancestors: string[]; commits: Commit[] };

/** Runs git in repoRoot; throws with stderr on a non-zero exit. */
export async function git(repoRoot: string, args: string[]): Promise<string> {
  const proc = Bun.spawn(["git", ...args], { cwd: repoRoot, stdout: "pipe", stderr: "pipe" });
  const [out, err, code] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  if (code !== 0) throw new Error(`git ${args.join(" ")} failed (${code}): ${err.trim()}`);
  return out;
}

const lines = (s: string): string[] => s.split("\n").map((l) => l.trim()).filter(Boolean);
const jiraKeys = (text: string): string[] => [...new Set(text.match(JIRA_RE) ?? [])];
const union = (...lists: string[][]): string[] => [...new Set(lists.flat())];

export async function repoName(repoRoot: string): Promise<string> {
  let url = "";
  try {
    url = (await git(repoRoot, ["config", "--get", "remote.origin.url"])).trim();
  } catch {
    // no remote configured
  }
  const last = url.split(/[/:]/).filter(Boolean).pop();
  if (!last) return basename(resolve(repoRoot));
  return last.replace(/\.git$/, "");
}

async function refExists(repoRoot: string, ref: string): Promise<boolean> {
  try {
    await git(repoRoot, ["rev-parse", "--verify", "--quiet", ref]);
    return true;
  } catch {
    return false;
  }
}

/** Hashes of commits unique to HEAD versus the default branch; just HEAD when that ref is missing. */
async function branchOnlyCommits(repoRoot: string, defaultBranch: string, head: string): Promise<Set<string>> {
  for (const ref of [`refs/heads/${defaultBranch}`, `refs/remotes/origin/${defaultBranch}`]) {
    if (await refExists(repoRoot, ref)) return new Set(lines(await git(repoRoot, ["rev-list", `${ref}..HEAD`])));
  }
  return new Set([head]);
}

function parseLog(raw: string): Omit<Commit, "features" | "jira">[] {
  return raw
    .split(RS)
    .filter((r) => r.trim())
    .map((record) => {
      const [hash = "", date = "", author = "", message = "", filesPart = ""] = record.replace(/^\n/, "").split(US);
      return { hash, date, author, message, files: lines(filesPart) };
    });
}

export async function gitInfo(repoRoot: string, cfg: CtxhubConfig): Promise<GitInfo> {
  const repo = await repoName(repoRoot);
  const branch = (await git(repoRoot, ["rev-parse", "--abbrev-ref", "HEAD"])).trim();
  const commit = (await git(repoRoot, ["rev-parse", "HEAD"])).trim();

  let ancestors: string[] = [];
  try {
    ancestors = lines(await git(repoRoot, ["rev-list", "--max-count=50", "HEAD~1"]));
  } catch {
    // single-commit repo: HEAD~1 does not exist
  }

  const raw = await git(repoRoot, ["log", "-200", "--name-only", `--format=${RS}%H${US}%cI${US}%an${US}%s${US}`]);
  const branchText = branch === "HEAD" ? "" : branch;
  const branchFeatures = extractFeatureCodes(branchText, cfg);
  const branchJira = jiraKeys(branchText);
  const unique = await branchOnlyCommits(repoRoot, cfg.default_branch, commit);

  const commits = parseLog(raw).map((c): Commit => {
    const own = unique.has(c.hash);
    return {
      ...c,
      features: union(extractFeatureCodes(c.message, cfg), own ? branchFeatures : []),
      jira: union(jiraKeys(c.message), own ? branchJira : []),
    };
  });
  return { repo, branch, commit, ancestors, commits };
}

export async function changedFilesSince(repoRoot: string, fromCommit: string): Promise<string[]> {
  return lines(await git(repoRoot, ["diff", "--name-only", fromCommit, "HEAD"]));
}
