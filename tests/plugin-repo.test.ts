import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import type * as Src from "../src/notes";
import type * as SrcMemory from "../src/queries/memory";
import type * as SrcCommon from "../src/queries/common";
import type * as SrcRepos from "../src/repos";
import { createApp } from "../src/server";
import { hub } from "../plugin/core/hub";
import { loadJournal, outboxAdd, outboxFlush, saveJournal, startJournal } from "../plugin/core/journal";
import { mainWorktreeRoot, resolveRepo, type RepoContext } from "../plugin/core/repo";
import type * as Plugin from "../plugin/core/types";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

// Compile-time drift guard (checked by `bunx tsc --noEmit`): each pair must be identical.
type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
const sameTypes: [
  Same<Plugin.RepoConfig, SrcRepos.RepoConfig>,
  Same<Plugin.NoteRefs, Src.NoteRefs>,
  Same<Plugin.NoteSections, Src.NoteSections>,
  Same<Plugin.WorkNoteInput, Src.WorkNoteInput>,
  Same<Plugin.Stale, SrcMemory.Stale>,
  Same<Plugin.NoteView, SrcMemory.NoteView>,
  Same<Plugin.RepoStateView, SrcMemory.RepoStateView>,
  Same<Plugin.FileView, SrcMemory.FileView>,
  Same<Plugin.RecallItem, SrcMemory.RecallItem>,
  Same<Plugin.Source, SrcCommon.Source>,
] = [true, true, true, true, true, true, true, true, true, true];

const ENV_KEYS = ["CTXHUB_CONFIG_DIR", "CTXHUB_WORKDIR", "CTXHUB_TOKEN"] as const;
const savedEnv: Record<string, string | undefined> = {};
const dirs: string[] = [];
let server: ReturnType<typeof Bun.serve> | null = null;
let token: string;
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
function makeRepo(origin?: string): string {
  const root = tmp("repo");
  git(root, "init", "-q", "-b", "main");
  git(root, "config", "user.email", "t@example.com");
  git(root, "config", "user.name", "T");
  writeFileSync(join(root, "a.txt"), "x");
  git(root, "add", ".");
  git(root, "commit", "-q", "-m", "init");
  if (origin) git(root, "remote", "add", "origin", origin);
  return root;
}
const writeConfig = (url: string, withToken = true) => {
  writeFileSync(join(configDir, "config.json"), JSON.stringify({ server_url: url, mode: "local", install_dir: "/nonexistent" }));
  if (withToken) writeFileSync(join(configDir, "token"), token);
};
const ctxOf = (root: string, workdir: string): RepoContext => ({
  root, workdir, branch: "main", head: "h1",
  cfg: { project: "medviet", repo: "his", origin: "", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "" },
});
const NOTE = {
  project: "medviet", repo: "his", branch: "main", commit: "c1", session_id: "s1", auto: true, dirty: false,
  refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
};

beforeEach(async () => {
  for (const k of ENV_KEYS) savedEnv[k] = process.env[k];
  delete process.env.CTXHUB_TOKEN;
  delete process.env.CTXHUB_WORKDIR;
  configDir = tmp("cfg");
  process.env.CTXHUB_CONFIG_DIR = configDir;

  const db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')");
  token = createUser(db, "hai", "dev").token;
  const app = createApp({ db, dataDir: tmp("data") });
  server = Bun.serve({ port: 0, fetch: app.fetch });
  writeConfig(`http://localhost:${server.port}`);
  // Enrol a repo through the real route.
  const res = await hub("POST", "/api/repos", {
    project: "medviet", repo: "his", origin: "git@example.com:org/his.git",
    conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "",
  });
  expect(res).not.toBeNull();
});

afterEach(() => {
  server?.stop(true);
  server = null;
  for (const k of ENV_KEYS) {
    if (savedEnv[k] === undefined) delete process.env[k];
    else process.env[k] = savedEnv[k];
  }
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("resolveRepo", () => {
  test("recognises a repo by origin without ctxhub.json", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    const ctx = await resolveRepo(root);
    expect(ctx?.cfg.project).toBe("medviet");
    expect(ctx?.cfg.repo).toBe("his");
    const cached = JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8"));
    expect(cached.project).toBe("medviet");
    expect(cached.server_url).toBe(`http://localhost:${server!.port}`);
    expect(Date.now() - Date.parse(cached.fetched_at)).toBeLessThan(10_000);
    const exclude = readFileSync(join(root, ".git", "info", "exclude"), "utf8").split("\n");
    expect(exclude).toContain(".ctxhub/");
    await resolveRepo(root);
    expect(readFileSync(join(root, ".git", "info", "exclude"), "utf8").split("\n").filter((l) => l === ".ctxhub/")).toHaveLength(1);
  });

  test("uses ctxhub.json without calling the hub", async () => {
    const root = makeRepo("https://example.com/other/unknown.git");
    writeFileSync(join(root, "ctxhub.json"), JSON.stringify({ project: "p", repo: "r", conventions: "generic" }));
    server!.stop(true);
    const ctx = await resolveRepo(root);
    expect(ctx?.cfg).toMatchObject({ project: "p", repo: "r", conventions: "generic", default_branch: "main" });
    expect(ctx?.head).toBe(git(root, "rev-parse", "HEAD"));
  });

  test("unknown repo resolves to null and writes nothing", async () => {
    const root = makeRepo("https://example.com/org/unknown.git");
    expect(await resolveRepo(root)).toBeNull();
    expect(existsSync(join(root, ".ctxhub"))).toBe(false);
    expect(existsSync(join(root, ".git", "info", "exclude")) ? readFileSync(join(root, ".git", "info", "exclude"), "utf8") : "").not.toContain(".ctxhub");
  });

  test("a repo with no origin resolves to null", async () => {
    expect(await resolveRepo(makeRepo())).toBeNull();
  });

  test("uses the cached repo.json when the hub is down", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    expect((await resolveRepo(root))?.cfg.project).toBe("medviet");
    // Stale cache + hub down: still served from the cache.
    const file = join(root, ".ctxhub", "repo.json");
    const cached = JSON.parse(readFileSync(file, "utf8"));
    cached.fetched_at = new Date(Date.now() - 48 * 3600_000).toISOString();
    writeFileSync(file, JSON.stringify(cached));
    server!.stop(true);
    expect((await resolveRepo(root))?.cfg.project).toBe("medviet");
  });

  test("a fresh repo.json is used without asking the hub", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    await resolveRepo(root);
    server!.stop(true);
    expect((await resolveRepo(root))?.cfg.repo).toBe("his");
  });

  test("a fresh repo.json written by enrol is git-excluded on the next resolve", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    mkdirSync(join(root, ".ctxhub"), { recursive: true });
    writeFileSync(join(root, ".ctxhub", "repo.json"), JSON.stringify({ project: "medviet", repo: "his", fetched_at: new Date().toISOString() }));
    server!.stop(true);
    expect((await resolveRepo(root))?.cfg.repo).toBe("his");
    expect(git(root, "status", "--porcelain", "-uall")).toBe("");
  });

  test("a fresh repo.json in a worktree is git-excluded too", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    const wt = join(tmp("wt"), "tree");
    git(root, "worktree", "add", "-q", "-b", "side", wt);
    mkdirSync(join(wt, ".ctxhub"), { recursive: true });
    writeFileSync(join(wt, ".ctxhub", "repo.json"), JSON.stringify({ project: "medviet", repo: "his", fetched_at: new Date().toISOString() }));
    expect((await resolveRepo(wt))?.cfg.repo).toBe("his");
    expect(git(wt, "status", "--porcelain", "-uall")).toBe("");
  });

  test("credentials in the origin URL are not sent to the hub or kept", async () => {
    const seen: string[] = [];
    const real = `http://localhost:${server!.port}`;
    const spy = Bun.serve({ port: 0, fetch: (req) => { seen.push(req.url); const u = new URL(req.url); return fetch(real + u.pathname + u.search, { headers: req.headers }); } });
    try {
      writeConfig(`http://localhost:${spy.port}`);
      const root = makeRepo("https://user:made-up-secret@example.com/org/his.git");
      const ctx = await resolveRepo(root);
      expect(ctx?.cfg.repo).toBe("his");
      expect(seen.length).toBeGreaterThan(0);
      expect(seen.join("\n")).not.toContain("made-up-secret");
      expect(ctx!.cfg.origin).toBe("https://example.com/org/his.git");
      expect(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8")).not.toContain("made-up-secret");
    } finally {
      spy.stop(true);
    }
  });

  test("not a git repo resolves to null", async () => {
    expect(await resolveRepo(tmp("plain"))).toBeNull();
  });

  test("CTXHUB_WORKDIR outside the repo leaves .git/info/exclude alone", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    const workdir = tmp("work");
    process.env.CTXHUB_WORKDIR = workdir;
    expect((await resolveRepo(root))?.workdir).toBe(workdir);
    expect(existsSync(join(workdir, "repo.json"))).toBe(true);
    expect(existsSync(join(root, ".ctxhub"))).toBe(false);
    const exclude = join(root, ".git", "info", "exclude");
    expect(existsSync(exclude) ? readFileSync(exclude, "utf8") : "").not.toContain(".ctxhub");
  });

  test("works from a git worktree", async () => {
    const root = makeRepo("https://example.com/org/his.git");
    const wt = join(tmp("wt"), "tree");
    git(root, "worktree", "add", "-q", "-b", "side", wt);
    const ctx = await resolveRepo(wt);
    expect(ctx?.cfg.project).toBe("medviet");
    expect(ctx?.branch).toBe("side");
    expect(readFileSync(join(git(wt, "rev-parse", "--git-common-dir").replace(/^(?!\/)/, wt + "/"), "info", "exclude"), "utf8")).toContain(".ctxhub/");
  });
});

describe("hub()", () => {
  test("returns null within 2 s when the server never answers", async () => {
    const silent = Bun.serve({ port: 0, fetch: () => new Promise<Response>(() => {}) });
    try {
      writeConfig(`http://localhost:${silent.port}`);
      const t0 = performance.now();
      expect(await hub("GET", "/api/state?project=a&repo=b")).toBeNull();
      expect(performance.now() - t0).toBeLessThan(2300);
    } finally {
      silent.stop(true);
    }
  });

  test("returns null on 401 and on connection refused", async () => {
    writeFileSync(join(configDir, "token"), "wrong-token");
    expect(await hub("GET", "/api/state?project=a&repo=b")).toBeNull();
    writeConfig(`http://localhost:${server!.port}`);
    const dead = server!.port;
    server!.stop(true);
    writeConfig(`http://localhost:${dead}`);
    expect(await hub("GET", "/api/repo?origin=x")).toBeNull();
  });

  test("makes no call without a config or a token", async () => {
    let calls = 0;
    const counting = Bun.serve({ port: 0, fetch: () => { calls++; return new Response("{}"); } });
    try {
      writeConfig(`http://localhost:${counting.port}`, false);
      rmSync(join(configDir, "token"), { force: true });
      expect(await hub("GET", "/x")).toBeNull();
      rmSync(join(configDir, "config.json"));
      writeFileSync(join(configDir, "token"), token);
      expect(await hub("GET", "/x")).toBeNull();
      expect(calls).toBe(0);
    } finally {
      counting.stop(true);
    }
  });

  test("CTXHUB_TOKEN overrides the token file", async () => {
    writeFileSync(join(configDir, "token"), "wrong-token");
    process.env.CTXHUB_TOKEN = token;
    expect(await hub("GET", "/api/repo?origin=" + encodeURIComponent("https://example.com/org/his.git"))).toMatchObject({ project: "medviet" });
  });
});

describe("journal", () => {
  test("two sessions keep separate journals", async () => {
    const root = makeRepo();
    const ctx = ctxOf(root, join(tmp("w"), ".ctxhub"));
    const s1 = await startJournal(ctx, "s1");
    await startJournal(ctx, "s2");
    expect(readdirSync(join(ctx.workdir, "sessions")).sort()).toEqual(["s1.json", "s2.json"]);
    expect(s1.start_head).toBe("h1");
    saveJournal(ctx, { ...s1, edited: ["a.cs"] });
    expect(loadJournal(ctx, "s1")?.edited).toEqual(["a.cs"]);
    expect(loadJournal(ctx, "s2")?.edited).toEqual([]);
    expect(loadJournal(ctx, "nope")).toBeNull();
  });

  test("startJournal records files that are already dirty", async () => {
    const root = makeRepo();
    writeFileSync(join(root, "a.txt"), "changed");
    writeFileSync(join(root, "new.txt"), "n");
    const j = await startJournal(ctxOf(root, join(tmp("w"), ".ctxhub")), "s1");
    expect(j.start_dirty.sort()).toEqual(["a.txt", "new.txt"]);
  });

  test("startJournal returns an existing journal unchanged", async () => {
    const ctx = ctxOf(makeRepo(), join(tmp("w"), ".ctxhub"));
    const first = await startJournal(ctx, "s1");
    saveJournal(ctx, { ...first, edited: ["a.cs"], injected: ["k1"], file_hinted: ["a.cs"], last_note_at: "t", noted_files: ["a.cs"], noted_head: "h" });
    const again = await startJournal(ctx, "s1");
    expect(again.edited).toEqual(["a.cs"]);
    expect(again.injected).toEqual(["k1"]);
    expect(again.noted_head).toBe("h");
    expect(loadJournal(ctx, "s1")).toEqual(again);
  });

  test("start_dirty holds plain paths for renames, spaces and non-ASCII names", async () => {
    const root = makeRepo();
    writeFileSync(join(root, "old name.txt"), "o");
    git(root, "add", ".");
    git(root, "commit", "-q", "-m", "more");
    git(root, "mv", "old name.txt", "new name.txt");
    writeFileSync(join(root, "có dấu.txt"), "v");
    writeFileSync(join(root, "a b.txt"), "s");
    const j = await startJournal(ctxOf(root, join(tmp("w"), ".ctxhub")), "s1");
    expect(j.start_dirty.sort()).toEqual(["a b.txt", "có dấu.txt", "new name.txt"].sort());
  });

  test("saveJournal never throws", () => {
    const base = tmp("w");
    writeFileSync(join(base, ".ctxhub"), "a file where the workdir should be");
    const ctx = ctxOf(makeRepo(), join(base, ".ctxhub"));
    expect(() => saveJournal(ctx, { session_id: "s1", started_at: "", start_head: "", start_dirty: [], edited: [], injected: [], file_hinted: [], noted_files: [] })).not.toThrow();
  });

  test("session_id with path characters cannot escape the sessions dir", async () => {
    const base = tmp("w");
    const ctx = ctxOf(makeRepo(), join(base, ".ctxhub"));
    await startJournal(ctx, "../x");
    await startJournal(ctx, "a/b\\c".repeat(40));
    expect(existsSync(join(base, "x.json"))).toBe(false);
    const files = readdirSync(join(ctx.workdir, "sessions"));
    expect(files).toHaveLength(2);
    for (const f of files) expect(f).toMatch(/^[A-Za-z0-9_-]{1,100}\.json$/);
    expect(loadJournal(ctx, "../x")?.session_id).toBe("../x");
    expect(readdirSync(join(ctx.workdir, "sessions")).some((f) => f.endsWith(".tmp"))).toBe(false);
  });
});

describe("outbox", () => {
  test("the 2 s budget covers the whole flush when the hub never answers", async () => {
    // First request is answered with an error after 1 s, later ones never: a per-call timeout alone would allow 3 s.
    let seen = 0;
    const silent = Bun.serve({
      port: 0,
      fetch: async () => {
        if (seen++ === 0) { await Bun.sleep(1000); return new Response("{}", { status: 500 }); }
        return new Promise<Response>(() => {});
      },
    });
    try {
      writeConfig(`http://localhost:${silent.port}`);
      const ctx = ctxOf(makeRepo(), join(tmp("w"), ".ctxhub"));
      outboxAdd(ctx, NOTE);
      outboxAdd(ctx, { ...NOTE, session_id: "s2" });
      const t0 = performance.now();
      expect(await outboxFlush(ctx)).toBe(0);
      expect(performance.now() - t0).toBeLessThan(2300);
      expect(readdirSync(join(ctx.workdir, "outbox"))).toHaveLength(2);
    } finally {
      silent.stop(true);
    }
  });

  test("keeps a note when the hub is down and sends it later", async () => {
    const ctx = ctxOf(makeRepo(), join(tmp("w"), ".ctxhub"));
    const port = server!.port;
    const live = readFileSync(join(configDir, "config.json"), "utf8");
    server!.stop(true);
    writeConfig(`http://localhost:${port}`);
    outboxAdd(ctx, NOTE);
    expect(await outboxFlush(ctx)).toBe(0);
    expect(readdirSync(join(ctx.workdir, "outbox"))).toHaveLength(1);

    const db = openDb(":memory:");
    token = createUser(db, "hai", "dev").token;
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')");
    server = Bun.serve({ port: 0, fetch: createApp({ db, dataDir: tmp("data") }).fetch });
    writeConfig(`http://localhost:${server.port}`);
    expect(live).toContain("server_url");
    expect(await hub("POST", "/api/repos", {
      project: "medviet", repo: "his", origin: "git@example.com:org/his.git",
      conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "",
    })).not.toBeNull();
    expect(await outboxFlush(ctx)).toBe(1);
    expect(readdirSync(join(ctx.workdir, "outbox"))).toHaveLength(0);
    expect(await outboxFlush(ctx)).toBe(0);
  });
});

describe("resolveRepo for a repo without a remote", () => {
  const enrolByPath = (repo: string, path: string) => hub("POST", "/api/repos", {
    project: "medviet", repo, origin: "", local_path: path,
    conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
  });

  test("a repo without an origin is recognised by its real path and the cache keeps the path", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    const ctx = await resolveRepo(root);
    expect(ctx?.cfg).toMatchObject({ project: "medviet", repo: "nogit", origin: "", local_path: root });
    expect(JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8"))).toMatchObject({ repo: "nogit", local_path: root });
    server!.stop(true);
    expect((await resolveRepo(root))?.cfg.repo).toBe("nogit"); // the fresh cache answers
  });

  test("a symlinked path to the repo resolves to the same repo", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    const link = join(tmp("links"), "link");
    symlinkSync(root, link);
    const ctx = await resolveRepo(link);
    expect(ctx?.cfg.repo).toBe("nogit");
    expect(ctx?.root).toBe(root);
  });

  test("a cache copied to another folder is not trusted for that folder", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    await resolveRepo(root);
    const copy = realpathSync(makeRepo());
    mkdirSync(join(copy, ".ctxhub"), { recursive: true });
    writeFileSync(join(copy, ".ctxhub", "repo.json"), readFileSync(join(root, ".ctxhub", "repo.json")));
    expect(await resolveRepo(copy)).toBeNull();
  });

  test("a repo enrolled by path that later gains a remote is still found", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    await resolveRepo(root);
    git(root, "remote", "add", "origin", "https://example.com/org/new-remote.git");
    const file = join(root, ".ctxhub", "repo.json");
    const cached = JSON.parse(readFileSync(file, "utf8"));
    cached.fetched_at = new Date(Date.now() - 48 * 3600_000).toISOString(); // stale: the hub is asked again
    writeFileSync(file, JSON.stringify(cached));
    expect((await resolveRepo(root))?.cfg.repo).toBe("nogit");
  });

  /** A linked worktree of `root`, in a folder of its own. */
  const worktreeOf = (root: string, branch = "side") => {
    const wt = join(realpathSync(tmp("wt")), branch);
    git(root, "worktree", "add", "-q", "-b", branch, wt);
    return wt;
  };

  test("a linked worktree resolves to the main repo and its cache names the main path", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    const wt = worktreeOf(root);
    const ctx = await resolveRepo(wt);
    expect(ctx).toMatchObject({ root: wt, branch: "side", cfg: { repo: "nogit", local_path: root } });
    expect(JSON.parse(readFileSync(join(wt, ".ctxhub", "repo.json"), "utf8"))).toMatchObject({ repo: "nogit", local_path: root });
    server!.stop(true);
    expect((await resolveRepo(wt))?.cfg.repo).toBe("nogit"); // the fresh cache answers without the hub
  });

  test("a worktree whose main repo is not enrolled stays silent", async () => {
    const root = realpathSync(makeRepo());
    const wt = worktreeOf(root);
    expect(await resolveRepo(wt)).toBeNull();
    expect(existsSync(join(wt, ".ctxhub", "repo.json"))).toBe(false);
  });

  test("a copied folder of a remoteless repo is still a different repo", async () => {
    const root = realpathSync(makeRepo());
    await enrolByPath("nogit", root);
    expect((await resolveRepo(root))?.cfg.repo).toBe("nogit");
    const copy = join(realpathSync(tmp("copy")), "copy");
    cpSync(root, copy, { recursive: true }); // its own .git folder, and the cache with it
    expect(await resolveRepo(copy)).toBeNull();
  });

  test("a worktree enrolled under its own path before worktrees shared an identity does not disturb the main repo", async () => {
    const root = realpathSync(makeRepo());
    const wt = worktreeOf(root);
    await enrolByPath("nogit", root);
    await enrolByPath("old-worktree", wt);
    expect((await resolveRepo(root))?.cfg.repo).toBe("nogit");
    expect((await resolveRepo(wt))?.cfg.repo).toBe("nogit");
  });

  test("the main-worktree lookup starts no process on the hot path", () => {
    const root = realpathSync(makeRepo());
    const wt = worktreeOf(root);
    const bare = join(realpathSync(tmp("bare")), "r.git");
    git(root, "clone", "-q", "--bare", root, bare);
    const bareWt = join(realpathSync(tmp("wt")), "b");
    git(bare, "worktree", "add", "-q", bareWt, "main");
    const { spawn, spawnSync } = Bun;
    const started: string[] = [];
    Bun.spawn = ((...a: unknown[]) => { started.push(String(a[0])); throw new Error("process started"); }) as unknown as typeof Bun.spawn;
    Bun.spawnSync = ((...a: unknown[]) => { started.push(String(a[0])); throw new Error("process started"); }) as unknown as typeof Bun.spawnSync;
    try {
      expect(mainWorktreeRoot(wt)).toBe(root);
      expect(mainWorktreeRoot(root)).toBe(root);
      expect(mainWorktreeRoot(bareWt)).toBe(realpathSync(bare)); // the git directory of a bare repo is its identity
    } finally {
      Bun.spawn = spawn;
      Bun.spawnSync = spawnSync;
    }
    expect(started).toEqual([]);
  });
});

describe("hooks in a path-enrolled repo", () => {
  let h: Harness;
  beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
  afterEach(() => h.stop());

  const enrolled = async () => {
    const root = realpathSync(h.makeRepo(null));
    await h.call("POST", "/api/repos", {
      project: "medviet", repo: "nogit", origin: "", local_path: root,
      conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
    });
    return root;
  };
  const note = (over: Record<string, unknown> = {}) => ({
    ...h.noteInput(1), repo: "nogit", ...over,
  });

  test("session start in a path-enrolled repo injects the state block", async () => {
    const root = await enrolled();
    await h.postNote(note());
    const run = await h.runHook(h.sessionStart(root));
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(text).toContain("medviet/nogit");
    expect(text).toContain("Đang làm dở số 1");
  });

  test("a session in a linked worktree of a remoteless repo gets the main repo's notes", async () => {
    const root = await enrolled();
    const wt = join(realpathSync(h.tmp("wt")), "side");
    git(root, "worktree", "add", "-q", "-b", "side", wt);
    await h.postNote(note({ branch: "main" }));
    await h.postNote(note({ ...h.noteInput(2), repo: "nogit", branch: "side" }));
    const run = await h.runHook(h.sessionStart(wt, "sess-w"), { CTXHUB_WORKDIR: "" }); // the worktree keeps its own .ctxhub/
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(text).toContain("medviet/nogit");
    // "- <date> <branch> @<commit>": the worktree's own branch first, then the main repo's
    expect([...text.matchAll(/^(?:\[[^\]]+\] )?- \S+ (\S+) @/gm)].map((m) => m[1])).toEqual(["side", "main"]);
    // the pending-note file line names a file under the worktree's .ctxhub/ and is the one allowed path
    const rest = text.split("\n").filter((l) => !l.includes(join(wt, ".ctxhub", "notes"))).join("\n");
    expect(rest).not.toContain(root);
    expect(rest).not.toContain(wt);
  });

  test("the absolute path is not in the state block, the recall block or a submitted note", async () => {
    const root = await enrolled();
    await h.postNote(note({ sections: { doing: "billing export", done: "", decisions: "", abandoned: "", pointers: "", next: "billing export" } }));
    const start = await h.runHook(h.sessionStart(root));
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: join(root, "a.txt") } });
    const recall = await h.runHook(h.prompt(root, "continue the billing export"));
    expect(contextOf(recall.stdout)).not.toBeNull();
    const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
    delete env.CTXHUB_TOKEN;
    const stop = Bun.spawn([process.execPath, resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts")], {
      env: env as Record<string, string>,
      stdin: new TextEncoder().encode(JSON.stringify({ session_id: "sess-a", cwd: root, hook_event_name: "Stop", stop_hook_active: false })),
      stdout: "pipe", stderr: "pipe",
    });
    await stop.exited;
    const state = JSON.stringify(await h.call("GET", "/api/state?project=medviet&repo=nogit&branch=main"));
    // The pending-note file line names a file under the repo's .ctxhub/; that line is the one allowed path.
    const strip = (s: string) => s.split("\n").filter((l) => !l.includes(join(h.workdir, "notes"))).join("\n");
    for (const out of [strip(contextOf(start.stdout)!), strip(contextOf(recall.stdout)!), state]) expect(out).not.toContain(root);
  });
});
