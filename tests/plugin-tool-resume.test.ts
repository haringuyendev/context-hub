import { createHash } from "node:crypto";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ADAPTERS } from "../plugin/core/adapters";
import { updateJournal } from "../plugin/core/journal";
import { openStore } from "../plugin/core/output-store";
import { BATCH_TOOL, EXEC_TOOL } from "../plugin/core/sandbox-policy";
import { startHarness, type Harness } from "./plugin-hook-harness";

const ROOT = resolve(import.meta.dir, "..");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");

type B = { rpc(method: string, params?: unknown): Promise<any>; stop(): void };
let cfg: string;
let work: string;
let bridges: B[];

function startBridge(dir: string): B {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "remote", install_dir: ROOT }));
  writeFileSync(join(cfg, "token"), "tok-test");
  mkdirSync(join(cfg, "home", ".claude"), { recursive: true });
  const env: Record<string, string> = { ...(process.env as Record<string, string>), CTXHUB_CONFIG_DIR: cfg, HOME: join(cfg, "home") };
  delete env.CTXHUB_TOKEN;
  delete env.CTXHUB_WORKDIR;
  const proc = Bun.spawn(["bun", BRIDGE], { cwd: dir, env, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  const reader = proc.stdout.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let n = 0;
  const b: B = {
    rpc: async (method, params) => {
      proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: ++n, method, params }) + "\n");
      proc.stdin.flush();
      const deadline = Date.now() + 20_000;
      for (;;) {
        const i = buffer.indexOf("\n");
        if (i >= 0) { const line = buffer.slice(0, i); buffer = buffer.slice(i + 1); return JSON.parse(line); }
        if (Date.now() > deadline) throw new Error("no answer from the bridge");
        const { value, done } = await reader.read();
        if (done) throw new Error("bridge closed");
        buffer += decoder.decode(value);
      }
    },
    stop: () => { try { proc.stdin.end(); } catch { /* closed */ } proc.kill(); },
  };
  bridges.push(b);
  return b;
}

const call = (b: B, name: string, args: unknown) => b.rpc("tools/call", { name, arguments: args });
const text = (r: any): string => r.result.content[0].text;
const bytes = (s: string) => Buffer.byteLength(s);
const at = "2026-11-21T10:00:00.000Z";

type Rec = { kind: string; label?: string; text?: string; file?: string; line?: number; exit_code?: number };
const user = (t: string): Rec => ({ kind: "user", label: "human", text: t });
const edit = (file: string, line?: number): Rec => ({ kind: "edit", label: "tool", file, ...(line ? { line } : {}) });
const cmd = (t: string, exit_code?: number): Rec => ({ kind: "command", label: "tool", text: t, ...(exit_code !== undefined ? { exit_code } : {}) });

function writeJournal(session: string, records: Rec[], extra: Record<string, unknown> = {}) {
  const dir = join(work, ".ctxhub", "sessions");
  mkdirSync(dir, { recursive: true });
  const j = {
    session_id: session, started_at: at, start_head: "h", start_dirty: [], edited: [], injected: [], file_hinted: [], noted_files: [],
    records: records.map((r) => ({ ...r, at })), next_seq: records.length, epoch: "e1", ...extra,
  };
  writeFileSync(join(dir, `${session}.json`), JSON.stringify(j));
}

function setCurrent(session: string) {
  const s = openStore(join(cfg, "sandbox"));
  try { s.setCurrentSession(work, session); } finally { s.close(); }
}

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-work-")));
  mkdirSync(join(work, ".ctxhub"), { recursive: true });
  writeFileSync(join(work, ".ctxhub", "repo.json"), JSON.stringify({ project: "medviet", repo: "his", conventions: "generic" }));
  bridges = [];
});
afterEach(() => {
  for (const b of bridges) b.stop();
  rmSync(cfg, { recursive: true, force: true });
  rmSync(work, { recursive: true, force: true });
});

describe("hub_resume", () => {
  test("is listed with readOnlyHint", async () => {
    const b = startBridge(work);
    const t = (await b.rpc("tools/list")).result.tools.find((x: any) => x.name === "hub_resume");
    expect(t.annotations.readOnlyHint).toBe(true);
  });

  test("state block is at most 2048 bytes with the four sections", async () => {
    writeJournal("s1", [
      user("Sửa lỗi kê đơn"), edit("src/a.ts", 3), edit("src/b.ts"), cmd("bun test a", 1), cmd("bun test a", 0), cmd("bun test b\nerror: boom", 1), cmd("bunx tsc --noEmit", 0),
    ]);
    setCurrent("s1");
    const t = text(await call(startBridge(work), "hub_resume", {}));
    expect(bytes(t)).toBeLessThanOrEqual(2048);
    for (const h of ["Đang làm", "File đã sửa", "Lệnh gần nhất", "Lỗi đang mở"]) expect(t).toContain(h);
    expect(t).toContain("Sửa lỗi kê đơn");
    expect(t).toContain("src/b.ts");
  });

  test("open error excludes a command that later passed", async () => {
    writeJournal("s1", [cmd("bun test a", 1), cmd("bun test b\nerror: boom", 1), cmd("bun test a", 0), cmd("ls", 0)]);
    setCurrent("s1");
    const t = text(await call(startBridge(work), "hub_resume", {}));
    const open = t.split("Lỗi đang mở:")[1]!;
    expect(open).toContain("bun test b");
    expect(open).toContain("error: boom");
    expect(open).not.toContain("bun test a");
  });

  test("a failure whose newest run failed stays open; one with no exit code never opens", async () => {
    writeJournal("s1", [cmd("make", 2), cmd("make", 1), cmd("sleep 9")]);
    setCurrent("s1");
    const open = text(await call(startBridge(work), "hub_resume", {})).split("Lỗi đang mở:")[1]!;
    expect(open).toContain("make → 1");
    expect(open).not.toContain("make → 2");
    expect(open).not.toContain("sleep");
  });

  test("hub_exec runs of different scripts stay apart; the same script passing closes its failure", async () => {
    const fp = (c: string) => createHash("sha256").update(c).digest("hex").slice(0, 8);
    writeJournal("s1", [cmd(`hub_exec shell [${fp("bun test")}] #i1`, 1), cmd(`hub_exec shell [${fp("ls")}]`, 0), cmd(`hub_exec shell [${fp("make")}] #i2`, 2), cmd(`hub_exec shell [${fp("make")}]`, 0)]);
    setCurrent("s1");
    const open = text(await call(startBridge(work), "hub_resume", {})).split("Lỗi đang mở:")[1]!;
    expect(open).toContain(fp("bun test")); // a passing different script does not close it
    expect(open).not.toContain(fp("make")); // the same script passing does
  });

  test("a 3 KB file path cannot trap the cursor", async () => {
    writeJournal("s1", [{ kind: "edit", label: "tool", file: "p/" + "d".repeat(3000), text: "t".repeat(3000) } as Rec]);
    setCurrent("s1");
    const b = startBridge(work);
    const first = text(await call(b, "hub_resume", { seq: 1 }));
    expect(bytes(first)).toBeLessThanOrEqual(2048);
    const next = JSON.parse(first.split("hub_resume ").pop()!).cursor;
    expect(Number(next)).toBeGreaterThan(0);
    const again = text(await call(b, "hub_resume", { seq: 1, cursor: next }));
    expect(bytes(again)).toBeLessThanOrEqual(2048);
    expect(again.includes("hub_resume ") ? Number(JSON.parse(again.split("hub_resume ").pop()!).cursor) : Infinity).toBeGreaterThan(Number(next));
  });

  test("the file line is cut at 160 characters", async () => {
    writeJournal("s1", Array.from({ length: 6 }, (_, i) => edit(`src/${"f".repeat(40)}${i}.ts`)));
    setCurrent("s1");
    const t = text(await call(startBridge(work), "hub_resume", {}));
    const line = t.split("File đã sửa:\n- ")[1]!.split("\n")[0]!;
    expect([...line].length).toBeLessThanOrEqual(160);
  });

  test("a block of long multi-byte lines still fits 2048 bytes", async () => {
    const long = (n: number) => `Kiểm tra đơn thuốc số ${n} ` + "ệ".repeat(300);
    const recs: Rec[] = [user(long(0))];
    for (let i = 0; i < 12; i++) recs.push(edit(`src/${"đ".repeat(30)}${i}.ts`), cmd(long(i), 1));
    writeJournal("s1", recs);
    setCurrent("s1");
    expect(bytes(text(await call(startBridge(work), "hub_resume", {})))).toBeLessThanOrEqual(2048);
  });

  test("seq counts from next_seq; a long line becomes a seq pointer and seq returns it whole", async () => {
    const longText = "Yêu cầu dài " + "x".repeat(600);
    writeJournal("s1", [user(longText), edit("a.ts"), cmd("ls", 0)], { next_seq: 40 }); // 37 records already aged out of the journal
    setCurrent("s1");
    const b = startBridge(work);
    const t = text(await call(b, "hub_resume", {}));
    expect(t).toContain("… (seq 38)");
    expect(t).not.toContain("xxxxxxxxxx");
    const whole = text(await call(b, "hub_resume", { seq: 38 }));
    expect(whole).toContain(longText.slice(0, 500));
    expect(whole).toContain("seq 38 · user");
    expect(bytes(whole)).toBeLessThanOrEqual(2048);
    expect(text(await call(b, "hub_resume", { seq: 37 }))).toContain("đã trôi khỏi sổ");
  });

  test("a record longer than 2048 bytes comes in pages joined by cursor", async () => {
    const body = "Đ" + "ệ".repeat(1800); // about 5.4 KB
    writeJournal("s1", [user(body)]);
    setCurrent("s1");
    const b = startBridge(work);
    let got = "";
    let cursor: string | undefined;
    for (let page = 0; page < 6; page++) {
      const t = text(await call(b, "hub_resume", cursor === undefined ? { seq: 1 } : { seq: 1, cursor }));
      expect(bytes(t)).toBeLessThanOrEqual(2048);
      const rest = t.slice(t.indexOf("\n") + 1); // the first line is the record's head
      const marker = rest.lastIndexOf("\n… còn tiếp: hub_resume ");
      got += marker < 0 ? rest : rest.slice(0, marker);
      if (marker < 0) break;
      cursor = JSON.parse(rest.slice(marker).split("hub_resume ")[1]!).cursor;
    }
    expect(got).toBe(body);
  });

  test("aged-out seq", async () => {
    writeJournal("s1", [user("x")]);
    setCurrent("s1");
    expect(text(await call(startBridge(work), "hub_resume", { seq: 999999 }))).toContain("đã trôi khỏi sổ");
  });

  test("the session comes from currentSession, else the repo's newest journal", async () => {
    writeJournal("old", [user("việc của phiên cũ")]);
    writeJournal("new", [user("việc của phiên mới")]);
    utimesSync(join(work, ".ctxhub", "sessions", "old.json"), new Date(2020, 1, 1), new Date(2020, 1, 1));
    const b = startBridge(work);
    expect(text(await call(b, "hub_resume", {}))).toContain("phiên mới"); // no current session recorded
    setCurrent("old");
    expect(text(await call(b, "hub_resume", {}))).toContain("phiên cũ");
  });

  test("a folder that is not enrolled gets a plain reason", async () => {
    const bare = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-bare-")));
    try {
      const r = await call(startBridge(bare), "hub_resume", {});
      expect(text(r)).toContain("chưa ghi danh");
    } finally { rmSync(bare, { recursive: true, force: true }); }
  });

  test("an enrolled repo with no journal says so", async () => {
    expect(text(await call(startBridge(work), "hub_resume", {}))).toContain("chưa có sổ phiên");
  });
});

describe("claude-code command records for the sandbox tools", () => {
  const claude = ADAPTERS["claude-code"]!;
  const fp = (code: string) => createHash("sha256").update(code).digest("hex").slice(0, 8);
  const post = (tool_name: string, tool_input: unknown, reply: unknown) =>
    ({ hook_event_name: "PostToolUse", tool_name, tool_input, tool_response: { content: [{ type: "text", text: typeof reply === "string" ? reply : JSON.stringify(reply) }] } });

  test("hub_exec shell is a label with the store id and exit code, never the code", () => {
    const c = claude.command!(post(EXEC_TOOL, { language: "shell", code: "bun test SECRETCODE" }, { id: "ab12", exit_code: 3, bytes: 9, stored: true, excerpt: "" }));
    expect(c).toEqual({ command: `hub_exec shell [${fp("bun test SECRETCODE")}] #ab12`, exit_code: 3 });
    expect(claude.command!(post(EXEC_TOOL, { language: "shell", code: "x" }, { exit_code: 0, bytes: 1, stored: false, excerpt: "" }))).toEqual({ command: `hub_exec shell [${fp("x")}]`, exit_code: 0 });
    expect(claude.command!(post(EXEC_TOOL, { language: "shell", code: "x" }, "refused"))).toEqual({ command: `hub_exec shell [${fp("x")}]` });
    expect(claude.command!(post(EXEC_TOOL, { language: "javascript", code: "1" }, { exit_code: 0 }))).toBeNull();
  });

  test("hub_batch is its labels with the first failing exit code, never the commands", () => {
    const input = { commands: [{ label: "build", command: "make SECRET" }, { label: "test", command: "bun test" }] };
    const ok = { commands: [{ label: "build", exit_code: 0, bytes: 1 }, { label: "test", exit_code: 0, bytes: 1 }] };
    const bad = { commands: [{ label: "build", exit_code: 0, bytes: 1 }, { label: "test", exit_code: 4, bytes: 1 }] };
    expect(claude.command!(post(BATCH_TOOL, input, ok))).toEqual({ command: "hub_batch: build, test", exit_code: 0 });
    expect(claude.command!(post(BATCH_TOOL, input, bad))).toEqual({ command: "hub_batch: build, test", exit_code: 4 });
    expect(claude.command!(post(BATCH_TOOL, input, "refused"))).toEqual({ command: "hub_batch: build, test" });
  });
});

describe("hooks keep the session book", () => {
  let h: Harness;
  let repo: string;
  beforeAll(async () => {
    h = await startHarness();
    repo = realpathSync(h.makeRepo());
    await h.runHook(h.sessionStart(repo, "sess-a"));
  });
  afterAll(() => h.stop());
  const post = (tool_name: string, output: unknown, tool_input: unknown = {}, session_id = "sess-a") =>
    ({ session_id, cwd: repo, hook_event_name: "PostToolUse", tool_name, tool_input, tool_response: { content: [{ type: "text", text: JSON.stringify(output) }] } });
  const journalText = (): string => {
    updateJournal({ workdir: h.workdir } as any, "sess-a", () => {});
    return readFileSync(join(h.workdir, "sessions", "sess-a.json"), "utf8");
  };

  test("hub_exec is journaled without its code, hub_batch without its commands", async () => {
    await h.runHook(post(EXEC_TOOL, { id: "zz9", exit_code: 0, bytes: 4, stored: true, excerpt: "" }, { language: "shell", code: "bun test SECRETCODE" }));
    await h.runHook(post(BATCH_TOOL, { commands: [{ label: "lint-step", exit_code: 0, bytes: 1 }] }, { commands: [{ label: "lint-step", command: "bunx SECRETBATCH" }] }));
    const log = journalText();
    expect(log).not.toContain("SECRETCODE");
    expect(log).not.toContain("SECRETBATCH");
    expect(log).toMatch(/hub_exec shell \[[0-9a-f]{8}\] #zz9/);
    expect(log).toContain("hub_batch: lint-step");
  });

  test("hook records the current session for the bridge", async () => {
    await h.runHook({ ...post("Read", "x", { file_path: join(repo, "a.txt") }), session_id: "sess-7" });
    const s = openStore(join(h.configDir, "sandbox"));
    try { expect(s.currentSession(repo)).toBe("sess-7"); } finally { s.close(); }
    await h.runHook(h.sessionStart(repo, "sess-8"));
    const s2 = openStore(join(h.configDir, "sandbox"));
    try { expect(s2.currentSession(repo)).toBe("sess-8"); } finally { s2.close(); }
  });

  test("a folder the cache does not know leaves the store alone", async () => {
    const stray = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-stray-")));
    try {
      await h.runHook({ session_id: "sess-z", cwd: stray, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: { file_path: join(stray, "x") } });
      const s = openStore(join(h.configDir, "sandbox"));
      try { expect(s.currentSession(stray)).toBeNull(); } finally { s.close(); }
    } finally { rmSync(stray, { recursive: true, force: true }); }
  });
});

describe("hub_resume saved section", () => {
  test("lists saved names with size and age, within 2048 bytes; absent when nothing saved", async () => {
    writeJournal("s1", [user("x"), cmd("ls", 0)]);
    setCurrent("s1");
    const b = startBridge(work);
    expect(text(await call(b, "hub_resume", {}))).not.toContain("Đã lưu");
    const s = openStore(join(cfg, "sandbox"));
    try { await s.saveNamed(work, "endpoints", [1, 2, 3]); await s.saveNamed(work, "tables", { a: 1 }); } finally { s.close(); }
    const t = text(await call(b, "hub_resume", {}));
    expect(t).toContain("Đã lưu:");
    expect(t).toMatch(/- endpoints \(7 B, 0 phút\)/);
    expect(t).toContain("- tables (");
    expect(bytes(t)).toBeLessThanOrEqual(2048);
  });

  test("saved list is dropped first when space is tight: the other sections keep their full shape", async () => {
    const c = (i: number) => cmd(`bun test ${"t".repeat(90)}${i}`, 1);
    writeJournal("s1", [user("y".repeat(100)), ...Array.from({ length: 8 }, (_, i) => edit(`src/${"d".repeat(10)}${i}.ts`)), ...Array.from({ length: 6 }, (_, i) => c(i))]);
    setCurrent("s1");
    const b = startBridge(work);
    const before = text(await call(b, "hub_resume", {}));
    expect(before).not.toContain("Đã lưu");
    expect((before.match(/^- bun test /gm) ?? []).length).toBe(8); // 5 recent commands + 3 open errors: the first shape
    const s = openStore(join(cfg, "sandbox"));
    try { for (let i = 0; i < 10; i++) await s.saveNamed(work, `${"n".repeat(70)}-${i}`, i); } finally { s.close(); }
    const t = text(await call(b, "hub_resume", {}));
    expect(bytes(t)).toBeLessThanOrEqual(2048);
    expect(t).not.toContain("Đã lưu");
    expect(t).toBe(before);
  });

  test("more than 10 names end with a +N khác line", async () => {
    writeJournal("s1", [user("x")]);
    setCurrent("s1");
    const s = openStore(join(cfg, "sandbox"));
    try { for (let i = 0; i < 12; i++) await s.saveNamed(work, `r-${i}`, i); } finally { s.close(); }
    const t = text(await call(startBridge(work), "hub_resume", {}));
    expect((t.match(/^- r-/gm) ?? []).length).toBe(10);
    expect(t).toContain("+2 khác");
  });
});
