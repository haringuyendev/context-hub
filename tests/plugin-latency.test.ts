import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { cpSync, existsSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { buildIndex } from "../engine/build";
import { openStore } from "../plugin/core/output-store";
import { contextOf, FEATURE, git, startHarness, type Harness } from "./plugin-hook-harness";

const REPOS = 35;
const NOTES = 100;
const RUNS = 30;
const P95_LIMIT_MS = 300;

let h: Harness;
let root: string;
const dirs: string[] = [];

const p95 = (values: number[]) => [...values].sort((a, b) => a - b)[Math.ceil(values.length * 0.95) - 1]!;

beforeAll(async () => {
  h = await startHarness();
  const miniHis = mkdtempSync(join(tmpdir(), "ctxhub-lat-his-"));
  dirs.push(miniHis);
  cpSync(join(import.meta.dir, "fixtures", "mini-his"), miniHis, { recursive: true });
  git(miniHis, "init", "-q", "-b", "main");
  git(miniHis, "config", "user.email", "t@example.com");
  git(miniHis, "config", "user.name", "T");
  git(miniHis, "add", "-A");
  git(miniHis, "commit", "-q", "-m", "feat(M02F00720): kê đơn");
  const { index } = await buildIndex(miniHis, {});

  // 35 repos the hub holds an index for: the same mini-his index under 35 names
  for (let i = 0; i < REPOS; i++) {
    const form = new FormData();
    form.set("kind", "code-index");
    form.set("project", "medviet");
    form.set("summary", `Tóm tắt ${i}`);
    form.set("index", new Blob([Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...index, repo: `mini-his-${i}` })))]), "index.json.gz");
    const res = await fetch(`${h.url}/api/submit`, { method: "POST", headers: { authorization: `Bearer ${h.token}` }, body: form });
    if (res.status !== 200) throw new Error(`submit ${i}: ${res.status} ${await res.text()}`);
  }
  for (let n = 1; n <= NOTES; n++) {
    await h.postNote(h.noteInput(n, {
      refs: { files: [`F${n % 10}.cs`], symbols: [], features: [FEATURE], tickets: [] },
    }));
  }

  root = h.makeRepo();
  // First session start enrols the checkout and starts the index job; wait for it so no job runs while the clock does.
  await h.runHook(h.sessionStart(root, "warmup"));
  for (let i = 0; i < 300 && !existsSync(join(h.workdir, "last-index.json")); i++) await Bun.sleep(100);
}, 120_000);

afterAll(() => {
  h.stop();
  for (const d of dirs) rmSync(d, { recursive: true, force: true });
});

describe("hook latency", () => {
  test("p95 of each hook is under 300 ms", async () => {
    const timings: Record<"session start" | "prompt" | "file", number[]> = { "session start": [], prompt: [], file: [] };
    for (let i = 0; i < RUNS; i++) {
      const session = `lat-${i}`; // a new session each time, so no hook is cut short by what an earlier run recorded
      const start = await h.runHook(h.sessionStart(root, session));
      const prompt = await h.runHook(h.prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`, session));
      const file = await h.runHook({
        session_id: session, cwd: root, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: { file_path: join(root, "F1.cs") },
      });
      for (const run of [start, prompt, file]) expect(run.code).toBe(0);
      timings["session start"].push(start.ms);
      timings.prompt.push(prompt.ms);
      timings.file.push(file.ms);
      if (i === 0) {
        // the runs measure the real thing: each hook has something to say
        expect(contextOf(start.stdout)).not.toBeNull();
        expect(contextOf(prompt.stdout)).not.toBeNull();
        expect(contextOf(file.stdout)).not.toBeNull();
      }
    }
    const figures = Object.fromEntries(Object.entries(timings).map(([k, v]) => [k, Math.round(p95(v))]));
    console.log(`hook p95 (ms) over ${RUNS} runs, ${REPOS} repos, ${NOTES} notes:`, JSON.stringify(figures));
    for (const values of Object.values(timings)) expect(p95(values)).toBeLessThan(P95_LIMIT_MS);
  }, 180_000);

  test("p95 of a shell PostToolUse (command record and current-session note) is under 300 ms", async () => {
    const session = "lat-cmd";
    await h.runHook(h.sessionStart(root, session));
    const times: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      const run = await h.runHook({
        session_id: session, cwd: root, hook_event_name: "PostToolUse", tool_name: "Bash",
        tool_input: { command: `bun test ${i}` }, tool_response: { stdout: "ok", exit_code: 0 },
      });
      expect(run.code).toBe(0);
      times.push(run.ms);
    }
    const store = openStore(join(h.configDir, "sandbox"));
    try { expect(store.currentSession(realpathSync(root))).toBe(session); } finally { store.close(); } // the runs measure the real thing
    console.log(`shell hook p95 (ms) over ${RUNS} runs:`, Math.round(p95(times)));
    expect(p95(times)).toBeLessThan(P95_LIMIT_MS);
  }, 60_000);

  test("p95 of PreToolUse and PostToolUse with the sandbox on is under 300 ms", async () => {
    const env = { CTXHUB_SANDBOX: "force" };
    const pre = { session_id: "lat-sb", cwd: root, hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "bun test" } };
    const post = {
      session_id: "lat-sb", cwd: root, hook_event_name: "PostToolUse", tool_name: "mcp__other__big",
      tool_input: {}, tool_response: { content: [{ type: "text", text: "y".repeat(20000) }] },
    };
    const pres: number[] = [];
    const posts: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      const a = await h.runHook(pre, env);
      const b = await h.runHook(post, env);
      expect(a.code).toBe(0);
      expect(b.code).toBe(0);
      if (i === 0) { // the runs measure the real thing: a deny and a pointer
        expect(JSON.parse(a.stdout).hookSpecificOutput.permissionDecision).toBe("deny");
        expect(JSON.parse(b.stdout).hookSpecificOutput.updatedMCPToolOutput).toContain("hub_find_output");
      }
      pres.push(a.ms);
      posts.push(b.ms);
    }
    console.log("sandbox hook p95 (ms):", JSON.stringify({ pre: Math.round(p95(pres)), post: Math.round(p95(posts)) }));
    expect(p95(pres)).toBeLessThan(P95_LIMIT_MS);
    expect(p95(posts)).toBeLessThan(P95_LIMIT_MS);
  }, 60_000);

  test("p95 of the file hook from a parent folder is under 300 ms", async () => {
    const parent = dirname(root);
    const session = "lat-parent";
    const touch = (rel: string) => h.runHook({
      session_id: session, cwd: parent, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: join(root, rel) },
    });
    // the first touch shows the repo's state block; the measured runs touch a repo the session already knows
    expect(contextOf((await touch("F0.cs")).stdout)).not.toBeNull();
    const times: number[] = [];
    for (let i = 0; i < RUNS; i++) {
      const run = await touch(`F${i}.cs`);
      expect(run.code).toBe(0);
      times.push(run.ms);
    }
    console.log(`file hook p95 (ms) from a parent folder over ${RUNS} runs:`, Math.round(p95(times)));
    expect(p95(times)).toBeLessThan(P95_LIMIT_MS);
  }, 180_000);

  test("p95 of the hooks is still under 300 ms with 50 knowledge items", async () => {
    for (let n = 1; n <= 50; n++) {
      const res = await fetch(`${h.url}/mcp`, {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${h.token}` },
        body: JSON.stringify({
          jsonrpc: "2.0", id: n, method: "tools/call",
          params: {
            name: "hub_submit",
            arguments: {
              kind: "knowledge", project: "medviet",
              knowledge: {
                ...(n % 5 === 0 ? {} : { repo: "his" }), key: `quy-uoc-ke-don-${n}`, kind: "convention",
                title: `Quy ước kê đơn thuốc số ${n}`, body: `Nội dung quy ước kê đơn thuốc số ${n}.\n${"Chi tiết. ".repeat(40)}`,
                refs: { files: [`F${n % 10}.cs`] },
              },
            },
          },
        }),
      });
      const body = (await res.json()) as any;
      if (body.result?.isError) throw new Error(body.result.content[0].text);
    }
    const timings: Record<"session start" | "prompt" | "file", number[]> = { "session start": [], prompt: [], file: [] };
    for (let i = 0; i < RUNS; i++) {
      const session = `lat-kn-${i}`;
      const start = await h.runHook(h.sessionStart(root, session));
      const prompt = await h.runHook(h.prompt(root, "nhắc lại quy ước kê đơn thuốc", session));
      const file = await h.runHook({
        session_id: session, cwd: root, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: { file_path: join(root, "F1.cs") },
      });
      for (const run of [start, prompt, file]) expect(run.code).toBe(0);
      timings["session start"].push(start.ms);
      timings.prompt.push(prompt.ms);
      timings.file.push(file.ms);
      if (i === 0) {
        // each hook renders knowledge items
        for (const run of [start, prompt, file]) expect(contextOf(run.stdout)).toContain("[convention] Quy ước kê đơn thuốc số");
      }
    }
    const figures = Object.fromEntries(Object.entries(timings).map(([k, v]) => [k, Math.round(p95(v))]));
    console.log(`hook p95 (ms) over ${RUNS} runs with 50 knowledge items:`, JSON.stringify(figures));
    for (const values of Object.values(timings)) expect(p95(values)).toBeLessThan(P95_LIMIT_MS);
  }, 180_000);
});
