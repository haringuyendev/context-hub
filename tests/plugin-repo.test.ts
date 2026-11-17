import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import type * as Src from "../src/notes";
import type * as SrcMemory from "../src/queries/memory";
import type * as SrcCommon from "../src/queries/common";
import type * as SrcRepos from "../src/repos";
import { createApp } from "../src/server";
import { hub } from "../plugin/core/hub";
import { loadJournal, outboxAdd, outboxFlush, saveJournal, startJournal } from "../plugin/core/journal";
import { resolveRepo, type RepoContext } from "../plugin/core/repo";
import type * as Plugin from "../plugin/core/types";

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
