import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { SECTION_TITLES } from "../src/notes";
import { SECTION_TITLES as PLUGIN_TITLES } from "../plugin/core/events/stop";
import { git, startHarness, type Harness } from "./plugin-hook-harness";

const STOP = resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts");
const TITLES = ["Đang làm dở", "Đã xong", "Quyết định và lý do", "Đã thử rồi bỏ", "Chỗ cần biết", "Bước tiếp theo"];

let h: Harness;
beforeEach(async () => { h = await startHarness(); });
afterEach(() => h.stop());

const pendingFile = (sessionId = "sess-a") => join(h.workdir, "notes", `${sessionId}.md`);
const journalFile = (sessionId = "sess-a") => join(h.workdir, "sessions", `${sessionId}.json`);
const journalOf = (sessionId = "sess-a") => JSON.parse(readFileSync(journalFile(sessionId), "utf8"));
const outboxFiles = () => { try { return readdirSync(join(h.workdir, "outbox")); } catch { return []; } };

/** Runs plugin/hooks/stop.ts the way hooks.json does: no `--agent`, the event JSON on stdin. */
async function stop(cwd: string, active = false, sessionId = "sess-a") {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
  delete env.CTXHUB_TOKEN;
  const proc = Bun.spawn([process.execPath, STOP], {
    env: env as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({ session_id: sessionId, cwd, hook_event_name: "Stop", stop_hook_active: active })),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code };
}

const edit = (cwd: string, file: string, sessionId = "sess-a") =>
  h.runHook({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: join(cwd, file) } });
const sessionEnd = (cwd: string, sessionId = "sess-a") =>
  h.runHook({ session_id: sessionId, cwd, hook_event_name: "SessionEnd", reason: "other" });

/** A repo with the session started (journal exists). */
async function startedRepo(sessionId = "sess-a"): Promise<string> {
  const root = h.makeRepo();
  await h.runHook(h.sessionStart(root, sessionId));
  return root;
}

const noteText = (over: Record<string, string> = {}) => {
  const body = Object.fromEntries(TITLES.map((t) => [t, ""]));
  Object.assign(body, over);
  return TITLES.map((t) => `## ${t}\n${body[t]}\n`).join("\n");
};
const writePending = (text: string, sessionId = "sess-a") => {
  mkdirSync(join(h.workdir, "notes"), { recursive: true });
  writeFileSync(pendingFile(sessionId), text);
};
const notes = async () => (await h.state()).notes as any[];
/** Automatic notes (no prose) are listed apart from the written ones. */
const unwritten = async () => (await h.state() as any).unwritten as { session_id: string; files: string[] }[];
async function waitFor<T>(read: () => Promise<T[]>, ms = 4000): Promise<T[]> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const n = await read();
    if (n.length > 0) return n;
    await Bun.sleep(50);
  }
  return read();
}

describe("stop hook: work notes", () => {
  test("section titles match the server", () => {
    expect(PLUGIN_TITLES).toEqual(SECTION_TITLES);
  });

  test("no work, no block", async () => {
    const root = await startedRepo();
    const run = await stop(root);
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
  });

  test("edited file without a commit asks for a work-note once", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    const first = await stop(root);
    const out = JSON.parse(first.stdout);
    expect(out.decision).toBe("block");
    expect(out.reason).toContain(pendingFile());

    await edit(root, "b.cs");
    const second = await stop(root);
    expect(second.code).toBe(0);
    expect(second.stdout).toBe("");
  });

  test("asks again after 30 minutes of new work", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    await stop(root);
    const j = journalOf();
    j.last_note_at = new Date(Date.now() - 31 * 60 * 1000).toISOString();
    writeFileSync(journalFile(), JSON.stringify(j));
    await edit(root, "b.cs");
    const run = await stop(root);
    expect(JSON.parse(run.stdout).decision).toBe("block");
  });

  test("pending note file is submitted with mechanical refs", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    await edit(root, "src/b.cs");
    writePending(noteText({ "Đang làm dở": "Viết xong phần đọc", "Bước tiếp theo": "Nối với API" }));
    const run = await stop(root, true);
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");

    const all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].auto).toBe(false);
    expect(all[0].refs.files).toEqual(["a.cs", "src/b.cs"]);
    expect(all[0].sections.doing).toBe("Viết xong phần đọc");
    expect(all[0].sections.next).toBe("Nối với API");
    expect(existsSync(pendingFile())).toBe(false);
    expect(journalOf().noted_files).toEqual(["a.cs", "src/b.cs"]);
  });

  test("work-note and BA note due together give one block", async () => {
    const root = h.makeRepo();
    writeFileSync(join(root, "ctxhub.json"), JSON.stringify({ project: "medviet", repo: "his" }));
    git(root, "add", "ctxhub.json");
    git(root, "commit", "-q", "-m", "config");
    await h.runHook(h.sessionStart(root));
    expect((await stop(root)).stdout).toBe(""); // first run only records HEAD for the BA note
    h.commit(root, "src/new.cs", "feature code");
    const run = await stop(root);
    const lines = run.stdout.trim().split("\n");
    expect(lines).toHaveLength(1);
    const out = JSON.parse(lines[0]);
    expect(out.decision).toBe("block");
    expect(out.reason).toContain(pendingFile());
    expect(out.reason).toContain("session-note");
  });

  test("redacts before the outbox", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    h.writeConfig("http://localhost:1"); // hub down
    writePending(noteText({ "Chỗ cần biết": "Chuỗi kết nối\nPassword=Abc12345;\nhết" }));
    await stop(root, true);
    const files = outboxFiles();
    expect(files).toHaveLength(1);
    const raw = readFileSync(join(h.workdir, "outbox", files[0]), "utf8");
    expect(raw).not.toContain("Abc12345");
    expect(raw).toContain("redacted");
    expect(existsSync(pendingFile())).toBe(false);
  });

  test("note over 2000 characters is cut at a section boundary before sending, never rejected", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    writePending(noteText({ "Đang làm dở": "a".repeat(1500), "Đã xong": "b".repeat(600), "Bước tiếp theo": "c" }));
    await stop(root, true);
    let all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].sections.doing).toBe("a".repeat(1500));
    expect(all[0].sections.done).toBe("");
    expect(all[0].sections.next).toBe("");

    writePending(noteText({ "Đang làm dở": "d".repeat(2500) }), "sess-b");
    await h.runHook(h.sessionStart(root, "sess-b"));
    await edit(root, "b.cs", "sess-b");
    await stop(root, true, "sess-b");
    all = await notes();
    expect(all).toHaveLength(2);
    expect(all.some((n) => n.sections.doing === "d".repeat(2000))).toBe(true);
  });

  test("note written without a prior ask goes to the path from the session-start block", async () => {
    const root = h.makeRepo();
    const start = await h.runHook(h.sessionStart(root));
    const context = JSON.parse(start.stdout).hookSpecificOutput.additionalContext as string;
    const path = /(\S+\/notes\/sess-a\.md)/.exec(context)?.[1];
    expect(path).toBe(pendingFile());
    await edit(root, "a.cs");
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(path!, noteText({ "Đã xong": "viết ngay theo yêu cầu người dùng" }));
    expect((await stop(root, true)).stdout).toBe("");
    const all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].auto).toBe(false);
    expect(all[0].sections.done).toBe("viết ngay theo yêu cầu người dùng");
  });

  test("pending file with missing or reordered sections is read by title", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    writePending("lời mở đầu bị bỏ\n\n## Bước tiếp theo\nlàm B\n\n## Đã xong\nxong A\n<!-- ghi chú mẫu -->\n");
    await stop(root, true);
    const [n] = await notes();
    expect(n.sections.next).toBe("làm B");
    expect(n.sections.done).toBe("xong A");
    expect(n.sections.doing).toBe("");
  });

  test("empty pending file is dropped without a note", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    writePending("");
    await stop(root, true);
    expect(await notes()).toHaveLength(0);
    expect(existsSync(pendingFile())).toBe(false);
  });

  test("journal written before the note fields existed still works", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    const j = journalOf();
    delete j.noted_files;
    delete j.last_note_at;
    writeFileSync(journalFile(), JSON.stringify(j));
    expect(JSON.parse((await stop(root)).stdout).decision).toBe("block");
  });
});

describe("session end", () => {
  test("session end submits an auto note for un-noted work", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    const run = await sessionEnd(root);
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    const auto = await waitFor(unwritten);
    expect(auto).toHaveLength(1);
    expect(auto[0].session_id).toBe("sess-a");
    expect(auto[0].files).toEqual(["a.cs"]);
    expect(await notes()).toHaveLength(0);
  });

  test("session end submits a pending note file first, then nothing more", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    writePending(noteText({ "Đã xong": "xong a" }));
    await sessionEnd(root);
    const all = await waitFor(notes);
    expect(all[0].auto).toBe(false);
    await Bun.sleep(700);
    expect(await notes()).toHaveLength(1);
    expect(await unwritten()).toHaveLength(0);
  });

  test("session end with nothing un-noted submits nothing", async () => {
    const root = await startedRepo();
    const run = await sessionEnd(root);
    expect(run.code).toBe(0);
    await Bun.sleep(1000);
    expect(await notes()).toHaveLength(0);
    expect(await unwritten()).toHaveLength(0);
    expect(outboxFiles()).toHaveLength(0);
  });

  test("session end with the hub down queues the auto note", async () => {
    const root = await startedRepo();
    await edit(root, "a.cs");
    h.writeConfig("http://localhost:1");
    const run = await sessionEnd(root);
    expect(run.ms).toBeLessThan(1500);
    const end = Date.now() + 6000;
    while (outboxFiles().length === 0 && Date.now() < end) await Bun.sleep(50);
    expect(outboxFiles()).toHaveLength(1);
  });
});
