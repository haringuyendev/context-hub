import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { appendRecords, BATCH_RECORDS, MAX_PENDING_FILES, CUT_MARKER, flushRecords, MAX_QUEUE_BYTES, MAX_RECORD_BYTES, MAX_RECORD_CHARS, MAX_RECORDS_PER_JOURNAL, pushRecords, toRecord } from "../plugin/core/session-log";
import { updateJournal, type Journal } from "../plugin/core/journal";
import { startHarness, type Harness } from "./plugin-hook-harness";

const ROOT = resolve(import.meta.dir, "..");
const HOOK = join(ROOT, "plugin", "hooks", "hook.ts");
const STOP = join(ROOT, "plugin", "hooks", "stop.ts");

let h: Harness;
beforeEach(async () => { h = await startHarness(); });
afterEach(() => h.stop());

/** Runs a hook script as the given agent would, the event JSON on stdin. */
async function run(script: string, agent: string, input: unknown) {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
  delete env.CTXHUB_TOKEN;
  const proc = Bun.spawn([process.execPath, script, "--agent", agent], {
    env: env as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: new TextEncoder().encode(JSON.stringify(input)),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code };
}
const stopHook = (input: unknown, agent = "claude-code") => run(STOP, agent, input);

const journalPath = (id: string) => join(h.workdir, "sessions", `${id}.json`);
/** The journal's records after the appended ones are merged in, as the next locked update (or a flush) would. */
const recordsOf = (id = "sess-a"): any[] => {
  updateJournal({ workdir: h.workdir } as any, id, () => {});
  return JSON.parse(readFileSync(journalPath(id), "utf8")).records ?? [];
};

// Claude Code shapes (docs/hook-contract.md)
const tool = (cwd: string, tool_name: string, tool_input: unknown, tool_response: unknown = {}, hook_event_name = "PostToolUse", extra = {}) =>
  ({ session_id: "sess-a", cwd, hook_event_name, tool_name, tool_input, tool_response, ...extra });
const patchOf = (newStart: number, lines: string[]) => [{ oldStart: newStart, oldLines: 3, newStart, newLines: lines.length, lines }];

describe("session log records", () => {
  test("a user prompt becomes a human record", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.prompt(root, "Sửa lỗi in đơn thuốc"));
    expect(recordsOf()).toEqual([{ kind: "user", label: "human", text: "Sửa lỗi in đơn thuốc", at: expect.any(String) }]);
  });

  test("a Bash call becomes a command record with its exit code", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Bash", { command: "bun test" }, { stdout: "ok", stderr: "", interrupted: false }));
    await h.runHook(tool(root, "Bash", { command: "bun run build" }, undefined, "PostToolUseFailure", { error: "Exit code 2\nboom" }));
    expect(recordsOf()).toEqual([
      { kind: "command", label: "tool", text: "bun test", exit_code: 0, at: expect.any(String) },
      { kind: "command", label: "tool", text: "bun run build\nboom", exit_code: 2, at: expect.any(String) },
    ]);
  });

  test("an Edit becomes an edit record with file and line range and no content", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const response = { filePath: join(root, "src", "b.cs"), structuredPatch: patchOf(10, [" keep", "+SECRET-NEW-1", "+SECRET-NEW-2", " keep"]) };
    await h.runHook(tool(root, "Edit", { file_path: join(root, "src", "b.cs"), old_string: "SECRET-OLD", new_string: "SECRET-NEW-1" }, response));
    expect(recordsOf()).toEqual([{ kind: "edit", label: "tool", file: "src/b.cs", line: 11, end_line: 12, at: expect.any(String) }]);
    const raw = readFileSync(journalPath("sess-a"), "utf8");
    expect(raw).not.toContain("SECRET-NEW");
    expect(raw).not.toContain("SECRET-OLD");
  });

  test("the last paragraph of the final answer becomes a conclusion record at Stop", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const transcript = join(h.tmp("tr"), "t.jsonl");
    const line = (o: unknown) => JSON.stringify(o);
    writeFileSync(transcript, [
      line({ type: "user", message: { role: "user", content: "làm đi" } }),
      line({ type: "assistant", message: { role: "assistant", content: [{ type: "text", text: "Đoạn đầu.\n\nĐã sửa xong, test xanh." }] } }),
    ].join("\n") + "\n");
    const r = await stopHook({ session_id: "sess-a", cwd: root, hook_event_name: "Stop", stop_hook_active: true, transcript_path: transcript });
    expect(r.code).toBe(0);
    expect(recordsOf()).toEqual([{ kind: "conclusion", label: "agent", text: "Đã sửa xong, test xanh.", at: expect.any(String) }]);
  });

  test("a compaction summary becomes a compaction record", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PreCompact", trigger: "auto", compact_summary: "Đang sửa in đơn thuốc, còn test" });
    expect(recordsOf()).toEqual([{ kind: "compaction", label: "agent", text: "Đang sửa in đơn thuốc, còn test", at: expect.any(String) }]);
  });

  test("text over 2000 characters is cut and marked", async () => {
    const rec = toRecord("user", { text: "x".repeat(MAX_RECORD_CHARS + 500) })!;
    expect(rec.text).toBe("x".repeat(MAX_RECORD_CHARS) + CUT_MARKER);
    expect(CUT_MARKER).toBe("…[cắt]");
    expect(toRecord("user", { text: "x".repeat(MAX_RECORD_CHARS) })!.text).toBe("x".repeat(MAX_RECORD_CHARS));
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.prompt(root, "y".repeat(5000)));
    expect(recordsOf()[0].text).toBe("y".repeat(MAX_RECORD_CHARS) + CUT_MARKER);
  });

  test("reading .env or a key file records nothing", async () => {
    for (const file of [".env", ".env.local", "tls/server.pem", "k/app.key", "c.pfx", "~/.ssh/id_rsa", "id_rsa.pub"]) {
      expect(toRecord("edit", { file })).toBeNull();
      expect(toRecord("command", { text: `cat ${file}`, exit_code: 0 })).toBeNull();
    }
    for (const text of ["echo `cat key.pem`", "cat config/{.env,a}", "cat .env\\ ", "cat ~/.ssh/id_ed25519", "cat ~/.ssh/id_ecdsa.pub"]) {
      expect(toRecord("command", { text, exit_code: 0 })).toBeNull();
    }
    expect(toRecord("command", { text: "bun test", exit_code: 0 })).not.toBeNull();
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Read", { file_path: join(root, ".env") }));
    await h.runHook(tool(root, "Bash", { command: "cat .env && echo done" }, { stdout: "" }));
    await h.runHook(tool(root, "Bash", { command: "openssl x509 -in './certs/site.pem'" }, { stdout: "" }));
    await h.runHook(tool(root, "Edit", { file_path: join(root, "deploy.key") }, { structuredPatch: patchOf(1, ["+a"]) }));
    expect(recordsOf()).toEqual([]);
  });

  test("an unenrolled folder records nothing", async () => {
    const root = h.makeRepo("git@example.com:org/not-enrolled.git");
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.prompt(root, "xin chào"));
    await h.runHook(tool(root, "Bash", { command: "ls" }, { stdout: "" }));
    await h.runHook(tool(root, "Edit", { file_path: join(root, "a.txt") }, { structuredPatch: patchOf(1, ["+a"]) }));
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PreCompact", trigger: "auto", compact_summary: "tóm tắt" });
    await stopHook({ session_id: "sess-a", cwd: root, hook_event_name: "Stop", stop_hook_active: true, last_assistant_message: "xong" });
    expect(existsSync(join(h.workdir, "sessions"))).toBe(false);
  });

  test("Codex and Antigravity payloads produce the same records where they carry the fields", async () => {
    const root = h.makeRepo();
    const file = join(root, "src", "b.cs");
    const PROMPT = "Sửa lỗi in đơn thuốc";
    const claudeBase = { session_id: "s-claude", cwd: root };
    const codexBase = { session_id: "s-codex", transcript_path: null, cwd: root, model: "gpt-6.1-sol", permission_mode: "bypassPermissions", turn_id: "t1" };
    const agyBase = { conversationId: "s-agy", cwd: root, workspacePaths: [root], lastUserInput: PROMPT, transcriptPath: "/nonexistent/t.jsonl", modelName: "m" };
    const agyTool = (name: string, args: unknown) => ({ ...agyBase, hookEventName: "PostToolUse", stepIdx: 1, toolCall: { id: "t", name, args }, error: "" });
    const patch = `*** Begin Patch\n*** Update File: ${file}\n@@\n-a\n+b\n*** End Patch\n`;

    await run(HOOK, "claude-code", { ...claudeBase, hook_event_name: "SessionStart", source: "startup" });
    await run(HOOK, "claude-code", { ...claudeBase, hook_event_name: "UserPromptSubmit", prompt: PROMPT });
    await run(HOOK, "claude-code", { ...claudeBase, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: file }, tool_response: {} });
    await run(HOOK, "claude-code", { ...claudeBase, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "bun test" }, tool_response: { stdout: "" } });
    await stopHook({ ...claudeBase, hook_event_name: "Stop", stop_hook_active: true, last_assistant_message: "Một.\n\nXong rồi." });

    await run(HOOK, "codex", { ...codexBase, hook_event_name: "SessionStart", source: "startup" });
    await run(HOOK, "codex", { ...codexBase, hook_event_name: "UserPromptSubmit", prompt: PROMPT });
    await run(HOOK, "codex", { ...codexBase, hook_event_name: "PostToolUse", tool_name: "apply_patch", tool_input: { command: patch }, tool_use_id: "c", tool_response: "Exit code: 0" });
    await run(HOOK, "codex", { ...codexBase, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "bun test" }, tool_use_id: "c", tool_response: "Exit code: 0\nWall time: 1s\nOutput:\nok" });
    await stopHook({ ...codexBase, hook_event_name: "Stop", stop_hook_active: true, last_assistant_message: "Một.\n\nXong rồi." }, "codex");

    await run(HOOK, "antigravity", { ...agyBase, hookEventName: "SessionStart" });
    await run(HOOK, "antigravity", { ...agyBase, hookEventName: "PreInvocation", invocationNum: 0, initialNumSteps: 1 });
    await run(HOOK, "antigravity", agyTool("edit_file", { Path: file, Target: "a", Replacement: "b" }));
    await run(HOOK, "antigravity", agyTool("run_command", { CommandLine: "bun test" }));
    await stopHook({ ...agyBase, hookEventName: "Stop", executionNum: 0, continuationActive: false, terminationReason: "NO_TOOL_CALL", fullyIdle: true, error: "" }, "antigravity");

    const shape = (id: string) => recordsOf(id).map(({ at: _at, exit_code: _x, ...rest }) => rest);
    const claude = shape("s-claude");
    expect(claude).toEqual([
      { kind: "user", label: "human", text: PROMPT },
      { kind: "edit", label: "tool", file: "src/b.cs" },
      { kind: "command", label: "tool", text: "bun test" },
      { kind: "conclusion", label: "agent", text: "Xong rồi." },
    ]);
    expect(shape("s-codex")).toEqual(claude);
    // no answer in Antigravity's Stop, so no conclusion; everything else it carries is the same
    expect(shape("s-agy")).toEqual(claude.slice(0, 3));
    expect(recordsOf("s-codex").find((r) => r.kind === "command").exit_code).toBe(0);
    expect(recordsOf("s-agy").find((r) => r.kind === "command").exit_code).toBeUndefined();
  });

  test("concurrent hooks each keep their record", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const N = 12;
    const code = `import { appendRecords, toRecord } from "${join(ROOT, "plugin/core/session-log.ts")}";
      const i = process.argv[1];
      for (let k = 0; k < 3; k++) appendRecords({ workdir: process.env.W } as any, "sess-a", [toRecord("user", { text: "r" + i + "-" + k })!]);`;
    const procs = Array.from({ length: N }, (_, i) =>
      Bun.spawn([process.execPath, "-e", code, String(i)], { env: { ...process.env, W: h.workdir }, stdout: "pipe", stderr: "pipe" }));
    await Promise.all(procs.map((p) => p.exited));
    const texts = recordsOf().map((r) => r.text);
    expect(new Set(texts).size).toBe(N * 3);
    expect(recordsOf()).toHaveLength(N * 3); // merged once, not again
    expect(readdirSync(join(h.workdir, "sessions")).filter((n) => n.includes(".rec."))).toEqual([]);
    const j = JSON.parse(readFileSync(journalPath("sess-a"), "utf8"));
    expect(j.next_seq).toBe(N * 3);
  });

  test("the record caps hold: newest 300, about 256 KB of text, oldest dropped first", () => {
    const j = { records: [] } as unknown as Journal;
    pushRecords(j, Array.from({ length: MAX_RECORDS_PER_JOURNAL + 100 }, (_, i) => toRecord("user", { text: `n${i}` })!));
    expect(j.records!.length).toBe(MAX_RECORDS_PER_JOURNAL);
    expect(j.records![0]!.text).toBe("n100");
    expect(j.records!.at(-1)!.text).toBe(`n${MAX_RECORDS_PER_JOURNAL + 99}`);

    const big = { records: [] } as unknown as Journal;
    pushRecords(big, Array.from({ length: 250 }, (_, i) => toRecord("user", { text: String(i).padEnd(MAX_RECORD_CHARS, "x") })!));
    const bytes = big.records!.reduce((n, r) => n + Buffer.byteLength(r.text!), 0);
    expect(bytes).toBeLessThanOrEqual(MAX_RECORD_BYTES);
    expect(big.records!.length).toBeLessThan(250);
    expect(big.records!.at(-1)!.text!.startsWith("249")).toBe(true);
  });

  test("a folder that cannot be written returns at once, without spinning", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const dir = join(h.workdir, "sessions");
    const before = readFileSync(journalPath("sess-a"), "utf8");
    chmodSync(dir, 0o555);
    try {
      const started = performance.now();
      const out = updateJournal({ workdir: h.workdir } as any, "sess-a", (j) => pushRecords(j, [toRecord("user", { text: "never" })!]));
      expect(performance.now() - started).toBeLessThan(300);
      expect(out).toBeNull();
    } finally {
      chmodSync(dir, 0o755);
    }
    expect(readFileSync(journalPath("sess-a"), "utf8")).toBe(before);
  });

  test("a stale lock is taken over and only the owner's token releases", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const lock = journalPath("sess-a") + ".lock";
    writeFileSync(lock, "dead-owner");
    const old = new Date(Date.now() - 10_000);
    utimesSync(lock, old, old);
    const out = updateJournal({ workdir: h.workdir } as any, "sess-a", (j) => pushRecords(j, [toRecord("user", { text: "after stale" })!]));
    expect(out).not.toBeNull();
    expect(recordsOf().map((r) => r.text)).toEqual(["after stale"]);
    expect(existsSync(lock)).toBe(false);
    // a fresh lock of someone else makes the write give up within the wait, and is left alone
    writeFileSync(lock, "someone-else");
    const t = performance.now();
    expect(updateJournal({ workdir: h.workdir } as any, "sess-a", () => {})).toBeNull();
    expect(performance.now() - t).toBeLessThan(600);
    expect(readFileSync(lock, "utf8")).toBe("someone-else");
  });
});

describe("sending the session log", () => {
  // in-process flushes read the config like a hook does: point them at the harness hub, never at the real one
  const savedConfigDir = process.env.CTXHUB_CONFIG_DIR;
  beforeEach(() => { process.env.CTXHUB_CONFIG_DIR = h.configDir; delete process.env.CTXHUB_TOKEN; });
  afterEach(() => { if (savedConfigDir === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = savedConfigDir; });
  const queuePath = () => join(h.workdir, "session-outbox.jsonl");
  const queued = (): any[] => (existsSync(queuePath()) ? readFileSync(queuePath(), "utf8").split("\n").filter((l) => l !== "").map((l) => JSON.parse(l)) : []);

  test("the plugin queues records while the hub is down and sends them once when it is back", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    h.writeConfig("http://127.0.0.1:1"); // nothing listens here
    await h.runHook(h.prompt(root, "Sửa lỗi in đơn thuốc"));
    await h.runHook(h.prompt(root, "Thêm cột ngày kê"));
    expect(queued().map((q) => [q.seq, q.rec.text])).toEqual([[1, "Sửa lỗi in đơn thuốc"], [2, "Thêm cột ngày kê"]]);
    await h.runHook(h.sessionStart(root)); // flush attempt, hub still down
    expect(queued()).toHaveLength(2);

    h.writeConfig(); // the hub is back
    await h.runHook(h.sessionStart(root));
    expect(queued()).toHaveLength(0);
    const view = await h.call<any>("GET", "/api/session/1");
    expect(view.agent).toBe("claude-code");
    expect(view.agent_session).toBe("sess-a");
    expect(view.records.map((r: any) => [r.seq, r.text])).toEqual([[1, "Sửa lỗi in đơn thuốc"], [2, "Thêm cột ngày kê"]]);
    await h.runHook(h.sessionStart(root)); // nothing left to send, nothing stored twice
    expect((await h.call<any>("GET", "/api/session/1")).records).toHaveLength(2);
  });

  test("seq keeps increasing across hook processes", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    h.writeConfig("http://127.0.0.1:1");
    for (const text of ["one", "two", "three"]) await h.runHook(h.prompt(root, text));
    expect(queued().map((q) => q.seq)).toEqual([1, 2, 3]);
  });

  test("a hub that refuses the batch for good does not keep it forever, one that is only busy does", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    h.writeConfig("http://127.0.0.1:1");
    await h.runHook(h.prompt(root, "hello"));
    const ctx = { workdir: h.workdir } as any;
    for (const [status, kept] of [[500, 1], [403, 1], [422, 0]] as const) {
      const fake = Bun.serve({ port: 0, fetch: () => new Response("{}", { status }) });
      try {
        h.writeConfig(`http://127.0.0.1:${fake.port}`);
        await flushRecords(ctx);
        expect(queued()).toHaveLength(kept);
      } finally { fake.stop(true); }
    }
  });

  test("a journal that is lost and started again still gets its new records stored", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.prompt(root, "before the reset"));
    await h.runHook(h.sessionStart(root)); // flush
    expect((await h.call<any>("GET", "/api/session/1")).records.map((r: any) => r.text)).toEqual(["before the reset"]);
    rmSync(journalPath("sess-a")); // the journal is gone: seq starts at 1 again
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.prompt(root, "after the reset"));
    expect(queued().map((q) => q.seq)).toEqual([1]);
    await h.runHook(h.sessionStart(root)); // flush
    const view = await h.call<any>("GET", "/api/session/1");
    expect(view.records.map((r: any) => [r.seq, r.text])).toEqual([[1, "before the reset"], [1, "after the reset"]]);
    expect(new Set(view.records.map((r: any) => r.epoch)).size).toBe(2);
    expect(queued()).toHaveLength(0);
  });

  test("a batch the hub cannot accept is dropped with one counts-only line in the log", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    h.writeConfig("http://127.0.0.1:1");
    await h.runHook(h.prompt(root, "SECRET-LOOKING words that must stay out of the log"));
    const fake = Bun.serve({ port: 0, fetch: () => new Response("{}", { status: 413 }) });
    try {
      h.writeConfig(`http://127.0.0.1:${fake.port}`);
      await flushRecords({ workdir: h.workdir } as any);
    } finally { fake.stop(true); }
    expect(queued()).toHaveLength(0);
    const log = readFileSync(join(h.workdir, "ctxhub.log"), "utf8");
    expect(log).toMatch(/session log: batch of 1 records dropped, hub answered 413/);
    expect(log).not.toContain("SECRET-LOOKING");
  });

  test("a flush sends at most 200 records per request", async () => {
    const sizes: number[] = [];
    const fake = Bun.serve({ port: 0, fetch: async (req) => { const b = await req.json() as any; sizes.push(b.records.length); return Response.json({ stored: b.records.length, duplicates: 0 }); } });
    try {
      h.writeConfig(`http://127.0.0.1:${fake.port}`);
      mkdirSync(h.workdir, { recursive: true });
      const rec = { kind: "user", label: "human", text: "x", at: new Date().toISOString() };
      const lines = Array.from({ length: 450 }, (_, i) => JSON.stringify({ session: "s", seq: i + 1, agent: "claude-code", project: "medviet", repo: "his", branch: "main", head: "h", rec }));
      writeFileSync(queuePath(), lines.join("\n") + "\n");
      expect(await flushRecords({ workdir: h.workdir } as any)).toBe(450);
      expect(sizes).toEqual([BATCH_RECORDS, BATCH_RECORDS, 50]);
      expect(queued()).toHaveLength(0);
    } finally { fake.stop(true); }
  });

  test("the queue never grows past 1 MiB", () => {
    const ctx = { workdir: h.workdir, branch: "main", head: "h", cfg: { project: "medviet", repo: "his" } } as any;
    const j = { session_id: "big" } as any;
    const text = "y".repeat(1900);
    for (let i = 0; i < 1500; i++) pushRecords(j, [toRecord("user", { text: `${i} ${text}` })!], ctx);
    expect(Bun.file(queuePath()).size).toBeLessThanOrEqual(MAX_QUEUE_BYTES);
    const rows = queued();
    expect(rows[rows.length - 1].seq).toBe(1500); // the newest is kept
    expect(rows[0].seq).toBeGreaterThan(1); // the oldest went first
    expect(rows.map((r) => r.seq)).toEqual(Array.from({ length: rows.length }, (_, i) => rows[0].seq + i));
  });

  test("a trim of the queue leaves counts-only lines in the log", () => {
    const ctx = { workdir: h.workdir, branch: "main", head: "h", cfg: { project: "medviet", repo: "his" } } as any;
    const j = { session_id: "big" } as any;
    const text = "TRIM-SECRET ".repeat(150);
    for (let i = 0; i < 1500; i++) pushRecords(j, [toRecord("user", { text: `${i} ${text}` })!], ctx);
    const log = readFileSync(join(h.workdir, "ctxhub.log"), "utf8");
    expect(log).toMatch(/session log: outbox over its size limit, \d+ oldest records dropped, \d+ kept/);
    expect(log).not.toContain("TRIM-SECRET");
  });
});

describe("shell, search and compaction events", () => {
  test("a PostToolUseFailure Bash payload yields a command record with its non-zero exit code", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Bash", { command: "bun test" }, undefined, "PostToolUseFailure", { error: "Exit code 127\ncommand not found" }));
    await h.runHook(tool(root, "Bash", { command: "make" }, undefined, "PostToolUseFailure", { error: "Command failed", is_interrupt: false }));
    expect(recordsOf()).toEqual([
      { kind: "command", label: "tool", text: "bun test\ncommand not found", exit_code: 127, at: expect.any(String) },
      { kind: "command", label: "tool", text: "make", exit_code: 1, at: expect.any(String) },
    ]);
  });

  test("a Bash PostToolUse produces no file hint, no read touch and no output", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    for (const [name, input] of [["Bash", { command: "cat a.cs", file_path: join(root, "a.cs") }], ["Grep", { pattern: "x", path: root }], ["Glob", { pattern: "**/*.cs" }]] as const) {
      const run = await h.runHook(tool(root, name, input));
      expect(run.stdout).toBe("");
    }
    const j = JSON.parse(readFileSync(journalPath("sess-a"), "utf8"));
    expect(j.file_hinted).toEqual([]);
    expect(j.edited).toEqual([]);
    expect(recordsOf().map((r) => r.kind)).toEqual(["command"]);
  });

  test("PreCompact yields a compaction record", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PreCompact", trigger: "manual", custom_instructions: "giữ lại việc in đơn" });
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PreCompact", trigger: "auto" });
    expect(recordsOf()).toEqual([
      { kind: "compaction", label: "agent", text: "giữ lại việc in đơn", at: expect.any(String) },
      { kind: "compaction", label: "agent", text: "compaction: auto", at: expect.any(String) },
    ]);
  });
});

describe("shell events stay cheap and truthful", () => {
  test("a Bash PostToolUse with the hub down and a stale cache returns fast and makes no network request", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const hits: string[] = [];
    const fake = Bun.serve({ port: 0, fetch: async (req) => { hits.push(new URL(req.url).pathname); await Bun.sleep(3000); return new Response("{}", { status: 503 }); } });
    try {
      h.writeConfig(`http://127.0.0.1:${fake.port}`);
      const cacheFile = join(h.workdir, "repo.json");
      const cache = JSON.parse(readFileSync(cacheFile, "utf8"));
      writeFileSync(cacheFile, JSON.stringify({ ...cache, fetched_at: "2020-01-01T00:00:00.000Z" })); // far past the freshness limit
      const run = await h.runHook(tool(root, "Bash", { command: "bun test" }));
      expect(run.code).toBe(0);
      expect(run.ms).toBeLessThan(1000); // the old path waited out a 2 s hub call
      expect(hits).toEqual([]);
      for (const ev of [tool(root, "Bash", { command: "make" }, undefined, "PostToolUseFailure", { error: "Exit code 2" }),
        { session_id: "sess-a", cwd: root, hook_event_name: "PreCompact", trigger: "auto" }]) await h.runHook(ev);
      expect(hits).toEqual([]);
      expect(recordsOf().map((r) => r.kind)).toEqual(["command", "command", "compaction"]);
    } finally { fake.stop(true); }
  });

  test("a session with no journal gets no records file and no git work from a Bash event", async () => {
    const root = h.makeRepo();
    await h.runHook(tool(root, "Bash", { command: "ls" }));
    expect(existsSync(join(h.workdir, "sessions"))).toBe(false);
  });

  test("an interrupted PostToolUseFailure Bash records the command without an exit code", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(tool(root, "Bash", { command: "sleep 99" }, undefined, "PostToolUseFailure", { error: "Command interrupted", is_interrupt: true }));
    expect(recordsOf()).toEqual([{ kind: "command", label: "tool", text: "sleep 99", at: expect.any(String) }]);
  });

  test("a Codex Bash PostToolUse carrying a heredoc patch records the command once and no second edit", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root), {}, undefined, "codex");
    const command = "apply_patch <<'EOF'\n*** Begin Patch\n*** Update File: a.txt\n@@\n-init\n+x\n*** End Patch\nEOF";
    const base = { session_id: "sess-a", cwd: root, tool_name: "Bash", tool_input: { command } };
    await h.runHook({ ...base, hook_event_name: "PreToolUse" }, {}, undefined, "codex");
    const before = JSON.parse(readFileSync(journalPath("sess-a"), "utf8"));
    const edits = () => recordsOf().filter((r) => r.kind === "edit").length;
    const editsBefore = edits();
    const run = await h.runHook({ ...base, hook_event_name: "PostToolUse", tool_response: { output: "Exit code: 0" } }, {}, undefined, "codex");
    expect(run.stdout).toBe("");
    expect(edits()).toBe(editsBefore);
    expect(JSON.parse(readFileSync(journalPath("sess-a"), "utf8")).edited).toEqual(before.edited);
    expect(recordsOf().filter((r) => r.kind === "command").map((r) => r.text)).toEqual([command]);
  });
});

describe("merging appended records never drops one", () => {
  const ctxOf = () => ({ workdir: h.workdir } as any);
  const sessionsFiles = () => readdirSync(join(h.workdir, "sessions"));
  const rec = (text: string) => JSON.stringify({ kind: "user", label: "human", text, at: new Date().toISOString() }) + "\n";

  test("a leftover .merging file from a crashed merge is merged by the next update and by a flush", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    await h.runHook(h.sessionStart(root, "sess-b"));
    writeFileSync(join(h.workdir, "sessions", "sess-a.records.jsonl.0000000000001-1-aaa.merging"), rec("left a"));
    writeFileSync(join(h.workdir, "sessions", "sess-b.records.jsonl.0000000000001-1-bbb.merging"), rec("left b")); // no main file at all
    expect(recordsOf("sess-a").map((r) => r.text)).toEqual(["left a"]);
    await h.runHook(h.sessionStart(root)); // the flush finds sess-b by its leftover alone
    expect(JSON.parse(readFileSync(journalPath("sess-b"), "utf8")).records.map((r: any) => r.text)).toEqual(["left b"]);
    expect(sessionsFiles().filter((n) => n.endsWith(".merging"))).toEqual([]);
  });

  test.skipIf(process.platform !== "darwin")("a save that fails leaves the files; the next merge stores the records once, with no seq reused", async () => {
    // needs chflags to make the journal unwritable
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const journal = journalPath("sess-a");
    const pendingFiles = () => sessionsFiles().filter((n) => n.includes(".rec.") && n.endsWith(".jsonl"));
    const user = (text: string) => [toRecord("user", { text })!];
    appendRecords(ctxOf(), "sess-a", user("one"));
    appendRecords(ctxOf(), "sess-a", user("two"));
    expect(Bun.spawnSync(["chflags", "uchg", journal]).exitCode).toBe(0);
    try {
      updateJournal(ctxOf(), "sess-a", () => {});
      expect(pendingFiles()).toHaveLength(2); // kept for the next merge
    } finally { Bun.spawnSync(["chflags", "nouchg", journal]); }
    expect(JSON.parse(readFileSync(journal, "utf8")).records ?? []).toEqual([]);
    appendRecords(ctxOf(), "sess-a", user("three"));
    expect(recordsOf().map((r) => r.text)).toEqual(["one", "two", "three"]);
    expect(JSON.parse(readFileSync(journal, "utf8")).next_seq).toBe(3);
    expect(pendingFiles()).toEqual([]);
  });

  test("a .tmp batch still being written is left alone, an abandoned one is deleted, files seen later wait", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    const dir = join(h.workdir, "sessions");
    const fresh = join(dir, "sess-a.rec.0000000000001-1-000000-aaaaa.tmp");
    const old = join(dir, "sess-a.rec.0000000000002-1-000000-bbbbb.tmp");
    writeFileSync(fresh, rec("half"));
    writeFileSync(old, rec("lost"));
    utimesSync(old, new Date(Date.now() - 120_000), new Date(Date.now() - 120_000));
    expect(recordsOf()).toEqual([]);
    expect(existsSync(fresh)).toBe(true);
    expect(existsSync(old)).toBe(false);
  });

  test("writers appending while merges run lose nothing (3 runs)", async () => {
    const root = h.makeRepo();
    const code = `import { appendRecords, toRecord } from "${join(ROOT, "plugin/core/session-log.ts")}";
      const [id, w] = [process.argv[1], process.argv[2]];
      for (let k = 0; k < 400; k++) appendRecords({ workdir: process.env.W } as any, id, [toRecord("user", { text: w + "-" + k })!]);`;
    for (let run = 0; run < 3; run++) {
      const id = `stress-${run}`;
      await h.runHook(h.sessionStart(root, id));
      const writers = Array.from({ length: 4 }, (_, w) =>
        Bun.spawn([process.execPath, "-e", code, id, String(w)], { env: { ...process.env, W: h.workdir }, stdout: "pipe", stderr: "pipe" }));
      let alive = true;
      void Promise.all(writers.map((p) => p.exited)).then(() => { alive = false; });
      while (alive) { updateJournal(ctxOf(), id, () => {}); await Bun.sleep(1); }
      updateJournal(ctxOf(), id, () => {});
      expect(JSON.parse(readFileSync(journalPath(id), "utf8")).next_seq).toBe(1600);
      expect(sessionsFiles().filter((n) => n.startsWith(id) && n !== `${id}.json`)).toEqual([]);
    }
  }, 20000);

  const fillPending = (id: string, n: number) => {
    const dir = join(h.workdir, "sessions");
    for (let i = 0; i < n; i++) writeFileSync(join(dir, `${id}.rec.${String(i + 1).padStart(13, "0")}-1-${String(i).padStart(6, "0")}-zzzzz-s10.jsonl`), rec("p" + i));
  };
  const pendingOf = (id: string) => sessionsFiles().filter((n) => n.startsWith(`${id}.rec.`) && n.endsWith(".jsonl"));

  test("at the pending file cap an append adds no file, and the next merge reports records_dropped", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    expect(MAX_PENDING_FILES).toBe(500);
    fillPending("sess-a", 500);
    appendRecords(ctxOf(), "sess-a", [toRecord("user", { text: "over" })!]);
    expect(pendingOf("sess-a")).toHaveLength(500);
    const j = updateJournal(ctxOf(), "sess-a", () => {})!;
    expect(j.records_dropped).toBeGreaterThanOrEqual(1);
    expect(JSON.parse(readFileSync(journalPath("sess-a"), "utf8")).records_dropped).toBeGreaterThanOrEqual(1);
    expect(pendingOf("sess-a")).toEqual([]);
    expect(sessionsFiles().filter((n) => n.includes(".dropped"))).toEqual([]);
  });

  test("an append with 499 pending files stays cheap (< 50 ms)", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    fillPending("sess-a", 499);
    const t0 = performance.now();
    appendRecords(ctxOf(), "sess-a", [toRecord("user", { text: "last" })!]);
    const ms = performance.now() - t0;
    expect(pendingOf("sess-a")).toHaveLength(500);
    expect(ms).toBeLessThan(50);
  });
});
