import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { loadConfig } from "./config.ts";
import { git, gitInfo } from "./git.ts";
import { configDir, tokenFile } from "./submit.ts";

/** Template of the post-commit hook; `@BUN@`, `@CLI@`, `@REPO@`, `@LOG@` are filled in at setup time. */
const HOOK_TEMPLATE = join(import.meta.dir, "..", "plugin", "bin", "post-commit");
const CLI = join(import.meta.dir, "cli.ts");
const EXCLUDE_LINE = ".ctxhub/";

export type SetupOptions = { repo: string; project?: string; server?: string; token?: string };

/** Single-quotes a value for sh (paths may contain spaces or quotes). */
const shq = (s: string): string => `'${s.replaceAll("'", `'\\''`)}'`;

export const gitPath = async (root: string, path: string): Promise<string> =>
  resolve(root, (await git(root, ["rev-parse", "--git-path", path])).trim());

export async function defaultBranch(root: string): Promise<string> {
  try {
    return (await git(root, ["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])).trim().replace(/^origin\//, "");
  } catch {
    return "main";
  }
}

async function repoName(root: string): Promise<string> {
  try {
    return (await gitInfo(root, loadConfig(root))).repo;
  } catch {
    return basename(root); // no commit yet
  }
}

export async function hookText(root: string): Promise<string> {
  const values: Record<string, string> = {
    "@BUN@": process.execPath,
    "@CLI@": CLI,
    "@REPO@": root,
    "@LOG@": join((await git(root, ["rev-parse", "--absolute-git-dir"])).trim(), "ctxhub.log"),
  };
  return readFileSync(HOOK_TEMPLATE, "utf8").replace(/@(BUN|CLI|REPO|LOG)@/g, (k) => shq(values[k]!));
}

function saveToken(token: string): void {
  mkdirSync(configDir(), { recursive: true, mode: 0o700 });
  chmodSync(configDir(), 0o700);
  writeFileSync(tokenFile(), token + "\n", { mode: 0o600 });
  chmodSync(tokenFile(), 0o600);
  console.log(`đã lưu token vào ${tokenFile()}`);
}

/** `ctxhub-index setup`: ctxhub.json, post-commit hook, info/exclude and token. Safe to run again. */
export async function setup(opts: SetupOptions): Promise<number> {
  let root: string;
  try {
    root = (await git(resolve(opts.repo), ["rev-parse", "--show-toplevel"])).trim();
  } catch {
    console.error(`${resolve(opts.repo)} không phải repo git`);
    return 1;
  }
  const cfgFile = join(root, "ctxhub.json");
  const hasConfig = existsSync(cfgFile);
  if (!hasConfig && !opts.project) {
    console.error("chưa có ctxhub.json: cần --project <slug> (và --server <url> nếu muốn)");
    return 1;
  }

  if (opts.token) saveToken(opts.token);

  if (hasConfig) {
    console.log("ctxhub.json đã có, giữ nguyên");
  } else {
    const cfg = {
      project: opts.project,
      repo: await repoName(root),
      conventions: "his-server",
      default_branch: await defaultBranch(root),
      ...(opts.server ? { server_url: opts.server } : {}),
    };
    writeFileSync(cfgFile, JSON.stringify(cfg, null, 2) + "\n");
    console.log("đã tạo ctxhub.json (chưa commit; team có thể commit file này để dùng chung cấu hình)");
  }

  const hook = await gitPath(root, "hooks/post-commit");
  const text = await hookText(root);
  if (existsSync(hook)) {
    console.log(`đã có ${hook}, không ghi đè. Muốn index sau mỗi commit thì thêm dòng nohup sau vào hook đó:`);
    console.log(text.split("\n").filter((l) => /^(BUN|CLI|REPO|LOG)=|^nohup /.test(l)).join("\n"));
  } else {
    mkdirSync(dirname(hook), { recursive: true });
    writeFileSync(hook, text);
    chmodSync(hook, 0o755);
    console.log(`đã cài hook ${hook}`);
  }

  await excludeWorkdir(root);
  return 0;
}

/** Puts `.ctxhub/` into the repo's private exclude file (worktree-safe), once. */
export async function excludeWorkdir(root: string): Promise<void> {
  const exclude = await gitPath(root, "info/exclude");
  const current = existsSync(exclude) ? readFileSync(exclude, "utf8") : "";
  if (!current.split("\n").some((l) => l.trim() === EXCLUDE_LINE)) {
    mkdirSync(dirname(exclude), { recursive: true });
    writeFileSync(exclude, current + (current && !current.endsWith("\n") ? "\n" : "") + EXCLUDE_LINE + "\n");
  }
}
