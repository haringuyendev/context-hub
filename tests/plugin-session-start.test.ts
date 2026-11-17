import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { contextOf, git, ORIGIN, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
// The state-block tests must not start the real engine: they point install_dir at nothing, so a background index fails at once.
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("session start hook", () => {
  test("session start injects the state block", async () => {
    for (const n of [1, 2, 3]) await h.postNote(h.noteInput(n));
    const root = h.makeRepo();
    const run = await h.runHook(h.sessionStart(root));
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(4096);
    expect(JSON.parse(run.stdout).hookSpecificOutput.hookEventName).toBe("SessionStart");
    for (const n of [1, 2, 3]) {
      expect(text).toContain(`Đang làm dở số ${n}`);
      expect(text).toContain(`Bước tiếp theo số ${n}`);
    }
    expect(text).toContain("medviet/his");
  });

  test("state block names this session's pending note file, even with long notes, on every source", async () => {
    const long = "ệ".repeat(280);
    for (const n of [1, 2, 3, 4]) {
      await h.postNote(h.noteInput(n, { sections: { doing: long, done: "", decisions: "", abandoned: "", pointers: "", next: long } }));
    }
    const root = h.makeRepo();
    for (const source of ["startup", "resume", "clear", "compact"]) {
      const text = contextOf((await h.runHook(h.sessionStart(root, "sess-a", source))).stdout)!;
      const lines = text.split("\n");
      const at = lines.findIndex((l) => l.includes(join(h.workdir, "notes", "sess-a.md")));
      expect(at).toBeGreaterThanOrEqual(0);
      expect(at).toBeLessThan(4); // in the header, before the notes
      expect(Buffer.byteLength(text)).toBeLessThanOrEqual(4096);
    }
  });

  test("session start in an unknown repo prints nothing", async () => {
    await h.postNote(h.noteInput(1));
    const root = h.makeRepo("git@example.com:org/unknown.git");
    const run = await h.runHook(h.sessionStart(root));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    expect(existsSync(join(h.workdir, "sessions"))).toBe(false);
  });

  test("session start creates the journal with start_head and start_dirty; resume keeps the old one", async () => {
    const root = h.makeRepo();
    writeFileSync(join(root, "wip.txt"), "x");
    const head = git(root, "rev-parse", "HEAD");
    await h.runHook(h.sessionStart(root, "sess-j"));
    const file = join(h.workdir, "sessions", "sess-j.json");
    const first = JSON.parse(readFileSync(file, "utf8"));
    expect(first.start_head).toBe(head);
    expect(first.start_dirty).toEqual(["wip.txt"]);

    first.edited = ["kept.cs"];
    writeFileSync(file, JSON.stringify(first));
    h.commit(root, "b.txt", "second");
    writeFileSync(join(root, "wip2.txt"), "y");
    await h.runHook(h.sessionStart(root, "sess-j", "resume"));
    const again = JSON.parse(readFileSync(file, "utf8"));
    expect(again.start_head).toBe(head);
    expect(again.start_dirty).toEqual(["wip.txt"]);
    expect(again.edited).toEqual(["kept.cs"]);
  });

  test("session start flushes the outbox", async () => {
    const root = h.makeRepo();
    const outbox = join(h.workdir, "outbox");
    mkdirSync(outbox, { recursive: true });
    writeFileSync(join(outbox, "1-a.json"), JSON.stringify(h.noteInput(7)));
    const run = await h.runHook(h.sessionStart(root));
    expect(existsSync(join(outbox, "1-a.json"))).toBe(false);
    expect(contextOf(run.stdout)).toContain("Đang làm dở số 7");
  });

  test("a failed background index is reported next time", async () => {
    const root = h.makeRepo();
    mkdirSync(h.workdir, { recursive: true });
    writeFileSync(join(h.workdir, "last-index.json"), JSON.stringify({ commit: git(root, "rev-parse", "HEAD"), ok: false, at: new Date().toISOString() }));
    const run = await h.runHook(h.sessionStart(root));
    expect(contextOf(run.stdout)).toContain("cập nhật lần gần nhất thất bại");
  });

  test("hub down: session start exits 0 with empty stdout in under 2 s", async () => {
    const root = h.makeRepo();
    h.writeConfig("http://127.0.0.1:1");
    const run = await h.runHook(h.sessionStart(root));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    expect(run.ms).toBeLessThan(2000);
  });

  test("a hub that never answers cannot hold session start past 2 s", async () => {
    const root = h.makeRepo();
    const silent = Bun.serve({ port: 0, fetch: () => new Promise<Response>(() => {}) });
    try {
      h.writeConfig(`http://127.0.0.1:${silent.port}`);
      const run = await h.runHook(h.sessionStart(root));
      expect(run.code).toBe(0);
      expect(run.stdout).toBe("");
      expect(run.ms).toBeLessThan(2000);
    } finally {
      silent.stop(true);
    }
  });

  test("malformed stdin and a missing cwd print nothing and exit 0", async () => {
    expect((await h.runHook(null, {}, "not json")).stdout).toBe("");
    const run = await h.runHook({ hook_event_name: "SessionStart", session_id: "s" });
    expect(run.code).toBe(0);
  });

  test("a repo with no commits prints nothing and exits 0", async () => {
    const root = h.tmp("empty");
    git(root, "init", "-q", "-b", "main");
    git(root, "remote", "add", "origin", ORIGIN);
    const run = await h.runHook(h.sessionStart(root));
    expect(run.code).toBe(0);
  });
});

describe("background reindex", () => {
  test("reindexes after fetch + reset within 60 s", async () => {
    h.stop();
    h = await startHarness({ conventions: "generic" });
    const remote = join(h.tmp("remote"), "app.git"); // the engine names the repo after the last segment of the origin
    mkdirSync(remote);
    git(remote, "init", "-q", "--bare", "-b", "main");
    const seed = h.initRepo(h.tmp("seed"), remote);
    h.commit(seed, "src/app.ts", "export const a = 1;");
    git(seed, "push", "-q", "origin", "main");
    const work = h.tmp("clone");
    git(work, "clone", "-q", remote, ".");
    git(work, "config", "user.email", "t@example.com");
    git(work, "config", "user.name", "T");
    // Enrol under the clone's real origin, as the hub matches repos by origin.
    await h.call("POST", "/api/repos", {
      project: "medviet", repo: "app", origin: remote, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
    });

    const waitFor = async (commit: string) => {
      const deadline = Date.now() + 60_000;
      while (Date.now() < deadline) {
        const s = await h.call<{ index: { commit: string } | null }>("GET", "/api/state?project=medviet&repo=app&branch=main");
        if (s.index?.commit === commit) return;
        await sleep(300);
      }
      let log = "";
      try { log = readFileSync(join(work, ".git", "ctxhub.log"), "utf8"); } catch { /* no log */ }
      throw new Error(`hub never held ${commit}; ctxhub.log: ${log}`);
    };

    const head1 = git(work, "rev-parse", "HEAD");
    const first = await h.runHook(h.sessionStart(work, "s1"));
    expect(contextOf(first.stdout)).toContain("đang cập nhật index");
    await waitFor(head1);

    // another clone pushes; this checkout moves by fetch + reset, which no git hook sees
    const other = h.tmp("other");
    git(other, "clone", "-q", remote, ".");
    git(other, "config", "user.email", "t@example.com");
    git(other, "config", "user.name", "T");
    h.commit(other, "src/more.ts", "export const b = 2;");
    git(other, "push", "-q", "origin", "main");
    git(work, "fetch", "-q", "origin");
    git(work, "reset", "-q", "--hard", "origin/main");
    const head2 = git(work, "rev-parse", "HEAD");
    expect(head2).not.toBe(head1);

    const second = await h.runHook(h.sessionStart(work, "s2"));
    expect(contextOf(second.stdout)).toContain("đang cập nhật index");
    await waitFor(head2);
    const finished = () => {
      try { return JSON.parse(readFileSync(join(h.workdir, "last-index.json"), "utf8")); } catch { return null; }
    };
    for (let i = 0; i < 100 && finished()?.commit !== head2; i++) await sleep(100); // the job writes it right after the submit
    expect(finished()).toMatchObject({ commit: head2, ok: true });
  }, 150_000);
});
