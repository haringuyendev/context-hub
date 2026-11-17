import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { findRepoByPath, listRepos } from "../src/repos";
import { createApp } from "../src/server";

const CLI = resolve(import.meta.dir, "..", "engine", "cli.ts");
const HIS = "git@example.com:org/his-server.git";
const BILLING = "git@example.com:org/billing.git";

const dirs: string[] = [];
let db: ReturnType<typeof openDb>;
let server: ReturnType<typeof Bun.serve>;
let configDir: string;

const tmp = (prefix: string) => {
  const d = mkdtempSync(join(tmpdir(), `ctxhub-${prefix}-`));
  dirs.push(d);
  return d;
};
const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};
/** A repo at `root` with one commit; `origin` null means no remote. */
function makeRepo(root: string, origin: string | null, commit = true): string {
  mkdirSync(root, { recursive: true });
  git(root, "init", "-q", "-b", "main");
  git(root, "config", "user.email", "t@example.com");
  git(root, "config", "user.name", "T");
  if (commit) {
    writeFileSync(join(root, "a.txt"), "a");
    git(root, "add", "a.txt");
    git(root, "commit", "-q", "-m", "init");
  }
  if (origin) git(root, "remote", "add", "origin", origin);
  return root;
}

beforeEach(() => {
  db = openDb(":memory:");
  const token = createUser(db, "owner", "admin").token;
  server = Bun.serve({ port: 0, fetch: createApp({ db, dataDir: tmp("data") }).fetch });
  configDir = tmp("cfg");
  writeFileSync(join(configDir, "config.json"), JSON.stringify({ server_url: `http://127.0.0.1:${server.port}`, mode: "local", install_dir: "/nonexistent" }));
  writeFileSync(join(configDir, "token"), token);
});
afterEach(() => {
  server.stop(true);
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

async function enroll(args: string[], env: Record<string, string> = {}) {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: configDir, ...env };
  delete e.CTXHUB_TOKEN;
  delete e.CTXHUB_URL;
  const proc = Bun.spawn(["bun", CLI, "enroll", ...args], { env: e as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: "ignore" });
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  return { stdout, stderr, code };
}

describe("ctxhub-index enroll", () => {
  test("enroll --all registers three repos", async () => {
    const parent = join(tmp("scan"), "my repos"); // a space in the path
    makeRepo(join(parent, "his-server"), HIS);
    makeRepo(join(parent, "no-origin"), null);
    const base = makeRepo(tmp("base"), BILLING);
    mkdirSync(join(parent, "deep", "er"), { recursive: true });
    git(base, "worktree", "add", "-q", "-b", "wt", join(parent, "deep", "er", "wt"));
    expect(statSync(join(parent, "deep", "er", "wt", ".git")).isFile()).toBe(true);

    const r = await enroll(["--project", "medviet", "--all", parent]);
    expect(r.code).toBe(0); // R29: a repo without a remote is enrolled by its path
    const repos = listRepos(db).map((x) => [x.repo, x.conventions, x.project]).sort();
    expect(repos).toEqual([["billing", "generic", "medviet"], ["his-server", "his-server", "medviet"], ["no-origin", "generic", "medviet"]]);
    const lines = (r.stdout + r.stderr).trim().split("\n");
    expect(lines).toHaveLength(3);
    expect(lines.filter((l) => l.includes("no-origin") && l.includes("origin"))).toHaveLength(1);
  });

  test("enroll writes repo.json and no ctxhub.json", async () => {
    const root = makeRepo(tmp("repo"), HIS);
    const workdir = tmp("work");
    const r = await enroll(["--project", "medviet", "--repo", root, "--conventions", "generic"], { CTXHUB_WORKDIR: workdir });
    expect(r.code).toBe(0);
    expect(existsSync(join(root, "ctxhub.json"))).toBe(false);
    const cached = JSON.parse(readFileSync(join(workdir, "repo.json"), "utf8"));
    expect(cached).toMatchObject({ project: "medviet", repo: "his-server", conventions: "generic", default_branch: "main" });
    expect(Array.isArray(cached.exclude)).toBe(true);
    expect(Number.isNaN(Date.parse(cached.fetched_at))).toBe(false);
    expect(listRepos(db)[0]).toMatchObject({ project: "medviet", repo: "his-server", conventions: "generic" });
  });

  test("after enroll, git status does not show .ctxhub/", async () => {
    const root = makeRepo(tmp("repo"), HIS);
    const r = await enroll(["--project", "medviet", "--repo", root]);
    expect(r.code).toBe(0);
    expect(existsSync(join(root, ".ctxhub", "repo.json"))).toBe(true);
    expect(git(root, "status", "--porcelain", "-uall")).toBe("");
  });

  test("credentials in the origin URL are not sent to the hub, written or printed", async () => {
    const seen: string[] = [];
    const fake = Bun.serve({
      port: 0,
      async fetch(req) {
        seen.push(req.url, await req.text());
        return Response.json({ created: true });
      },
    });
    try {
      writeFileSync(join(configDir, "config.json"), JSON.stringify({ server_url: `http://127.0.0.1:${fake.port}`, mode: "remote" }));
      const root = makeRepo(tmp("repo"), "https://user:made-up-secret@example.test/group/repo.git");
      const r = await enroll(["--project", "medviet", "--repo", root]);
      expect(r.code).toBe(0);
      expect(seen.join("\n")).not.toContain("made-up-secret");
      expect(JSON.parse(seen[1]!).origin).toBe("https://example.test/group/repo.git");
      expect(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8")).not.toContain("made-up-secret");
      expect(r.stdout + r.stderr).not.toContain("made-up-secret");
    } finally {
      fake.stop(true);
    }
  });

  test("two checkouts of one origin enrol as one repo", async () => {
    const a = makeRepo(tmp("a"), HIS);
    const b = makeRepo(tmp("b"), "https://Example.com/org/his-server");
    expect((await enroll(["--project", "medviet", "--repo", a])).code).toBe(0);
    const second = await enroll(["--project", "medviet", "--repo", b]);
    expect(second.code).toBe(0);
    expect(listRepos(db)).toHaveLength(1);
    expect(second.stdout).toContain("cập nhật");
  });

  test("an origin already in another project is reported and exits 1", async () => {
    const a = makeRepo(tmp("a"), HIS);
    expect((await enroll(["--project", "one", "--repo", a])).code).toBe(0);
    const r = await enroll(["--project", "two", "--repo", a]);
    expect(r.code).toBe(1);
    expect(r.stdout + r.stderr).toContain("origin_in_other_project");
  });

  test("enroll skips a path that is not a git repo and a repo with no commits, and continues", async () => {
    const parent = tmp("scan");
    makeRepo(join(parent, "fresh"), HIS, false);
    makeRepo(join(parent, "good"), BILLING);
    const plain = join(parent, "plain");
    mkdirSync(plain);
    const notRepo = await enroll(["--project", "medviet", "--repo", plain]);
    expect(notRepo.code).toBe(0); // R30: a folder that is not a git repo is enrolled as a folder
    expect(notRepo.stdout).toContain("folder");

    const r = await enroll(["--project", "medviet", "--all", parent]);
    expect(r.code).toBe(1);
    expect(listRepos(db).map((x) => x.repo).sort()).toEqual(["billing", "plain"]); // --all adds only the repos
    expect(r.stdout + r.stderr).toContain("chưa có commit");
  });

  test("--all on a folder with no repos exits 1", async () => {
    const r = await enroll(["--project", "medviet", "--all", tmp("empty")]);
    expect(r.code).toBe(1);
    expect(r.stderr).toContain("không có repo git");
  });

  test("--git-hooks installs three hooks and keeps an existing one", async () => {
    const fresh = makeRepo(tmp("fresh"), HIS);
    expect((await enroll(["--project", "medviet", "--repo", fresh, "--git-hooks"])).code).toBe(0);
    for (const name of ["post-commit", "post-merge", "post-rewrite"]) {
      const file = join(fresh, ".git", "hooks", name);
      expect(statSync(file).mode & 0o111).not.toBe(0);
      expect(readFileSync(file, "utf8")).toContain("submit --repo");
    }

    const kept = makeRepo(tmp("kept"), BILLING);
    mkdirSync(join(kept, ".git", "hooks"), { recursive: true });
    writeFileSync(join(kept, ".git", "hooks", "post-commit"), "#!/bin/sh\necho mine\n", { mode: 0o755 });
    const r = await enroll(["--project", "medviet", "--repo", kept, "--git-hooks"]);
    expect(r.code).toBe(0);
    expect(readFileSync(join(kept, ".git", "hooks", "post-commit"), "utf8")).toBe("#!/bin/sh\necho mine\n");
    expect(existsSync(join(kept, ".git", "hooks", "post-merge"))).toBe(true);
    expect(existsSync(join(kept, ".git", "hooks", "post-rewrite"))).toBe(true);
  });

  test("without --git-hooks no hook is installed", async () => {
    const root = makeRepo(tmp("repo"), HIS);
    expect((await enroll(["--project", "medviet", "--repo", root])).code).toBe(0);
    expect(existsSync(join(root, ".git", "hooks", "post-commit"))).toBe(false);
  });
});

describe("ctxhub-index enroll without a remote", () => {
  test("enroll registers a git repo that has no remote under its folder name", async () => {
    const root = makeRepo(join(tmp("scan"), "my folder", "Tên thư mục"), null); // spaces and non-ASCII
    const real = realpathSync(root);
    const r = await enroll(["--project", "medviet", "--repo", root + "/"]); // trailing slash
    expect(r.code).toBe(0);
    expect(findRepoByPath(db, real)).toMatchObject({ project: "medviet", repo: "Tên thư mục", origin: "", local_path: real });
    const cached = JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8"));
    expect(cached).toMatchObject({ repo: "Tên thư mục", local_path: real });
    expect(git(root, "status", "--porcelain", "-uall")).toBe("");
    expect((await enroll(["--project", "medviet", "--repo", root])).stdout).toContain("cập nhật");
  });

  test("a symlinked path enrols the real path", async () => {
    const root = makeRepo(join(tmp("scan"), "real"), null);
    const link = join(tmp("links"), "link");
    symlinkSync(root, link);
    expect((await enroll(["--project", "medviet", "--repo", link])).code).toBe(0);
    expect(listRepos(db).map((x) => x.local_path)).toEqual([realpathSync(root)]);
  });

  test("--name overrides the folder name", async () => {
    const root = makeRepo(join(tmp("scan"), "folder"), null);
    expect((await enroll(["--project", "medviet", "--repo", root, "--name", "billing"])).code).toBe(0);
    expect(listRepos(db).map((x) => x.repo)).toEqual(["billing"]);
  });

  test("--move rebinds a path repo that gained a remote to its origin and back, rewriting the checkout's cache", async () => {
    const root = makeRepo(join(tmp("scan"), "folder"), null);
    expect((await enroll(["--project", "medviet", "--repo", root, "--name", "billing"])).code).toBe(0);
    git(root, "remote", "add", "origin", BILLING.replace("billing", "billing-renamed"));
    const refused = await enroll(["--project", "medviet", "--repo", root, "--name", "billing"]);
    expect([refused.code, refused.stderr]).toEqual([1, expect.stringContaining("repo_name_taken")]);
    expect((await enroll(["--project", "medviet", "--repo", root, "--name", "billing", "--move"])).code).toBe(0);
    expect(listRepos(db).map((x) => [x.repo, x.origin, x.local_path])).toEqual([["billing", "example.com/org/billing-renamed", undefined]]);
    const cached = JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8"));
    expect(cached.repo).toBe("billing");
    expect("local_path" in cached).toBe(false);

    git(root, "remote", "remove", "origin");
    expect((await enroll(["--project", "medviet", "--repo", root, "--name", "billing", "--move"])).code).toBe(0);
    expect(listRepos(db).map((x) => [x.repo, x.local_path])).toEqual([["billing", realpathSync(root)]]);
    expect(JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8")).local_path).toBe(realpathSync(root));
  });

  test("--name and --move need --repo; --move rebinds after the folder moved", async () => {
    const parent = tmp("scan");
    const old = makeRepo(join(parent, "billing"), null);
    makeRepo(join(parent, "x"), null);
    expect((await enroll(["--project", "medviet", "--all", parent, "--name", "n"])).code).toBe(1);
    expect((await enroll(["--project", "medviet", "--all", parent, "--move"])).code).toBe(1);
    expect(listRepos(db)).toHaveLength(0);

    expect((await enroll(["--project", "medviet", "--repo", old])).code).toBe(0);
    const other = makeRepo(join(tmp("scan"), "billing"), null);
    const refused = await enroll(["--project", "medviet", "--repo", other]);
    expect(refused.code).toBe(1);
    expect(refused.stdout + refused.stderr).toContain("repo_name_taken");
    expect((await enroll(["--project", "medviet", "--repo", other, "--move"])).code).toBe(0);
    expect(listRepos(db).map((x) => x.local_path)).toEqual([realpathSync(other)]);
  });

  test("enroll --all also enrols the directory itself when it is a repo", async () => {
    const top = makeRepo(join(tmp("scan"), "top"), null);
    makeRepo(join(top, "inner"), HIS);
    const r = await enroll(["--project", "medviet", "--all", top]);
    expect(r.code).toBe(0);
    expect(listRepos(db).map((x) => x.repo).sort()).toEqual(["his-server", "top"]);
  });

  test("enroll --all on the three-repo folder now enrols all three", async () => {
    const parent = tmp("scan");
    makeRepo(join(parent, "a"), HIS);
    makeRepo(join(parent, "b"), null);
    makeRepo(join(parent, "c"), BILLING);
    const r = await enroll(["--project", "medviet", "--all", parent]);
    expect(r.code).toBe(0);
    expect(listRepos(db)).toHaveLength(3);
  });

  test("a linked worktree of a remoteless repo enrols as the same repo", async () => {
    const root = makeRepo(join(tmp("scan"), "main"), null);
    const wt = join(tmp("wt"), "feature");
    git(root, "worktree", "add", "-q", "-b", "side", wt);
    expect((await enroll(["--project", "medviet", "--repo", root, "--name", "billing"])).code).toBe(0);
    // no --name and no --move: the worktree is the same identity, so this is a plain update of the enrolled repo
    const r = await enroll(["--project", "medviet", "--repo", wt]);
    expect([r.code, r.stdout]).toEqual([0, expect.stringContaining("cập nhật")]);
    expect(listRepos(db).map((x) => [x.repo, x.local_path])).toEqual([["billing", realpathSync(root)]]);
    const cached = JSON.parse(readFileSync(join(wt, ".ctxhub", "repo.json"), "utf8"));
    expect(cached).toMatchObject({ repo: "billing", local_path: realpathSync(root) });
    expect(git(wt, "status", "--porcelain", "-uall")).toBe("");
  });

  test("enroll --all with a remoteless repo and its worktree gives one repo and exit 0", async () => {
    const parent = tmp("scan");
    const root = makeRepo(join(parent, "main"), null);
    git(root, "worktree", "add", "-q", "-b", "side", join(parent, "side"));
    const r = await enroll(["--project", "medviet", "--all", parent]);
    expect([r.code, r.stderr]).toEqual([0, ""]);
    expect(listRepos(db).map((x) => [x.repo, x.local_path])).toEqual([["main", realpathSync(root)]]);
  });

  test("a copied folder of a remoteless repo is enrolled as a different repo", async () => {
    const root = makeRepo(join(tmp("scan"), "main"), null);
    const copy = join(tmp("scan"), "main-copy");
    cpSync(root, copy, { recursive: true });
    expect((await enroll(["--project", "medviet", "--repo", root])).code).toBe(0);
    expect((await enroll(["--project", "medviet", "--repo", copy])).code).toBe(0);
    expect(listRepos(db).map((x) => x.local_path).sort()).toEqual([realpathSync(copy), realpathSync(root)].sort());
  });

  test("a folder that is not a git repo keeps its clear error", async () => {
    const plain = tmp("plain");
    const r = await enroll(["--project", "medviet", "--repo", plain]);
    expect(r.code).toBe(0); // R30: enrolled with the folder convention
    expect(listRepos(db).map((x) => x.conventions)).toEqual(["folder"]);
  });
});
