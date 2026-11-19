import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { renderState } from "../plugin/core/render";
import type { RepoContext } from "../plugin/core/repo";
import type { KnowledgeLine, NoteView, RepoStateView } from "../plugin/core/types";
import { contextOf, ORIGIN, plainLines, startHarness, type Harness } from "./plugin-hook-harness";

const STOP = resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts");
const SKILL = resolve(import.meta.dir, "..", "plugin", "skills", "remember", "SKILL.md");
const KHO_ORIGIN = "git@example.com:org/kho.git";
const bytes = (s: string) => new TextEncoder().encode(s).length;

let h: Harness;
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

type Item = { repo?: string; key?: string; kind: string; title: string; body: string; refs?: { files?: string[] } };

/** Writes one knowledge item the way an agent does: `hub_submit` with `kind: "knowledge"` over MCP. */
async function putItem(knowledge: Item): Promise<string> {
  const res = await fetch(`${h.url}/mcp`, {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${h.token}` },
    body: JSON.stringify({
      jsonrpc: "2.0", id: 1, method: "tools/call",
      params: { name: "hub_submit", arguments: { kind: "knowledge", project: "medviet", knowledge } },
    }),
  });
  const body = (await res.json()) as any;
  if (body.result?.isError) throw new Error(body.result.content[0].text);
  return JSON.parse(body.result.content[0].text).key as string;
}

const tool = (cwd: string, name: string, file_path: string, sessionId = "sess-a") =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: name, tool_input: { file_path } });
const journalOf = (sessionId = "sess-a") => JSON.parse(readFileSync(join(h.workdir, "sessions", `${sessionId}.json`), "utf8"));
const knowledgeLines = (text: string) => plainLines(text).filter((l) => /^- \[(decision|convention|fact|guide)\] /.test(l));

async function stopIn(cwd: string, env: Record<string, string> = {}, active = false) {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir, ...env };
  delete e.CTXHUB_TOKEN;
  const proc = Bun.spawn([process.execPath, STOP], {
    env: e as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({ session_id: "sess-a", cwd, hook_event_name: "Stop", stop_hook_active: active })),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code };
}

/** A parent folder with two checkouts that keep their own `.ctxhub/`, as on a machine with many repos under one folder. */
async function parentWithTwoRepos() {
  await h.call("POST", "/api/repos", {
    project: "medviet", repo: "kho", origin: KHO_ORIGIN, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
  });
  const parent = realpathSync(h.tmp("parent"));
  const child = (name: string, origin: string) => {
    const root = join(parent, name);
    mkdirSync(root, { recursive: true });
    h.initRepo(root, origin);
    mkdirSync(join(root, ".ctxhub"), { recursive: true });
    writeFileSync(join(root, ".ctxhub", "indexing.json"), JSON.stringify({ head: "x", at: Date.now() })); // no index job outlives the test
    return root;
  };
  return { parent, his: child("his", ORIGIN), kho: child("kho", KHO_ORIGIN) };
}
const ownWorkdir = { CTXHUB_WORKDIR: "" };

describe("knowledge in the state block", () => {
  test("the state block lists knowledge titles with sources and no bodies", async () => {
    for (let n = 1; n <= 6; n++) await putItem({ repo: "his", kind: "convention", title: `Quy ước số ${n}`, body: `NỘI-DUNG-RIÊNG-${n}` });
    await putItem({ kind: "decision", title: "Quyết định chung của project", body: "NỘI-DUNG-PROJECT" });
    const root = h.makeRepo();
    const text = contextOf((await h.runHook(h.sessionStart(root))).stdout)!;
    expect(text).toContain("Tri thức");
    const lines = knowledgeLines(text);
    expect(lines).toHaveLength(5);
    expect(lines[0]).toBe("- [convention] Quy ước số 6"); // repo items first, newest first
    expect(text).not.toContain("NỘI-DUNG");
    for (const l of lines) expect(plainLines(text)[plainLines(text).indexOf(l) + 1]).toStartWith("  source: ");
    expect(bytes(text)).toBeLessThanOrEqual(4096);
  });

  test("knowledge lines are dropped before work notes when the block is full", async () => {
    const root = mkdtempSync(join(tmpdir(), "ctxhub-kn-render-"));
    try {
      const ctx = { root, git: false, cfg: { project: "medviet", repo: "his" } } as unknown as RepoContext;
      const long = (n: number) => `Ghi chú dài số ${n} `.repeat(30);
      const note = (n: number): NoteView => ({
        id: n, session_id: `s-${n}`, created_at: "2026-11-10T00:00:00Z", branch: "main", commit: "", auto: false, dirty: false,
        refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
        sections: { doing: long(n), done: "", decisions: "", abandoned: "", pointers: "", next: long(n) },
        later_files: [], stale: { unknown: true }, source: { submission_id: n, repo: "his", file: `s-${n}`, kind: "note" },
      });
      const item = (n: number): KnowledgeLine => ({
        key: `muc-${n}`, kind: "fact", title: `Tiêu đề tri thức rất dài số ${n} ${"ữ".repeat(150)}`, repo: "his",
        updated_at: "2026-11-10T00:00:00Z", source: { submission_id: 100 + n, repo: "his", file: `muc-${n}`, kind: "knowledge" },
      });
      const state: RepoStateView = {
        project: "medviet", repo: "his", branch: "main", index: null,
        notes: [note(1), note(2), note(3)], unwritten: [], knowledge: [1, 2, 3, 4, 5].map(item),
      };
      const out = await renderState(ctx, state, null, join(root, ".ctxhub", "notes", "s.md"));
      expect(bytes(out)).toBeLessThanOrEqual(4096);
      for (const n of [1, 2, 3]) expect(out).toContain(`Ghi chú dài số ${n}`);
      expect(out).toContain("ghi chú làm việc của phiên này");
      const shown = knowledgeLines(out);
      expect(shown.length).toBeGreaterThan(0);
      expect(shown.length).toBeLessThan(5);
      expect(out.indexOf("Ghi chú dài số 3")).toBeLessThan(out.indexOf("Tri thức") === -1 ? Infinity : out.indexOf("Tri thức"));

      // a hub that sends no knowledge field gives the block it gave before
      const { knowledge: _, ...old } = state;
      expect(await renderState(ctx, old, null)).not.toContain("Tri thức");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("the first touch of another repo shows that repo's knowledge titles", async () => {
    const { parent, kho } = await parentWithTwoRepos();
    await putItem({ repo: "kho", kind: "guide", title: "Cách chạy kho cục bộ", body: "chạy bun dev" });
    await putItem({ repo: "his", kind: "fact", title: "Tri thức của repo his", body: "x" });
    const first = await h.runHook(tool(parent, "Edit", join(kho, "lib", "b.ts")), ownWorkdir);
    const text = contextOf(first.stdout)!;
    expect(text).toContain("- [guide] Cách chạy kho cục bộ");
    expect(text).not.toContain("Tri thức của repo his");
    expect(text).not.toContain("chạy bun dev");
  });
});

describe("knowledge in the file hint", () => {
  test("a file with a knowledge item and no work note gets a hint once", async () => {
    await putItem({ repo: "his", kind: "convention", title: "Không đổi chữ ký hàm Kê đơn", body: "Client cũ còn gọi.\nDòng thứ hai.", refs: { files: ["a.cs"] } });
    const root = h.makeRepo();
    const first = contextOf((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout)!;
    expect(first).toContain("[convention] Không đổi chữ ký hàm Kê đơn");
    expect(first).toContain("Client cũ còn gọi.");
    expect(first).not.toContain("Dòng thứ hai.");
    expect(first).toContain("source:");
    expect((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout).toBe("");
    expect(journalOf().file_hinted).toEqual(["a.cs"]);
  });

  test("the file hint puts the knowledge item before the note and stays within 1024 bytes", async () => {
    await putItem({ repo: "his", kind: "decision", title: "Giữ API cũ", body: "Lý do: app di động.", refs: { files: ["a.cs"] } });
    await h.postNote(h.noteInput(1, {
      refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing: "", done: "", decisions: "QUYẾT-ĐỊNH-GHI-CHÚ", abandoned: "", pointers: "", next: "" },
    }));
    const root = h.makeRepo();
    const one = contextOf((await h.runHook(tool(root, "Read", join(root, "a.cs")))).stdout)!;
    expect(one.indexOf("[decision] Giữ API cũ")).toBeGreaterThan(-1);
    expect(one.indexOf("[decision] Giữ API cũ")).toBeLessThan(one.indexOf("QUYẾT-ĐỊNH-GHI-CHÚ"));
    expect(one).toContain("không kiểm được"); // the hub has no index of this repo: staleness unknown, worded as for a note

    for (let n = 2; n <= 5; n++) {
      await putItem({ repo: "his", kind: "fact", title: `Mục ${n} ${"ệ".repeat(190)}`, body: "ữ".repeat(400), refs: { files: ["a.cs"] } });
    }
    for (const n of [2, 3]) await h.postNote(h.noteInput(n, { refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] } }));
    const many = contextOf((await h.runHook(tool(root, "Read", join(root, "a.cs"), "sess-b"))).stdout)!;
    expect(bytes(many)).toBeLessThanOrEqual(1024);
    expect(knowledgeLines(many).length).toBeGreaterThan(0);
  });
});

describe("knowledge in recall", () => {
  test("a prompt that names an item injects its body once in the session", async () => {
    const key = await putItem({ repo: "his", kind: "convention", title: "Lưu thời gian theo UTC", body: "Mọi cột thời gian lưu UTC.\nĐổi sang giờ Việt Nam ở giao diện." });
    await h.postNote(h.noteInput(1, { refs: { files: ["t.cs"], symbols: [], features: [], tickets: [] } }));
    const root = h.makeRepo();
    const prompt = "nhắc lại quy ước lưu thời gian theo UTC";
    const first = contextOf((await h.runHook(h.prompt(root, prompt))).stdout)!;
    expect(first).toContain("- [convention] Lưu thời gian theo UTC");
    expect(first).toContain("Mọi cột thời gian lưu UTC.");
    expect(first).toContain("Đổi sang giờ Việt Nam ở giao diện.");
    expect(first).toContain("source:");
    expect(bytes(first)).toBeLessThanOrEqual(2048);
    expect(journalOf().injected).toContain(`knowledge:his:${key}`);
    const again = contextOf((await h.runHook(h.prompt(root, prompt))).stdout) ?? "";
    expect(again).not.toContain("Mọi cột thời gian lưu UTC.");
  });
});

describe("knowledge in the stop ask", () => {
  const LINE = /mục tri thức/g;

  test("the stop ask carries the knowledge line once, also when it names two repos", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Edit", join(root, "a.cs")));
    const one = JSON.parse((await stopIn(root)).stdout);
    expect(one.reason.match(LINE)).toHaveLength(1);
    expect(one.reason).toContain("hub_submit");

    const { parent, his, kho } = await parentWithTwoRepos();
    await h.runHook(tool(parent, "Edit", join(his, "src", "a.cs"), "sess-a"), ownWorkdir);
    await h.runHook(tool(parent, "Edit", join(kho, "lib", "b.ts"), "sess-a"), ownWorkdir);
    const two = JSON.parse((await stopIn(parent, ownWorkdir)).stdout);
    expect(two.reason).toContain("medviet/kho");
    expect(two.reason.match(LINE)).toHaveLength(1);
  });

  test("a note submitted by the plugin carries agent claude-code", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Edit", join(root, "a.cs")));
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(join(h.workdir, "notes", "sess-a.md"), "## Đang làm dở\nViết phần đọc\n");
    expect((await stopIn(root, {}, true)).code).toBe(0);
    // no secret scan in this harness, so the note goes without prose; the file view lists it all the same
    const prose = await h.call<{ notes: NoteView[] }>("GET", "/api/file?project=medviet&repo=his&path=a.cs");
    expect(prose.notes).toHaveLength(1);
    expect(prose.notes[0]!.agent).toBe("claude-code");

    // the automatic note of the session-end job
    await h.runHook(tool(root, "Edit", join(root, "b.cs"), "sess-e"));
    await h.runHook({ session_id: "sess-e", cwd: root, hook_event_name: "SessionEnd", reason: "other" });
    const autoNotes = async () => {
      const file = await h.call<{ notes: NoteView[] }>("GET", "/api/file?project=medviet&repo=his&path=b.cs").catch(() => ({ notes: [] }));
      return file.notes.filter((n) => n.session_id === "sess-e");
    };
    let found: NoteView[] = [];
    for (let i = 0; i < 80 && found.length === 0; i++) { found = await autoNotes(); if (!found.length) await Bun.sleep(50); }
    expect(found).toHaveLength(1);
    expect(found[0]!.auto).toBe(true);
    expect(found[0]!.agent).toBe("claude-code");
  });
});

/** An enrolled folder (no git) `kn-docs` whose `a.txt` is a minute old, and an item "Tài liệu gốc" that references it. */
async function folderWithItem(): Promise<string> {
  const root = join(h.tmp("kn-folder"), "docs");
  mkdirSync(root, { recursive: true });
  const old = new Date(Date.now() - 60_000);
  writeFileSync(join(root, "a.txt"), "nội dung");
  utimesSync(join(root, "a.txt"), old, old);
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: "" };
  delete e.CTXHUB_TOKEN;
  delete e.CTXHUB_URL;
  const cli = resolve(import.meta.dir, "..", "engine", "cli.ts");
  const proc = Bun.spawn(["bun", cli, "enroll", "--project", "medviet", "--repo", root, "--name", "kn-docs"], { env: e as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: "ignore" });
  if ((await proc.exited) !== 0) throw new Error(await new Response(proc.stderr).text());
  writeFileSync(join(root, ".ctxhub", "indexing.json"), JSON.stringify({ head: "", at: Date.now() })); // no index job outlives the test
  await putItem({ repo: "kn-docs", kind: "fact", title: "Tài liệu gốc của phòng khám", body: "Bản này là gốc.", refs: { files: ["a.txt"] } });
  return root;
}

describe("knowledge edge cases", () => {
  test("in a non-git folder a recalled knowledge item reports staleness by file modification time, the same as its file hint", async () => {
    const root = await folderWithItem();
    const later = new Date(Date.now() + 60_000);
    utimesSync(join(root, "a.txt"), later, later);
    const hint = contextOf((await h.runHook(tool(root, "Read", join(root, "a.txt"), "f-1"), ownWorkdir)).stdout)!;
    const recalled = contextOf((await h.runHook(h.prompt(root, "tài liệu gốc của phòng khám", "f-2"), ownWorkdir)).stdout)!;
    const STALE = "  1 file đã đổi sau khi ghi chú";
    expect(plainLines(hint)).toContain(STALE);
    expect(recalled).toContain("- [fact] Tài liệu gốc của phòng khám");
    expect(plainLines(recalled)).toContain(STALE);
  });

  test("a title with a newline stays on one line in the state block", async () => {
    await putItem({ repo: "his", kind: "fact", title: "Dòng một\nDòng hai", body: "x" });
    const text = contextOf((await h.runHook(h.sessionStart(h.makeRepo()))).stdout)!;
    expect(knowledgeLines(text)).toEqual(["- [fact] Dòng một Dòng hai"]);
  });

  test("a recalled knowledge item comes before a recalled note, within 2048 bytes", async () => {
    await h.postNote(h.noteInput(1, {
      refs: { files: ["t.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing: "", done: "", decisions: "Lưu thời gian theo UTC trong bảng đơn thuốc", abandoned: "", pointers: "", next: "" },
    }));
    await putItem({ repo: "his", kind: "convention", title: "Lưu thời gian theo UTC", body: `Mọi cột thời gian lưu UTC. ${"ữ".repeat(1900)}` });
    const text = contextOf((await h.runHook(h.prompt(h.makeRepo(), "lưu thời gian theo UTC trong bảng đơn thuốc"))).stdout)!;
    expect(bytes(text)).toBeLessThanOrEqual(2048);
    const k = text.indexOf("- [convention] Lưu thời gian theo UTC");
    const n = text.indexOf("- [note]");
    expect(k).toBeGreaterThan(-1);
    expect(n).toBeGreaterThan(k);
    expect(journalOf().injected.filter((x: string) => x.startsWith("knowledge:his:"))).toHaveLength(1);
  });

  test("a project-wide item is recalled from a parent folder once a repo is touched, once", async () => {
    const { parent, his } = await parentWithTwoRepos();
    const key = await putItem({ kind: "decision", title: "Dùng PostgreSQL cho báo cáo", body: "Báo cáo đọc từ PostgreSQL bản sao." });
    const prompt = "vì sao dùng PostgreSQL cho báo cáo";
    expect((await h.runHook(h.prompt(parent, prompt), ownWorkdir)).stdout).toBe(""); // nothing before a touch
    await h.runHook(tool(parent, "Read", join(his, "a.txt")), ownWorkdir);
    const first = contextOf((await h.runHook(h.prompt(parent, prompt), ownWorkdir)).stdout)!;
    expect(first).toContain("- [decision] Dùng PostgreSQL cho báo cáo");
    expect(first).toContain("Báo cáo đọc từ PostgreSQL bản sao.");
    const hisJournal = JSON.parse(readFileSync(join(his, ".ctxhub", "sessions", "sess-a.json"), "utf8"));
    expect(hisJournal.injected).toContain(`knowledge::${key}`);
    const again = contextOf((await h.runHook(h.prompt(parent, prompt), ownWorkdir)).stdout) ?? "";
    expect(again).not.toContain("Báo cáo đọc từ PostgreSQL bản sao.");
  });

  test("in a folder that is not a git repo the file hint counts a knowledge item's staleness by modification time", async () => {
    const root = await folderWithItem();
    const read = (sessionId: string) => h.runHook(tool(root, "Read", join(root, "a.txt"), sessionId), ownWorkdir);
    expect(contextOf((await read("f-1")).stdout)).toContain("chưa file nào đổi sau khi ghi chú");
    const later = new Date(Date.now() + 60_000);
    utimesSync(join(root, "a.txt"), later, later);
    expect(contextOf((await read("f-2")).stdout)).toContain("1 file đã đổi sau khi ghi chú");
  });
});

describe("remember skill", () => {
  test("the remember skill names hub_submit and the four kinds", () => {
    const text = readFileSync(SKILL, "utf8");
    expect(text).toStartWith("---\nname: remember\n");
    expect(text).toContain("hub_submit");
    for (const kind of ["decision", "convention", "fact", "guide"]) expect(text).toContain(kind);
    expect(text).toContain("ghi lại quyết định này");
    expect(text).toContain("2.000");
    expect(text).toContain("supersedes");
    expect(text).toContain("retired");
  });
});
