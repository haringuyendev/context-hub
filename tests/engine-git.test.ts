import { afterEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { changedFilesSince, gitInfo } from "../engine/git.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const cfg = loadConfig(FIXTURE);
const dirs: string[] = [];

async function git(cwd: string, ...args: string[]): Promise<string> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
  return out.trim();
}

async function initRepo(branch: string, copyFixture = true): Promise<string> {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-git-"));
  dirs.push(dir);
  if (copyFixture) cpSync(FIXTURE, dir, { recursive: true });
  await git(dir, "init", "-q", "-b", branch);
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  await git(dir, "config", "commit.gpgsign", "false");
  return dir;
}

async function commit(dir: string, file: string, message: string): Promise<string> {
  writeFileSync(join(dir, file), `${message}\n${Math.random()}\n`);
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", message);
  return git(dir, "rev-parse", "HEAD");
}

afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("gitInfo", () => {
  test("three commits on a feature branch with no default branch", async () => {
    const dir = await initRepo("fix/PROJ-2498-x");
    const first = await commit(dir, "a.txt", "feat(M02F00720): a");
    await commit(dir, "b.txt", "fix(PROJ-2498): b");
    await commit(dir, "c.txt", "chore: c");
    const info = await gitInfo(dir, cfg);
    expect(info.branch).toBe("fix/PROJ-2498-x");
    expect(info.ancestors.length).toBe(2);
    expect(info.ancestors).toContain(first);
    expect(info.commit).toBe(await git(dir, "rev-parse", "HEAD"));
    expect(info.commits.map((c) => c.message)).toEqual(["chore: c", "fix(PROJ-2498): b", "feat(M02F00720): a"]);
    expect(info.commits[1]!.jira).toEqual(["PROJ-2498"]);
    expect(info.commits[2]!.features).toEqual(["M02F00720"]);
    expect(info.commits[2]!.jira).toEqual([]);
    // fallback: branch tokens only reach HEAD
    expect(info.commits[0]!.jira).toEqual(["PROJ-2498"]);
    expect(info.commits[0]!.author).toBe("Tester");
    expect(info.commits[0]!.date).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}[+-]\d{2}:\d{2}$/);
    expect(info.commits[0]!.files).toEqual(["c.txt"]);
    expect(await changedFilesSince(dir, first)).toEqual(["b.txt", "c.txt"]);
  });

  test("branch tokens reach only commits unique to the branch when main exists", async () => {
    const dir = await initRepo("main");
    await commit(dir, "a.txt", "chore: a");
    await git(dir, "checkout", "-q", "-b", "fix/PROJ-2498-x");
    await commit(dir, "b.txt", "feat(M02F00720): b");
    await commit(dir, "c.txt", "chore: c");
    const { commits } = await gitInfo(dir, cfg);
    expect(commits[0]!.jira).toEqual(["PROJ-2498"]);
    expect(commits[1]!.jira).toEqual(["PROJ-2498"]);
    expect(commits[1]!.features).toEqual(["M02F00720"]);
    expect(commits[2]!.jira).toEqual([]);
  });

  test("single commit: no ancestors, no remote uses directory name, pipe in subject", async () => {
    const dir = await initRepo("main", false);
    await commit(dir, "a.txt", "fix: a | b");
    const info = await gitInfo(dir, cfg);
    expect(info.ancestors).toEqual([]);
    expect(info.repo).toBe(dir.split("/").pop()!);
    expect(info.commits[0]!.message).toBe("fix: a | b");
  });

  test("repo name from remote url (ssh and https)", async () => {
    const dir = await initRepo("main", false);
    await commit(dir, "a.txt", "chore: a");
    await git(dir, "remote", "add", "origin", "git@gitlab.com:dhs-backend/his-server.git");
    expect((await gitInfo(dir, cfg)).repo).toBe("his-server");
    await git(dir, "remote", "set-url", "origin", "https://gitlab.com/a/b/his-server.git");
    expect((await gitInfo(dir, cfg)).repo).toBe("his-server");
  });

  test("detached HEAD reports branch HEAD", async () => {
    const dir = await initRepo("main", false);
    const h = await commit(dir, "a.txt", "chore: a");
    await git(dir, "checkout", "-q", "--detach", h);
    expect((await gitInfo(dir, cfg)).branch).toBe("HEAD");
  });

  test("merge commit has no files and does not break parsing", async () => {
    const dir = await initRepo("main", false);
    await commit(dir, "a.txt", "chore: a");
    await git(dir, "checkout", "-q", "-b", "side");
    await commit(dir, "b.txt", "chore: b");
    await git(dir, "checkout", "-q", "main");
    await commit(dir, "c.txt", "chore: c");
    await git(dir, "merge", "-q", "--no-ff", "-m", "Merge side", "side");
    const { commits } = await gitInfo(dir, cfg);
    expect(commits[0]!.message).toBe("Merge side");
    expect(commits[0]!.files).toEqual([]);
    expect(commits.length).toBe(4);
  });

  test("git failure throws with stderr", async () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-nogit-"));
    dirs.push(dir);
    await expect(gitInfo(dir, cfg)).rejects.toThrow(/not a git repository/i);
  });
});
