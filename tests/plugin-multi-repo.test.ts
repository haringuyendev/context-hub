import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { repoRootOf } from "../plugin/core/repo";
import { contextOf, FEATURE, git, INSTALL_DIR, ORIGIN, plainLines, startHarness, type Harness } from "./plugin-hook-harness";

const KHO_ORIGIN = "git@example.com:org/kho.git";
const STATE_BYTES = 4096;
const FILE_HINT_BYTES = 1024;

let h: Harness;
let parent: string;
let his: string;
let kho: string;

/** Each repo keeps its own `.ctxhub/` (no CTXHUB_WORKDIR), as on the owner's machine with many checkouts under one folder. */
const env = () => ({ CTXHUB_WORKDIR: "" });

/** A git repo at `parent/name`; a fresh lock stands in for a running index job, so no background job outlives the test. */
function child(name: string, origin: string): string {
  const root = join(parent, name);
  mkdirSync(root, { recursive: true });
  h.initRepo(root, origin);
  mkdirSync(join(root, ".ctxhub"), { recursive: true });
  writeFileSync(join(root, ".ctxhub", "indexing.json"), JSON.stringify({ head: "x", at: Date.now() }));
  return root;
}

beforeEach(async () => {
  h = await startHarness({ installDir: "/nonexistent" });
  await h.call("POST", "/api/repos", {
    project: "medviet", repo: "kho", origin: KHO_ORIGIN, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
  });
  parent = realpathSync(h.tmp("parent"));
  his = child("his", ORIGIN);
  kho = child("kho", KHO_ORIGIN);
});
afterEach(() => h.stop());

const toolInput = (cwd: string, name: string, file: string, sessionId = "sess-a") =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: name, tool_input: { file_path: file } });
const edit = (cwd: string, file: string, sessionId = "sess-a") => h.runHook(toolInput(cwd, "Edit", file, sessionId), env());
const read = (cwd: string, file: string, sessionId = "sess-a") => h.runHook(toolInput(cwd, "Read", file, sessionId), env());
const journalOf = (root: string, sessionId = "sess-a") => JSON.parse(readFileSync(join(root, ".ctxhub", "sessions", `${sessionId}.json`), "utf8"));
const hasJournal = (root: string, sessionId = "sess-a") => existsSync(join(root, ".ctxhub", "sessions", `${sessionId}.json`));
const noteOn = (repo: string, file: string, n = 1) => h.noteInput(n, {
  repo, refs: { files: [file], symbols: [], features: [], tickets: [] },
  sections: { doing: "đang làm", done: "", decisions: `Giữ nguyên chữ ký hàm số ${n}`, abandoned: "", pointers: "", next: "" },
});
const bytes = (s: string) => new TextEncoder().encode(s).length;

describe("repo of a touched file", () => {
  test("repoRootOf finds the nearest root: nested repo, folder root, none", () => {
    mkdirSync(join(his, "inner", ".git"), { recursive: true });
    mkdirSync(join(his, "inner", "src"), { recursive: true });
    expect(repoRootOf(join(his, "inner", "src", "x.cs"))).toBe(join(his, "inner"));
    expect(repoRootOf(join(his, "src", "a.cs"))).toBe(his); // a directory that does not exist yet
    const folder = join(parent, "docs");
    mkdirSync(join(folder, ".ctxhub"), { recursive: true });
    writeFileSync(join(folder, ".ctxhub", "repo.json"), "{}");
    expect(repoRootOf(join(folder, "a", "b.txt"))).toBe(folder);
    expect(repoRootOf(join(parent, "loose.txt"))).toBeNull();
  });

  test("a session in the parent folder journals each edit in the repo that holds the file", async () => {
    expect((await edit(parent, join(his, "src", "a.cs"))).code).toBe(0);
    expect((await edit(parent, join(kho, "lib", "b.ts"))).code).toBe(0);
    expect(journalOf(his).edited).toEqual(["src/a.cs"]);
    expect(journalOf(kho).edited).toEqual(["lib/b.ts"]);
  });

  test("the first touch of another repo injects its state block once", async () => {
    const first = await read(parent, join(his, "a.txt"));
    expect(first.code).toBe(0);
    const text = contextOf(first.stdout)!;
    expect(text).toContain("# Context Hub: medviet/his nhánh main");
    expect(text).toContain("ghi chú làm việc của phiên này");
    expect(bytes(text)).toBeLessThanOrEqual(STATE_BYTES);
    expect((await read(parent, join(his, "b.txt"))).stdout).toBe("");
    // another repo has its own first touch
    expect(contextOf((await read(parent, join(kho, "a.txt"))).stdout)).toContain("# Context Hub: medviet/kho");
  });

  test("the state block and the file hint come together on a first touch, each within its cap", async () => {
    for (let n = 1; n <= 30; n++) await h.postNote(noteOn("his", "src/x.cs", n));
    const text = contextOf((await read(parent, join(his, "src", "x.cs"))).stdout)!;
    const hintAt = text.indexOf("# Context Hub: src/x.cs");
    expect(plainLines(text)[0]!.startsWith("# Context Hub: medviet/his")).toBe(true);
    expect(hintAt).toBeGreaterThan(0);
    expect(bytes(text.slice(0, hintAt).trimEnd())).toBeLessThanOrEqual(STATE_BYTES);
    expect(bytes(text.slice(hintAt))).toBeLessThanOrEqual(FILE_HINT_BYTES);
    expect(journalOf(his).file_hinted).toEqual(["src/x.cs"]);
  });

  test("a file in a nested repo belongs to the nested repo, not to the enrolled parent", async () => {
    // kho checked out inside his; and an unknown repo inside his
    const inner = join(his, "vendor", "kho");
    mkdirSync(inner, { recursive: true });
    h.initRepo(inner, KHO_ORIGIN);
    const unknown = join(his, "vendor", "other");
    mkdirSync(unknown, { recursive: true });
    h.initRepo(unknown, "git@example.com:org/other.git");
    await h.postNote(noteOn("his", "vendor/other/x.cs"));
    await h.runHook(h.sessionStart(his), env());

    expect((await edit(his, join(inner, "x.cs"))).code).toBe(0);
    expect((await edit(his, join(unknown, "x.cs"))).stdout).toBe("");
    expect((await read(his, join(unknown, "x.cs"))).stdout).toBe("");
    expect(journalOf(his).edited).toEqual([]);
    expect(journalOf(his).file_hinted).toEqual([]);
    expect(journalOf(inner).edited).toEqual(["x.cs"]);
    expect(hasJournal(unknown)).toBe(false);
  });

  test("a file outside every known root prints nothing and writes nothing", async () => {
    const loose = join(parent, "notes");
    mkdirSync(loose);
    const before = readdirSync(h.configDir).sort();
    for (const run of [await edit(parent, join(loose, "x.md")), await read(parent, join(loose, "x.md")), await edit(parent, "/x.md")]) {
      expect(run.code).toBe(0);
      expect(run.stdout).toBe("");
    }
    expect(readdirSync(loose)).toEqual([]);
    expect(existsSync(join(h.configDir, "sessions"))).toBe(false);
    expect(readdirSync(h.configDir).sort()).toEqual(before);
    expect(hasJournal(his)).toBe(false);
  });

  test("prompt recall in the parent folder searches the last touched repo, and nothing before any touch", async () => {
    await h.postNote(h.noteInput(1, {
      repo: "kho", refs: { files: ["F1.cs"], symbols: [], features: [FEATURE], tickets: [] },
      sections: { doing: `Làm xong ${FEATURE} ở kho`, done: "", decisions: "", abandoned: "", pointers: "", next: "" },
    }));
    const ask = () => h.runHook(h.prompt(parent, `Sửa tiếp ${FEATURE} giúp tôi`), env());
    const none = await ask();
    expect(none.code).toBe(0);
    expect(none.stdout).toBe("");

    await read(parent, join(his, "a.txt"));
    // only his is touched: kho's item is not for this session (R28)
    expect((await ask()).stdout).toBe("");
    await h.postNote(h.noteInput(2, {
      repo: "his", refs: { files: ["F2.cs"], symbols: [], features: [FEATURE], tickets: [] },
      sections: { doing: `Làm xong ${FEATURE} ở his`, done: "", decisions: "", abandoned: "", pointers: "", next: "" },
    }));
    const hisOnly = contextOf((await ask()).stdout)!;
    expect(hisOnly).toContain(`Làm xong ${FEATURE} ở his`);
    expect(hisOnly).not.toContain("ở kho");
    expect(journalOf(his).injected.length).toBe(1);

    await read(parent, join(kho, "a.txt"));
    // both are touched now: kho's item comes, his item is not shown twice
    const both = contextOf((await ask()).stdout)!;
    expect(both).toContain(`Làm xong ${FEATURE} ở kho`);
    expect(both).not.toContain("ở his");
    expect(journalOf(kho).injected.length).toBe(1);
    expect(journalOf(his).injected.length).toBe(1);
    expect((await ask()).stdout).toBe("");
  });

  test("a state block whose fetch failed comes on a later touch, at most one try a minute", async () => {
    await read(parent, join(his, "a.txt")); // resolves and caches the repo while the hub is up
    const later = join(h.configDir, "sessions", "sess-b.json");
    h.writeConfig("http://127.0.0.1:1"); // hub down
    const down = await read(parent, join(his, "b.txt"), "sess-b");
    expect(down.code).toBe(0);
    expect(down.stdout).toBe("");
    h.writeConfig();
    expect((await read(parent, join(his, "c.txt"), "sess-b")).stdout).toBe(""); // tried less than a minute ago
    const ix = JSON.parse(readFileSync(later, "utf8"));
    for (const e of Object.values(ix.roots) as { state_tried_at?: string }[]) {
      if (e.state_tried_at) e.state_tried_at = new Date(Date.now() - 2 * 60_000).toISOString();
    }
    writeFileSync(later, JSON.stringify(ix));
    expect(contextOf((await read(parent, join(his, "d.txt"), "sess-b")).stdout)).toContain("# Context Hub: medviet/his");
    expect((await read(parent, join(his, "e.txt"), "sess-b")).stdout).toBe("");
  });

  test("with the hub down, a repo never resolved is not silenced, and a cached repo still journals", async () => {
    h.writeConfig("http://127.0.0.1:1");
    const down = await edit(parent, join(his, "x.cs"));
    expect(down.code).toBe(0);
    expect(down.stdout).toBe("");
    expect(down.ms).toBeLessThan(2000);
    expect(hasJournal(his)).toBe(false); // no project/repo to journal under
    h.writeConfig();
    await edit(parent, join(his, "y.cs")); // hub back: resolved at once, not silenced
    expect(journalOf(his).edited).toEqual(["y.cs"]);

    h.writeConfig("http://127.0.0.1:1"); // his now has a fresh cache
    const cached = await edit(parent, join(his, "z.cs"));
    expect(cached.code).toBe(0);
    expect(cached.stdout).toBe("");
    expect(cached.ms).toBeLessThan(2000);
    expect(journalOf(his).edited).toEqual(["y.cs", "z.cs"]);
  });

  test("a session opened inside a repo behaves as before", async () => {
    await h.postNote(noteOn("his", "src/x.cs"));
    const start = contextOf((await h.runHook(h.sessionStart(his), env())).stdout)!;
    expect(start).toContain("# Context Hub: medviet/his");
    const hint = contextOf((await read(his, join(his, "src", "x.cs"))).stdout)!;
    expect(plainLines(hint)[0]!.startsWith("# Context Hub: src/x.cs")).toBe(true);
    expect(hint).not.toContain("medviet/his");
    expect((await edit(his, join(his, "b.cs"))).stdout).toBe("");
    expect(journalOf(his).edited).toEqual(["b.cs"]);
    // the session index has the session repo, owner-only
    const dir = join(h.configDir, "sessions");
    expect(readFileSync(join(dir, "sess-a.json"), "utf8")).toContain(his);
    expect(statSync(dir).mode & 0o777).toBe(0o700);
    expect(statSync(join(dir, "sess-a.json")).mode & 0o777).toBe(0o600);
  });
});

const STOP = resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts");
const TITLES = ["Đang làm dở", "Đã xong", "Quyết định và lý do", "Đã thử rồi bỏ", "Chỗ cần biết", "Bước tiếp theo"];

/** Runs plugin/hooks/stop.ts as hooks.json does, every repo with its own `.ctxhub/`. */
async function stopIn(cwd: string, active = false) {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: "" };
  delete e.CTXHUB_TOKEN;
  const started = performance.now();
  const proc = Bun.spawn([process.execPath, STOP], {
    env: e as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({ session_id: "sess-a", cwd, hook_event_name: "Stop", stop_hook_active: active })),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code, ms: performance.now() - started };
}

/** A git repo `parent/name` that the hub knows as medviet/<name>. */
async function enrolledChild(name: string): Promise<string> {
  const origin = `git@example.com:org/${name}.git`;
  await h.call("POST", "/api/repos", {
    project: "medviet", repo: name, origin, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
  });
  return child(name, origin);
}

const notePath = (root: string) => join(root, ".ctxhub", "notes", "sess-a.md");
const writeNote = (root: string, done: string) => {
  mkdirSync(join(root, ".ctxhub", "notes"), { recursive: true });
  writeFileSync(notePath(root), TITLES.map((t) => `## ${t}\n${t === "Đã xong" ? done : ""}\n`).join("\n"));
};
const stateOf = (repo: string) => h.call<{ notes: any[]; unwritten: any[] }>("GET", `/api/state?project=medviet&repo=${repo}&branch=main`);
const outboxOf = (root: string) => { try { return readdirSync(join(root, ".ctxhub", "outbox")); } catch { return []; } };
/** The engine's secret scan is found through install_dir; this file's harness points it nowhere by default. */
const withSecrets = () => writeFileSync(join(h.configDir, "config.json"),
  JSON.stringify({ server_url: h.url, mode: "local", install_dir: INSTALL_DIR }));
async function waitFor<T>(read: () => Promise<T[]>, ms = 6000): Promise<T[]> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const n = await read();
    if (n.length > 0) return n;
    await Bun.sleep(50);
  }
  return read();
}

describe("work notes for every touched repo", () => {
  test("one stop asks once for two repos and names both note files", async () => {
    await edit(parent, join(his, "src", "a.cs"));
    await edit(parent, join(kho, "lib", "b.ts"));
    await edit(parent, join(kho, "lib", "c.ts"));
    const run = await stopIn(parent);
    expect(run.code).toBe(0);
    const lines = run.stdout.trim().split("\n");
    expect(lines).toHaveLength(1);
    const out = JSON.parse(lines[0]);
    expect(out.decision).toBe("block");
    expect(out.reason).toContain(`medviet/his: 1 file → ${notePath(his)}`);
    expect(out.reason).toContain(`medviet/kho: 2 file → ${notePath(kho)}`);
    expect(out.reason.match(/2\.000 ký tự/g)).toHaveLength(1); // the shared instructions come once
    expect(journalOf(his).last_note_at).toBeString();
    expect(journalOf(kho).last_note_at).toBeString();
    expect((await stopIn(parent)).stdout).toBe("");
  });

  test("both notes are submitted on the next stop, each with its own files only", async () => {
    withSecrets();
    await edit(parent, join(his, "src", "a.cs"));
    await edit(parent, join(kho, "lib", "b.ts"));
    writeNote(his, "xong his\nPassword=Abc12345;");
    writeNote(kho, "xong kho");
    const run = await stopIn(parent, true);
    expect(run.stdout).toBe("");
    const [h1] = (await stateOf("his")).notes;
    const [k1] = (await stateOf("kho")).notes;
    expect(h1.refs.files).toEqual(["src/a.cs"]);
    expect(h1.branch).toBe("main");
    expect(h1.sections.done).toContain("xong his");
    expect(h1.sections.done).not.toContain("Abc12345");
    expect(k1.refs.files).toEqual(["lib/b.ts"]);
    expect(k1.sections.done).toBe("xong kho");
    expect(existsSync(notePath(his))).toBe(false);
    expect(existsSync(notePath(kho))).toBe(false);
    expect(journalOf(kho).noted_files).toEqual(["lib/b.ts"]);
  });

  test("two checkouts of one origin on different branches each keep their note; a new session in each sees its own", async () => {
    withSecrets();
    const khoB = child("kho-b", KHO_ORIGIN);
    git(khoB, "checkout", "-q", "-b", "feat-b");
    await edit(parent, join(kho, "lib", "b.ts"));
    await edit(parent, join(khoB, "lib", "c.ts"));
    writeNote(kho, "xong tren main");
    writeNote(khoB, "xong tren feat-b");
    expect((await stopIn(parent, true)).stdout).toBe("");
    const all = (await stateOf("kho")).notes;
    expect(all.map((n: any) => [n.branch, n.sections.done]).sort()).toEqual([["feat-b", "xong tren feat-b"], ["main", "xong tren main"]]);

    const blockOf = async (root: string, session: string) => contextOf((await h.runHook({ ...h.sessionStart(root), session_id: session }, env())).stdout) ?? "";
    // the block lists each note as "- <date> <branch> @<commit>": its own branch's note comes first, the other one after
    const order = (block: string) => [...block.matchAll(/^(?:\[[^\]]+\] )?- \S+ (\S+) @/gm)].map((m) => m[1]);
    expect(order(await blockOf(khoB, "sess-b"))).toEqual(["feat-b", "main"]);
    expect(order(await blockOf(kho, "sess-c"))).toEqual(["main", "feat-b"]);
  });

  test("a parent-folder session that edits the main repo and its worktree files two notes on two branches of one repo", async () => {
    withSecrets();
    const solo = join(parent, "solo");
    mkdirSync(solo, { recursive: true });
    h.initRepo(solo, null); // no remote: the hub knows it by its path
    const soloWt = join(parent, "solo-wt");
    git(solo, "worktree", "add", "-q", "-b", "feat-w", soloWt);
    for (const root of [solo, soloWt]) {
      mkdirSync(join(root, ".ctxhub"), { recursive: true });
      writeFileSync(join(root, ".ctxhub", "indexing.json"), JSON.stringify({ head: "x", at: Date.now() }));
    }
    await h.call("POST", "/api/repos", {
      project: "medviet", repo: "solo", origin: "", local_path: solo, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
    });
    await edit(parent, join(solo, "lib", "b.ts"));
    await edit(parent, join(soloWt, "lib", "c.ts"));
    expect(journalOf(solo).edited).toEqual(["lib/b.ts"]); // journals stay per worktree
    expect(journalOf(soloWt).edited).toEqual(["lib/c.ts"]);
    writeNote(solo, "xong tren main");
    writeNote(soloWt, "xong tren feat-w");
    expect((await stopIn(parent, true)).stdout).toBe("");
    const notes = (await stateOf("solo")).notes;
    expect(notes.map((n: any) => [n.branch, n.sections.done, n.refs.files]).sort()).toEqual([
      ["feat-w", "xong tren feat-w", ["lib/c.ts"]], ["main", "xong tren main", ["lib/b.ts"]],
    ]);
  });

  test("a seventh touched repo waits: one stop handles five repos, newest first", async () => {
    const roots: string[] = [];
    for (let n = 1; n <= 7; n++) roots.push(await enrolledChild(`r${n}`));
    for (const root of roots) await edit(parent, join(root, "x.cs"));
    const reason = JSON.parse((await stopIn(parent)).stdout).reason as string;
    for (const n of [3, 4, 5, 6, 7]) expect(reason).toContain(`medviet/r${n}: 1 file`);
    expect(reason).not.toContain("medviet/r1:");
    expect(reason).not.toContain("medviet/r2:");
    expect(reason.indexOf("medviet/r7:")).toBeLessThan(reason.indexOf("medviet/r3:"));
    expect(journalOf(roots[0]).last_note_at).toBeUndefined();
  }, 30000);

  test("five repos that were only read do not push out the repo that was edited", async () => {
    const readOnly: string[] = [];
    for (let n = 1; n <= 5; n++) readOnly.push(await enrolledChild(`r${n}`));
    await edit(parent, join(his, "src", "a.cs"));
    for (const root of readOnly) await read(parent, join(root, "a.txt"));
    const run = await stopIn(parent);
    const out = JSON.parse(run.stdout);
    expect(out.decision).toBe("block");
    expect(out.reason).toContain(notePath(his));
    for (const root of readOnly) expect(out.reason).not.toContain(notePath(root));
  }, 30000);

  test("a note file written for a repo outside the five named ones is still collected on the next stop", async () => {
    const roots: string[] = [];
    for (let n = 1; n <= 7; n++) roots.push(await enrolledChild(`r${n}`));
    for (const root of roots) await edit(parent, join(root, "x.cs"));
    writeNote(roots[0], "xong r1");
    const reason = JSON.parse((await stopIn(parent)).stdout).reason as string;
    expect(reason).not.toContain("medviet/r1:");
    expect(existsSync(notePath(roots[0]))).toBe(false);
    const all = (await stateOf("r1")).unwritten;
    expect(all).toHaveLength(1); // no secret scan in this harness: the note goes without prose
    expect(all[0].files).toEqual(["x.cs"]);
  }, 30000);

  test("a sixth repo with un-noted work is asked about on a later stop", async () => {
    const roots: string[] = [];
    for (let n = 1; n <= 7; n++) roots.push(await enrolledChild(`r${n}`));
    for (const root of roots) await edit(parent, join(root, "x.cs"));
    const first = JSON.parse((await stopIn(parent)).stdout).reason as string;
    expect(first).not.toContain("medviet/r1:");
    expect(first).not.toContain("medviet/r2:");
    for (const root of roots.slice(2)) { // the interval has passed for the five named
      const j = journalOf(root);
      j.last_note_at = new Date(Date.now() - 31 * 60 * 1000).toISOString();
      writeFileSync(join(root, ".ctxhub", "sessions", "sess-a.json"), JSON.stringify(j));
    }
    const second = JSON.parse((await stopIn(parent)).stdout).reason as string;
    const lines = second.split("\n").filter((l) => l.startsWith("- medviet/"));
    expect(lines).toHaveLength(5);
    expect(lines.slice(0, 2).map((l) => l.split(":")[0]).sort()).toEqual(["- medviet/r1", "- medviet/r2"]);
  }, 30000);

  test("a repo asked less than 30 minutes ago takes no slot", async () => {
    const roots: string[] = [];
    for (let n = 1; n <= 6; n++) roots.push(await enrolledChild(`r${n}`));
    for (const root of roots) await edit(parent, join(root, "x.cs"));
    const j = journalOf(roots[5]);
    j.last_note_at = new Date(Date.now() - 10 * 60 * 1000).toISOString();
    writeFileSync(join(roots[5], ".ctxhub", "sessions", "sess-a.json"), JSON.stringify(j));
    const reason = JSON.parse((await stopIn(parent)).stdout).reason as string;
    for (const n of [1, 2, 3, 4, 5]) expect(reason).toContain(`medviet/r${n}: 1 file`);
    expect(reason).not.toContain("medviet/r6:");
  }, 30000);

  test("session end submits one auto note per touched repo", async () => {
    await edit(parent, join(his, "src", "a.cs"));
    await edit(parent, join(kho, "lib", "b.ts"));
    const run = await h.runHook({ session_id: "sess-a", cwd: parent, hook_event_name: "SessionEnd", reason: "other" }, env());
    expect(run.code).toBe(0);
    const hisAuto = await waitFor(async () => (await stateOf("his")).unwritten);
    const khoAuto = await waitFor(async () => (await stateOf("kho")).unwritten);
    expect(hisAuto).toHaveLength(1);
    expect(hisAuto[0].files).toEqual(["src/a.cs"]);
    expect(khoAuto).toHaveLength(1);
    expect(khoAuto[0].files).toEqual(["lib/b.ts"]);
  });

  test("a stop in a session that touched nothing asks nothing", async () => {
    const run = await stopIn(parent);
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
  });

  test("the work-note ask for two repos and the BA ask give one block", async () => {
    writeFileSync(join(his, "ctxhub.json"), JSON.stringify({ project: "medviet", repo: "his" }));
    git(his, "add", "ctxhub.json");
    git(his, "commit", "-q", "-m", "config");
    await h.runHook(h.sessionStart(his), env());
    expect((await stopIn(his)).stdout).toBe(""); // the first run only records HEAD for the BA note
    h.commit(his, "src/new.cs", "feature code");
    await edit(his, join(his, "src", "a.cs"));
    await edit(his, join(kho, "lib", "b.ts"));
    const lines = (await stopIn(his)).stdout.trim().split("\n");
    expect(lines).toHaveLength(1);
    const out = JSON.parse(lines[0]);
    expect(out.decision).toBe("block");
    expect(out.reason).toContain(notePath(his));
    expect(out.reason).toContain(notePath(kho));
    expect(out.reason).toContain("session-note");
  });

  test("hub down: the stop hook exits 0 with empty stdout in under 2 s with five touched repos", async () => {
    const roots = [his, kho];
    for (let n = 1; n <= 3; n++) roots.push(await enrolledChild(`r${n}`));
    for (const root of roots) {
      await edit(parent, join(root, "x.cs"));
      writeNote(root, "xong");
    }
    // a hub that takes the connection and never answers
    const hanging = Bun.serve({ port: 0, fetch: () => new Promise<Response>(() => {}) });
    try {
      h.writeConfig(`http://localhost:${hanging.port}`);
      const run = await stopIn(parent, true);
      expect(run.code).toBe(0);
      expect(run.stdout).toBe("");
      expect(run.ms).toBeLessThan(2000);
      for (const root of roots) {
        expect(outboxOf(root)).toHaveLength(1);
        expect(existsSync(notePath(root))).toBe(false);
      }
    } finally {
      hanging.stop(true);
    }
  }, 30000);
});
