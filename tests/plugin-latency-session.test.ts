import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { startHarness, type Harness } from "./plugin-hook-harness";

/** Slice 2 checkpoint: the session log writes beside every hook, and no hook gets slower for it. */
const RUNS = 30;
const P95_LIMIT_MS = 300;
const STOP = resolve(import.meta.dir, "..", "plugin", "hooks", "stop.ts");

let h: Harness;
let root: string;
const hung: { stop: (close?: boolean) => void }[] = [];

const p95 = (values: number[]) => [...values].sort((a, b) => a - b)[Math.ceil(values.length * 0.95) - 1]!;
const hooks = JSON.parse(readFileSync(resolve(import.meta.dir, "..", "plugin", "hooks", "hooks.json"), "utf8")).hooks as Record<string, { hooks: { timeout: number }[] }[]>;
const timeoutMs = (event: string) => hooks[event]![0]!.hooks[0]!.timeout * 1000;

/** Runs plugin/hooks/stop.ts the way hooks.json does, keeping stderr too. */
async function runStop(cwd: string, sessionId: string) {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
  delete env.CTXHUB_TOKEN;
  const started = performance.now();
  const proc = Bun.spawn([process.execPath, STOP], {
    env: env as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({
      session_id: sessionId, cwd, hook_event_name: "Stop", stop_hook_active: false,
      last_assistant_message: "Đã sửa xong.\n\nKết luận: kê đơn chạy đúng.",
    })),
  });
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  return { stdout, stderr, code, ms: performance.now() - started };
}

const tool = (cwd: string, session: string, name: string, input: Record<string, unknown>, event = "PostToolUse") =>
  ({ session_id: session, cwd, hook_event_name: event, tool_name: name, tool_input: input });

/** Every hook event the plugin registers except SessionEnd, as [label, runner]. */
const events = (cwd: string, session: string): [string, () => Promise<{ stdout: string; code: number; ms: number; stderr?: string }>][] => [
  ["session start (fresh)", () => h.runHook(h.sessionStart(cwd, session))],
  ["session start (compact)", () => h.runHook(h.sessionStart(cwd, session, "compact"))],
  ["prompt", () => h.runHook(h.prompt(cwd, "Sửa tiếp ABF12345 giúp tôi", session))],
  ["Read", () => h.runHook(tool(cwd, session, "Read", { file_path: join(cwd, "a.txt") }))],
  ["Edit", () => h.runHook(tool(cwd, session, "Edit", { file_path: join(cwd, "a.txt") }))],
  ["Bash", () => h.runHook(tool(cwd, session, "Bash", { command: "git status" }))],
  ["Grep", () => h.runHook(tool(cwd, session, "Grep", { pattern: "x" }))],
  ["Glob", () => h.runHook(tool(cwd, session, "Glob", { pattern: "*.cs" }))],
  ["Bash failure", () => h.runHook(tool(cwd, session, "Bash", { command: "false" }, "PostToolUseFailure"))],
  ["pre-compact", () => h.runHook({ session_id: session, cwd, hook_event_name: "PreCompact", trigger: "auto", custom_instructions: "giữ lại ngữ cảnh" })],
  ["stop", () => runStop(cwd, session)],
];

beforeAll(async () => {
  h = await startHarness();
  for (let n = 1; n <= 20; n++) await h.postNote(h.noteInput(n));
  root = h.makeRepo();
  // the first session start enrols the checkout and starts the index job; wait for it so no job runs while the clock does
  await h.runHook(h.sessionStart(root, "warmup"));
  for (let i = 0; i < 300 && !existsSync(join(h.workdir, "last-index.json")); i++) await Bun.sleep(100);
}, 120_000);

afterAll(() => {
  for (const s of hung) s.stop(true);
  try { chmodSync(join(h.workdir, "sessions"), 0o700); } catch { /* may not exist */ }
  h.stop();
});

describe("session recording latency", () => {
  test("p95 of every hook event with session recording on stays under 300 ms", async () => {
    const timings: Record<string, number[]> = {};
    for (let i = 0; i < RUNS; i++) {
      const session = `rec-${i}`; // the fresh start makes the journal; every later event records into it
      for (const [label, run] of events(root, session)) {
        const r = await run();
        expect(r.code).toBe(0);
        (timings[label] ??= []).push(r.ms);
      }
      if (i === 0) {
        // the runs measure recording for real: the session has its journal
        expect(existsSync(join(h.workdir, "sessions", `${session}.json`))).toBe(true);
      }
    }
    const figures = Object.fromEntries(Object.entries(timings).map(([k, v]) => [k, Math.round(p95(v))]));
    console.log(`hook p95 (ms) with session recording over ${RUNS} runs:`, JSON.stringify(figures));
    expect(Object.keys(figures).length).toBe(11);
    for (const [label, values] of Object.entries(timings)) {
      if (p95(values) >= P95_LIMIT_MS) throw new Error(`${label}: p95 ${Math.round(p95(values))} ms`);
      expect(p95(values)).toBeLessThan(P95_LIMIT_MS);
    }
  }, 300_000);

  test("a hub that never answers costs the hook no more than its timeout and the session no error", async () => {
    // a server that takes the connection and then says nothing
    const sockets: any[] = [];
    const silent = Bun.listen({ hostname: "127.0.0.1", port: 0, socket: { open(s) { sockets.push(s); }, data() {}, close() {} } });
    hung.push({ stop: () => { for (const s of sockets) s.end(); silent.stop(true); } });

    const session = "hung-1";
    for (const [label, run] of events(root, session).slice(0, 1)) { // journal first, against the live hub
      expect((await run()).code).toBe(0);
      expect(label).toBe("session start (fresh)");
    }
    h.writeConfig(`http://127.0.0.1:${silent.port}`);
    const names: Record<string, string> = { "session start (compact)": "SessionStart", prompt: "UserPromptSubmit", Read: "PostToolUse", Edit: "PostToolUse", Bash: "PostToolUse", Grep: "PostToolUse", Glob: "PostToolUse", "Bash failure": "PostToolUseFailure", "pre-compact": "PreCompact", stop: "Stop" };
    const worst: Record<string, number> = {};
    for (const [label, run] of events(root, session).slice(1)) {
      const r = await run();
      worst[label] = Math.round(r.ms);
      expect(r.code).toBe(0);
      expect(r.ms).toBeLessThan(timeoutMs(names[label]!));
      if (label === "stop") {
        expect(r.stderr ?? "").toBe("");
        expect(r.stdout).not.toMatch(/error|Error|exception/);
      } else if (label !== "session start (compact)" && label !== "prompt" && label !== "Read" && label !== "Edit") {
        expect(r.stdout.trim()).toBe(""); // recording-only events print nothing
      }
    }
    console.log("hook ms against a hub that never answers:", JSON.stringify(worst));
    h.writeConfig();
  }, 120_000);

  test("a crash inside session recording exits silently", async () => {
    const sessionsDir = join(h.workdir, "sessions");
    const damage: [string, (journal: string) => void][] = [
      ["corrupt journal", (j) => writeFileSync(j, "{not json")],
      ["journal is a directory", (j) => { rmSync(j, { force: true }); mkdirSync(j); }],
      ["records file is a directory", (j) => { mkdirSync(j.replace(/\.json$/, ".records.jsonl"), { recursive: true }); }],
      ["sessions folder unreadable", () => chmodSync(sessionsDir, 0o000)],
    ];
    let n = 0;
    for (const [label, wreck] of damage) {
      const session = `crash-${n++}`;
      expect((await h.runHook(h.sessionStart(root, session))).code).toBe(0);
      const journal = join(sessionsDir, `${session}.json`);
      expect(existsSync(journal)).toBe(true);
      wreck(journal);
      try {
        for (const [name, run] of events(root, session).slice(1)) {
          const r = await run();
          const where = `${label} / ${name}`;
          expect(`${where}: ${r.code}`).toBe(`${where}: 0`);
          if ("stderr" in r) expect(`${where}: ${r.stderr}`).toBe(`${where}: `);
          if (["Bash", "Grep", "Glob", "Bash failure", "pre-compact"].includes(name)) expect(`${where}: ${r.stdout.trim()}`).toBe(`${where}: `);
        }
      } finally {
        chmodSync(sessionsDir, 0o700);
        rmSync(journal, { recursive: true, force: true });
        for (const f of readdirSync(sessionsDir)) if (f.startsWith(session)) rmSync(join(sessionsDir, f), { recursive: true, force: true });
      }
    }
  }, 120_000);
});
