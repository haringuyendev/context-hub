import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { buildIndex } from "../engine/build";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

const tool = (cwd: string, name: string, file_path: string, sessionId = "sess-a") =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: name, tool_input: { file_path } });
const journalOf = (sessionId = "sess-a") => JSON.parse(readFileSync(join(h.workdir, "sessions", `${sessionId}.json`), "utf8"));
const notedFile = (file: string, decisions = "Giữ nguyên chữ ký hàm vì client cũ còn gọi") =>
  h.noteInput(1, {
    refs: { files: [file], symbols: [], features: [], tickets: [] },
    sections: { doing: "đang làm", done: "", decisions, abandoned: "", pointers: "", next: "" },
  });

describe("tool hook", () => {
  test("first read of a noted file injects the hint once", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    const first = await h.runHook(tool(root, "Read", join(root, "a.cs")));
    expect(first.code).toBe(0);
    expect(JSON.parse(first.stdout).hookSpecificOutput.hookEventName).toBe("PostToolUse");
    const text = contextOf(first.stdout)!;
    expect(text).toContain("Quyết định và lý do");
    expect(text).toContain("source:");
    expect((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout).toBe("");
    expect(journalOf().file_hinted).toEqual(["a.cs"]);
  });

  test("edit records the path in the journal", async () => {
    const root = h.makeRepo();
    const run = await h.runHook(tool(root, "Edit", join(root, "src", "b.cs")));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    await h.runHook(tool(root, "Write", join(root, "src", "b.cs")));
    await h.runHook(tool(root, "Read", join(root, "c.cs")));
    expect(journalOf().edited).toEqual(["src/b.cs"]);
  });

  test("file with no notes prints nothing", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    const run = await h.runHook(tool(root, "Read", join(root, "other.cs")));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
  });

  test("an indexed, committed file with no work-note prints nothing", async () => {
    const root = h.makeRepo();
    const { index } = await buildIndex(root, {});
    const form = new FormData();
    form.set("kind", "code-index");
    form.set("project", "medviet");
    form.set("summary", "init");
    form.set("index", new Blob([Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)))]), "index.json.gz");
    const res = await fetch(`${h.url}/api/submit`, { method: "POST", headers: { authorization: `Bearer ${h.token}` }, body: form });
    expect(res.status).toBe(200);
    const file = await (await fetch(`${h.url}/api/file?project=medviet&repo=his&path=a.txt`, { headers: { authorization: `Bearer ${h.token}` } })).json();
    expect(file.commits.length).toBeGreaterThan(0); // the hub knows the file through its commits only
    expect(file.notes).toEqual([]);
    const run = await h.runHook(tool(root, "Read", join(root, "a.txt")));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
  });

  test("file outside the repo prints nothing", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    const outside = h.tmp("outside");
    const run = await h.runHook(tool(root, "Edit", join(outside, "a.cs")));
    expect(run.stdout).toBe("");
    expect(existsSync(join(h.workdir, "sessions", "sess-a.json"))).toBe(false);
  });

  test("path under the workdir is not journaled", async () => {
    const root = h.makeRepo();
    await h.runHook(tool(root, "Edit", join(h.workdir, "sessions", "x.json")));
    await h.runHook(tool(root, "Edit", join(root, "real.cs")));
    expect(journalOf().edited).toEqual(["real.cs"]);
  });

  test("hint is at most 1024 bytes", async () => {
    for (const n of [1, 2, 3, 4]) {
      await h.postNote(h.noteInput(n, {
        session_id: `big-${n}`,
        refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
        sections: { doing: "x", done: "", decisions: `ệệệệệệệệ `.repeat(80), abandoned: "", pointers: "", next: "" },
      }));
    }
    const root = h.makeRepo();
    const text = contextOf((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout)!;
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(1024);
  });

  test("absolute and relative tool paths map to the same repo-relative path", async () => {
    const root = h.makeRepo();
    mkdirSync(join(root, "src"));
    await h.runHook(tool(root, "Edit", join(root, "src", "m.cs")));
    await h.runHook(tool(root, "Edit", "src/m.cs"));
    await h.runHook(tool(join(root, "src"), "Edit", "m.cs"));
    await h.runHook(tool(join(root, "src"), "Edit", "../src/m.cs"));
    expect(journalOf().edited).toEqual(["src/m.cs"]);
  });

  test("a symlinked repo path and a name with spaces and accents map to the real path", async () => {
    await h.postNote(notedFile("thư mục/tệp 1.cs"));
    const root = h.makeRepo();
    mkdirSync(join(root, "thư mục"));
    writeFileSync(join(root, "thư mục", "tệp 1.cs"), "x");
    const link = join(h.tmp("link"), "repo-link");
    symlinkSync(root, link);
    const run = await h.runHook(tool(root, "Edit", join(link, "thư mục", "tệp 1.cs")));
    expect(contextOf(run.stdout)).toContain("Quyết định và lý do");
    expect(journalOf().edited).toEqual(["thư mục/tệp 1.cs"]);
  });

  test("hub down: exit 0, empty stdout, edit still journaled", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    h.writeConfig("http://127.0.0.1:1");
    const run = await h.runHook(tool(root, "Edit", join(root, "gone.cs")));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    expect(run.ms).toBeLessThan(2000);
    expect(journalOf().edited).toEqual(["gone.cs"]);
  });

  test("a journal written before file_hinted existed still works", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const old = journalOf();
    delete old.file_hinted;
    writeFileSync(join(h.workdir, "sessions", "sess-a.json"), JSON.stringify(old));
    expect(contextOf((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout)).not.toBeNull();
    expect(journalOf().file_hinted).toEqual(["a.cs"]);
  });

  test("an edit that finishes while a slow read waits on the hub is not lost", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    let release!: () => void;
    const gate = new Promise<void>((r) => { release = r; });
    let arrived!: () => void;
    const slowReadArrived = new Promise<void>((r) => { arrived = r; });
    const proxy = Bun.serve({
      port: 0,
      async fetch(req) {
        const u = new URL(req.url);
        if (u.pathname === "/api/file" && u.searchParams.get("path") === "a.cs") { arrived(); await gate; }
        return fetch(h.url + u.pathname + u.search, { method: req.method, headers: req.headers, body: req.body });
      },
    });
    try {
      h.writeConfig(`http://127.0.0.1:${proxy.port}`);
      const read = h.runHook(tool(root, "Read", join(root, "a.cs")));
      await slowReadArrived;
      await h.runHook(tool(root, "Edit", join(root, "y.cs")));
      release();
      expect(contextOf((await read).stdout)).not.toBeNull();
      const journal = journalOf();
      expect(journal.edited).toEqual(["y.cs"]);
      expect(journal.file_hinted).toEqual(["a.cs"]);
    } finally {
      release();
      proxy.stop(true);
    }
  });

  test("a tool with no path or a tool the agent does not know prints nothing", async () => {
    const root = h.makeRepo();
    expect((await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: {} })).stdout).toBe("");
    expect((await h.runHook(tool(root, "Bash", join(root, "a.cs")))).stdout).toBe("");
  });
});
