import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

const CLI = resolve(import.meta.dir, "..", "engine", "cli.ts");
const STOP = resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts");
const TITLES = ["Đang làm dở", "Đã xong", "Quyết định và lý do", "Đã thử rồi bỏ", "Chỗ cần biết", "Bước tiếp theo"];
const NAME = "tài liệu";

let h: Harness;
let bin: string;
let gitCalls: string;
beforeEach(async () => {
  h = await startHarness();
  // a fake git on PATH records every call: a folder must never start one
  bin = h.tmp("bin");
  gitCalls = join(bin, "calls.log");
  writeFileSync(join(bin, "git"), `#!/bin/sh\necho "$@" >> '${gitCalls}'\nexit 1\n`, { mode: 0o755 });
});
afterEach(() => h.stop());

/** The folder keeps its own `.ctxhub/` (no CTXHUB_WORKDIR), as on a user's machine. */
const env = () => ({ CTXHUB_WORKDIR: "", PATH: `${bin}:${process.env.PATH}` });
const noGitCalls = () => expect(existsSync(gitCalls) ? readFileSync(gitCalls, "utf8") : "").toBe("");

async function enrolFolder(root: string): Promise<void> {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: "" };
  delete e.CTXHUB_TOKEN;
  delete e.CTXHUB_URL;
  const proc = Bun.spawn(["bun", CLI, "enroll", "--project", "medviet", "--repo", root], { env: e as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: "ignore" });
  const [err, code] = await Promise.all([new Response(proc.stderr).text(), proc.exited]);
  if (code !== 0) throw new Error(`enroll: ${err}`);
}

/**
 * An enrolled folder with two files whose modification times are a minute old.
 * Unless `indexing`, a fresh lock stands in for a running index job, so no background job starts and outlives the test.
 */
async function makeFolder(indexing = false): Promise<string> {
  const root = join(h.tmp("scan"), NAME);
  mkdirSync(join(root, "chương"), { recursive: true });
  const old = new Date(Date.now() - 60_000);
  for (const f of ["a.txt", "chương/b c.txt"]) {
    writeFileSync(join(root, f), `nội dung ${f}`);
    utimesSync(join(root, f), old, old);
  }
  await enrolFolder(root);
  if (!indexing) writeFileSync(join(root, ".ctxhub", "indexing.json"), JSON.stringify({ head: "", at: Date.now() }));
  return root;
}

const hookInput = (root: string, event: string, extra: Record<string, unknown>, sessionId: string) =>
  ({ session_id: sessionId, cwd: root, hook_event_name: event, ...extra });
const edit = (root: string, rel: string, sessionId = "sess-a") =>
  h.runHook(hookInput(root, "PostToolUse", { tool_name: "Edit", tool_input: { file_path: join(root, rel) } }, sessionId), env());
const read = (root: string, rel: string, sessionId: string) =>
  h.runHook(hookInput(root, "PostToolUse", { tool_name: "Read", tool_input: { file_path: join(root, rel) } }, sessionId), env());
const start = (root: string, sessionId = "sess-a") => h.runHook(h.sessionStart(root, sessionId), env());

async function stop(cwd: string, sessionId = "sess-a") {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, ...env() };
  delete e.CTXHUB_TOKEN;
  const proc = Bun.spawn([process.execPath, STOP], {
    env: e as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({ session_id: sessionId, cwd, hook_event_name: "Stop", stop_hook_active: false })),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code };
}

const noteText = (over: Record<string, string>) =>
  TITLES.map((t) => `## ${t}\n${over[t] ?? ""}\n`).join("\n");
const writePending = (root: string, text: string, sessionId = "sess-a") => {
  mkdirSync(join(root, ".ctxhub", "notes"), { recursive: true });
  writeFileSync(join(root, ".ctxhub", "notes", `${sessionId}.md`), text);
};
type State = { index: { commit: string } | null; notes: any[]; unwritten: { session_id: string; files: string[] }[] };
const state = () => h.call<State>("GET", `/api/state?project=medviet&repo=${encodeURIComponent(NAME)}`);
async function until<T>(read: () => Promise<T>, done: (v: T) => boolean, ms = 8000): Promise<T> {
  const end = Date.now() + ms;
  let v = await read();
  while (!done(v) && Date.now() < end) { await Bun.sleep(50); v = await read(); }
  return v;
}

/** Two files edited in session sess-a, a note written and submitted. */
async function folderWithNote(): Promise<string> {
  const root = await makeFolder();
  await start(root);
  await edit(root, "a.txt");
  await edit(root, "chương/b c.txt");
  expect(JSON.parse((await stop(root)).stdout).decision).toBe("block");
  writePending(root, noteText({ "Đang làm dở": "Soát chương hai", "Quyết định và lý do": "Giữ tên tệp cũ vì quy trình in", "Bước tiếp theo": "Duyệt lại" }));
  await stop(root);
  return root;
}

describe("a folder that is not a git repo", () => {
  test("session start in an enrolled folder injects the state block and runs no git", async () => {
    const root = await makeFolder(true); // the index job runs here, and it must not use git either
    const run = await start(root);
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(text).toContain(`medviet/${NAME}`);
    expect(text).toContain("index: đang cập nhật");
    // R31: the real path stays out of what the agent reads, except the pending note file's line
    expect(text.split("\n").filter((l) => !l.includes("ghi chú làm việc của phiên này")).join("\n")).not.toContain(root);

    const last = join(root, ".ctxhub", "last-index.json");
    await until(async () => existsSync(last), (v) => v);
    expect(JSON.parse(readFileSync(last, "utf8"))).toMatchObject({ ok: true });
    const after = await state();
    expect(after.index).toMatchObject({ commit: "" });
    const files = await h.call<{ items: { title: string }[] }>("POST", "/api/recall", { project: "medviet", repo: NAME, prompt: "chương", exclude: [] });
    expect(JSON.stringify(files)).not.toContain(root);
    noGitCalls();
    // the next session start within 24 hours does not index again
    expect(contextOf((await start(root, "sess-b")).stdout)).not.toContain("đang cập nhật");
  });

  test("two files edited through the tool end up in the work-note of a folder", async () => {
    const root = await folderWithNote();
    const s = await state();
    expect(s.notes).toHaveLength(1);
    expect(s.notes[0]).toMatchObject({ commit: "", branch: "", auto: false, dirty: false });
    expect(s.notes[0].refs.files).toEqual(["a.txt", "chương/b c.txt"]);
    expect(s.notes[0].sections.doing).toBe("Soát chương hai");
    expect(JSON.stringify(s)).not.toContain(root);
    noGitCalls();
  });

  test("a new session in the folder shows the note, and a file changed after the note is reported", async () => {
    const root = await folderWithNote();
    const quiet = contextOf((await start(root, "sess-b")).stdout)!;
    expect(quiet).toContain("Soát chương hai");
    expect(quiet).toContain("chưa file nào đổi sau khi ghi chú");

    const later = new Date(Date.now() + 5000);
    utimesSync(join(root, "a.txt"), later, later);
    const text = contextOf((await start(root, "sess-c")).stdout)!;
    expect(text).toContain("1 file đã đổi sau khi ghi chú");

    rmSync(join(root, "a.txt"));
    rmSync(join(root, "chương"), { recursive: true });
    expect(contextOf((await start(root, "sess-d")).stdout)).toContain("không kiểm được ghi chú còn đúng không");
    noGitCalls();
  });

  test("the file hint in a folder shows the note once", async () => {
    const root = await folderWithNote();
    const first = contextOf((await read(root, "chương/b c.txt", "sess-b")).stdout)!;
    expect(first).toContain("Giữ tên tệp cũ vì quy trình in");
    expect(first).toContain("chưa file nào đổi sau khi ghi chú");
    expect((await read(root, "chương/b c.txt", "sess-b")).stdout).toBe("");
    noGitCalls();
  });

  test("session end in a folder submits an auto note for un-noted edits", async () => {
    const root = await makeFolder();
    await start(root);
    await edit(root, "a.txt");
    await edit(root, "chương/b c.txt");
    await h.runHook(hookInput(root, "SessionEnd", { reason: "other" }, "sess-a"), env());
    const s = await until(state, (v) => v.unwritten.length > 0);
    expect(s.unwritten).toHaveLength(1);
    expect(s.unwritten[0].files).toEqual(["a.txt", "chương/b c.txt"]);
    expect(JSON.stringify(s)).not.toContain(root);
    noGitCalls();
  });

  test("the journal of a folder has no head and no dirty files", async () => {
    const root = await makeFolder();
    await start(root);
    const j = JSON.parse(readFileSync(join(root, ".ctxhub", "sessions", "sess-a.json"), "utf8"));
    expect(j).toMatchObject({ start_head: "", start_dirty: [], edited: [] });
  });

  test("an edit outside the folder or in .ctxhub is not recorded", async () => {
    const root = await makeFolder();
    await start(root);
    await edit(root, ".ctxhub/notes/x.md");
    await edit(root, "../elsewhere.txt");
    expect(JSON.parse(readFileSync(join(root, ".ctxhub", "sessions", "sess-a.json"), "utf8")).edited).toEqual([]);
  });

  test("a file in a nested git repo is not the folder's work: not journaled, not hinted, not in any note", async () => {
    const root = await makeFolder();
    mkdirSync(join(root, "inner", "src"), { recursive: true });
    mkdirSync(join(root, "inner", ".git")); // a .git entry is what makes it a repo
    writeFileSync(join(root, "inner", "src", "x.cs"), "class X {}");
    // the hub knows a note about that path, so a hint would show if the hook looked it up
    await h.postNote(h.noteInput(1, { repo: NAME, branch: "", commit: "", refs: { files: ["inner/src/x.cs"], symbols: [], features: [], tickets: [] } }));
    await start(root);
    const journal = () => JSON.parse(readFileSync(join(root, ".ctxhub", "sessions", "sess-a.json"), "utf8"));

    expect((await edit(root, "inner/src/x.cs")).stdout).toBe("");
    expect((await read(root, "inner/src/x.cs", "sess-a")).stdout).toBe("");
    expect(journal().edited).toEqual([]);
    expect(journal().file_hinted).toEqual([]);

    await edit(root, "a.txt"); // the folder's own file is still recorded
    expect(journal().edited).toEqual(["a.txt"]);
    writePending(root, noteText({ "Đang làm dở": "Việc của thư mục" }));
    await stop(root);
    const note = (await state()).notes[0];
    expect(note.refs.files).toEqual(["a.txt"]);
    // a second session ends with un-noted edits: its auto note lists the folder's own file only
    await start(root, "sess-b");
    await edit(root, "inner/src/x.cs", "sess-b");
    await edit(root, "chương/b c.txt", "sess-b");
    await h.runHook(hookInput(root, "SessionEnd", { reason: "other" }, "sess-b"), env());
    const after = await until(state, (v) => v.unwritten.length > 0);
    expect(after.unwritten.map((u) => u.files)).toEqual([["chương/b c.txt"]]);
  });

  test("a folder that is gone or renamed while a session is open keeps the hooks silent", async () => {
    const root = await makeFolder();
    await start(root);
    const moved = `${root}-moved`;
    renameSync(root, moved);
    expect((await edit(root, "a.txt")).stdout).toBe("");
    expect((await stop(root)).stdout).toBe("");
    expect((await start(root, "sess-b")).stdout).toBe("");
    // under its new name it is another folder until it is enrolled again with --move
    expect((await start(moved, "sess-c")).stdout).toBe("");
  });

  test("a folder inside a nested git repo belongs to that repo, not to the folder", async () => {
    const root = await makeFolder();
    mkdirSync(join(root, "inner", ".git"), { recursive: true });
    // the fake git answers nothing, so the nested repo is unknown to the hub and the hook stays silent
    expect((await start(join(root, "inner"))).stdout).toBe("");
  });

  test("a differently-cased path to the same folder resolves to the same repo", async () => {
    const root = await makeFolder();
    const swapped = root.replace(NAME, NAME.toUpperCase());
    if (!existsSync(swapped)) return; // a case-sensitive filesystem: two names are two folders
    const text = contextOf((await start(swapped)).stdout);
    expect(text).toContain(`medviet/${NAME}`);
    await edit(swapped, "a.txt");
    expect(JSON.parse(readFileSync(join(root, ".ctxhub", "sessions", "sess-a.json"), "utf8")).edited).toEqual(["a.txt"]);
  });
});
