/**
 * Git sync: the hub directory lives inside a git repo. Every machine clones it;
 * `sync()` = pull --rebase, commit local changes, push. Conflicts are plain
 * markdown conflicts, resolved by a human or an agent like any other file.
 */
import { spawn } from "node:child_process";
import { HUB_ROOT } from "./store.ts";

function git(args: string[], cwd = HUB_ROOT): Promise<{ code: number; out: string }> {
  return new Promise((resolve) => {
    const p = spawn("git", args, { cwd, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    p.stdout.on("data", (d) => (out += d));
    p.stderr.on("data", (d) => (out += d));
    p.on("close", (code) => resolve({ code: code ?? 1, out: out.trim() }));
  });
}

export async function isRepo(): Promise<boolean> {
  return (await git(["rev-parse", "--is-inside-work-tree"])).code === 0;
}

export async function hasRemote(): Promise<boolean> {
  const r = await git(["remote"]);
  return r.code === 0 && r.out.length > 0;
}

export async function sync(message = "ctxhub: update", author?: string): Promise<string> {
  if (!(await isRepo())) return "not a git repo — skipped";
  const log: string[] = [];
  const status = await git(["status", "--porcelain", "--", "."]);
  if (status.out) {
    await git(["add", "-A", "--", "."]);
    const extra = author ? ["--author", `${author} <${author.replace(/\s+/g, ".")}@ctxhub>`] : [];
    const c = await git(["commit", "-q", "-m", message, ...extra]);
    log.push(c.code === 0 ? "committed local changes" : `commit failed: ${c.out}`);
  } else log.push("nothing to commit");
  if (await hasRemote()) {
    const pull = await git(["pull", "--rebase", "-q"]);
    log.push(pull.code === 0 ? "pulled" : `pull failed: ${pull.out}`);
    const push = await git(["push", "-q"]);
    log.push(push.code === 0 ? "pushed" : `push failed: ${push.out}`);
  } else log.push("no remote — local only");
  return log.join("; ");
}

export async function pull(): Promise<string> {
  if (!(await isRepo()) || !(await hasRemote())) return "no remote";
  const r = await git(["pull", "--rebase", "-q"]);
  return r.code === 0 ? "pulled" : `pull failed: ${r.out}`;
}

/** Start periodic pull (used by long-running servers). */
export function autoPull(intervalMs: number): () => void {
  if (intervalMs <= 0) return () => {};
  const t = setInterval(() => void pull(), intervalMs);
  return () => clearInterval(t);
}
