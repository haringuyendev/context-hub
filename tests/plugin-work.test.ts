import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { startJournal, type Journal } from "../plugin/core/journal";
import type { RepoContext } from "../plugin/core/repo";
import { noteRefs, sessionWork, unnoted } from "../plugin/core/work";

const FEATURE_REGEX = "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])";
const dirs: string[] = [];
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};
const put = (root: string, rel: string, text = "x") => {
  mkdirSync(dirname(join(root, rel)), { recursive: true });
  writeFileSync(join(root, rel), text);
};
const commit = (root: string, rel: string, message: string, email = "t@example.com") => {
  put(root, rel, message);
  git(root, "add", "--", rel);
  git(root, "-c", `user.email=${email}`, "commit", "-q", "-m", message);
};

function makeRepo(branch = "main"): RepoContext {
  const root = mkdtempSync(join(tmpdir(), "ctxhub-work-"));
  dirs.push(root);
  git(root, "init", "-q", "-b", branch);
  git(root, "config", "user.email", "t@example.com");
  git(root, "config", "user.name", "T");
  commit(root, "a.cs", "init");
  return {
    root, workdir: join(root, ".ctxhub"), branch, head: git(root, "rev-parse", "HEAD"),
    cfg: { project: "p", repo: "r", origin: "", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: FEATURE_REGEX },
  };
}

describe("session work", () => {
  test("session work counts tool edits, new dirty files and session commits", async () => {
    const ctx = makeRepo();
    const j = await startJournal(ctx, "s1");
    put(ctx.root, "x1.cs");
    git(ctx.root, "add", "x1.cs");
    git(ctx.root, "commit", "-q", "-m", "add x1");
    put(ctx.root, "x2.cs");
    put(ctx.root, "y.cs"); // written by a shell command, not through a tool
    j.edited = ["x1.cs", "x2.cs"];
    const work = await sessionWork(ctx, j);
    expect(work.files.sort()).toEqual(["x1.cs", "x2.cs", "y.cs"]);
    expect(work.commits).toHaveLength(1);
    expect(work.dirty).toBe(true);
  });

  test("pulled commits and files dirty before the session do not count", async () => {
    const ctx = makeRepo();
    put(ctx.root, "old-dirty.cs");
    const j = await startJournal(ctx, "s1");
    for (const n of [1, 2, 3]) commit(ctx.root, `theirs${n}.cs`, `theirs ${n}`, "other@example.com");
    put(ctx.root, "mine.cs");
    const work = await sessionWork(ctx, j);
    expect(work.files).toEqual(["mine.cs"]);
    expect(work.commits).toEqual([]);
  });

  test("a new file inside a new directory is listed by its own path", async () => {
    const ctx = makeRepo();
    const j = await startJournal(ctx, "s1");
    put(ctx.root, "M02/M02F00720Service.cs");
    const work = await sessionWork(ctx, j);
    expect(work.files).toEqual(["M02/M02F00720Service.cs"]);
  });

  test("files under the workdir never count", async () => {
    const ctx = makeRepo();
    const j = await startJournal(ctx, "s1");
    put(ctx.root, ".ctxhub/outbox/n.json");
    j.edited = [join(ctx.workdir, "sessions", "s1.json"), join(ctx.root, "real.cs")];
    put(ctx.root, "real.cs");
    const work = await sessionWork(ctx, j);
    expect(work.files).toEqual(["real.cs"]);
  });

  test("a merge pull made in the session is not session work", async () => {
    const ctx = makeRepo();
    git(ctx.root, "checkout", "-q", "-b", "upstream");
    commit(ctx.root, "theirs.cs", "theirs", "other@example.com");
    git(ctx.root, "checkout", "-q", "main");
    commit(ctx.root, "local.cs", "local before the session");
    ctx.head = git(ctx.root, "rev-parse", "HEAD"); // the session starts here
    const j = await startJournal(ctx, "s1");
    git(ctx.root, "merge", "-q", "--no-ff", "--no-edit", "upstream"); // what `git pull` does without --rebase
    const work = await sessionWork(ctx, j);
    expect(work.commits).toEqual([]);
    expect(work.files).toEqual([]);
  });

  test("pull --rebase: an older local commit replayed in the session is not session work", async () => {
    const ctx = makeRepo();
    git(ctx.root, "checkout", "-q", "-b", "upstream");
    commit(ctx.root, "theirs.cs", "theirs", "other@example.com");
    git(ctx.root, "checkout", "-q", "main");
    put(ctx.root, "old-local.cs");
    git(ctx.root, "add", "old-local.cs");
    const past = { ...process.env, GIT_AUTHOR_DATE: "2020-01-01T00:00:00Z", GIT_COMMITTER_DATE: "2020-01-01T00:00:00Z" };
    const r = Bun.spawnSync(["git", "commit", "-q", "-m", "unpushed, older"], { cwd: ctx.root, env: past, stderr: "pipe" });
    expect(r.exitCode).toBe(0);
    const j = await startJournal(ctx, "s1");
    git(ctx.root, "rebase", "-q", "upstream"); // replays old-local.cs with a new committer date
    const work = await sessionWork(ctx, j);
    expect(work.files).toEqual([]);
    expect(work.commits).toEqual([]);
  });

  test("a committed file with a non-ASCII name is listed by its real path", async () => {
    const ctx = makeRepo();
    const j = await startJournal(ctx, "s1");
    commit(ctx.root, "tài-liệu.md", "thêm tài liệu");
    const work = await sessionWork(ctx, j);
    expect(work.files).toEqual(["tài-liệu.md"]);
    expect(work.commits).toHaveLength(1);
  });
});

describe("unnoted", () => {
  test("unnoted removes files and commits already noted", () => {
    const j = { noted_files: ["a.cs"], noted_head: "c2" } as Journal;
    const out = unnoted({ files: ["a.cs", "b.cs"], commits: ["c3", "c2", "c1"], dirty: true }, j);
    expect(out).toEqual({ files: ["b.cs"], commits: ["c3"], dirty: true });
    expect(unnoted({ files: ["a.cs"], commits: [], dirty: true }, j).dirty).toBe(false);
  });
});

describe("noteRefs", () => {
  test("noteRefs takes feature codes and tickets from branch, commit messages and paths", async () => {
    const ctx = makeRepo("fix/PROJ-2498-x");
    commit(ctx.root, "M02/M02F00720Service.cs", "fix PROJ-2498 and OPS-7");
    const hash = git(ctx.root, "rev-parse", "HEAD");
    const refs = await noteRefs(ctx, { files: ["M02/M02F00720Service.cs"], commits: [hash], dirty: false });
    expect(refs.tickets).toEqual(["PROJ-2498", "OPS-7"]);
    expect(refs.features).toEqual(["M02F00720"]);
    expect(refs.files).toEqual(["M02/M02F00720Service.cs"]);
    expect(refs.symbols).toEqual([]);
  });
});
