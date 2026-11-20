import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { bigLogFacts } from "../bench/fixtures";
import { loadQuestions, runBench, type Spawn } from "../bench/run";

let dir: string;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "bench-run-"));
  mkdirSync(join(dir, "plugin", ".claude-plugin"), { recursive: true });
  writeFileSync(join(dir, "plugin", ".claude-plugin", "plugin.json"), JSON.stringify({ name: "hub-plug" }));
  writeFileSync(join(dir, "plugin", ".mcp.json"), JSON.stringify({ mcpServers: { "context-hub": { command: "x" } } }));
});
afterEach(() => { rmSync(dir, { recursive: true, force: true }); });

const claudeStream = (answer: string) => [
  JSON.stringify({ type: "assistant", message: { content: [{ type: "tool_use", id: "t1", name: "Grep", input: {} }] } }),
  JSON.stringify({ type: "result", is_error: false, result: answer, num_turns: 2, duration_ms: 1000, total_cost_usd: 0.01, usage: { input_tokens: 10, output_tokens: 5 } }),
].join("\n");
const codexStream = (answer: string) => [
  JSON.stringify({ type: "item.completed", item: { type: "agent_message", text: answer } }),
  JSON.stringify({ type: "turn.completed", usage: { input_tokens: 10, cached_input_tokens: 0, output_tokens: 5 } }),
].join("\n");

function writeQuestions(): string {
  const file = join(dir, "questions.json");
  writeFileSync(file, JSON.stringify([
    { key: "q1", text: "first?", expected: ["alpha"] },
    { key: "q2", text: "second?" },
  ]));
  return file;
}

function fakeSpawn(calls: { cmd: string[]; env: Record<string, string>; cwd: string }[] = []): Spawn {
  return async (cmd, env, cwd) => {
    calls.push({ cmd, env, cwd });
    return { stdout: cmd[0] === "claude" ? claudeStream("answer alpha") : codexStream("answer alpha"), code: 0, seconds: 7 };
  };
}

const base = () => ({ questionsFile: writeQuestions(), outDir: join(dir, "out"), cwd: dir, hubPlugin: join(dir, "plugin"), userCodexHome: join(dir, "codex-user") });

describe("bench runner", () => {
  test("reads questions from a file outside the repository", () => {
    const questions = loadQuestions(writeQuestions());
    expect(questions).toEqual([{ key: "q1", text: "first?", expected: ["alpha"] }, { key: "q2", text: "second?", expected: undefined }]);
    expect(join(dir, "questions.json").startsWith(tmpdir())).toBe(true);
  });

  test("runs every question the asked number of times for each agent and configuration", async () => {
    const calls: { cmd: string[]; env: Record<string, string>; cwd: string }[] = [];
    await runBench({ ...base(), runs: 2, warmup: 0, agents: ["claude", "codex"], configs: ["none", "hub"], spawn: fakeSpawn(calls) });
    expect(calls.length).toBe(2 * 2 * 2 * 2);
    expect(calls.filter((c) => c.cmd[0] === "claude" && c.cmd.includes("first?")).length).toBe(4);
    expect(calls.every((c) => c.cwd === dir)).toBe(true);
    const codexHomes = new Set(calls.filter((c) => c.cmd[0] === "codex").map((c) => c.env.CODEX_HOME));
    expect(codexHomes.size).toBe(2);
  });

  test("writes the raw output of each run under the output directory", async () => {
    await runBench({ ...base(), runs: 2, warmup: 0, agents: ["claude"], configs: ["none"], spawn: fakeSpawn() });
    const files = readdirSync(join(dir, "out", "raw")).sort();
    expect(files).toEqual([
      "claude-none-q1-run1.txt", "claude-none-q1-run2.txt", "claude-none-q2-run1.txt", "claude-none-q2-run2.txt",
    ]);
    expect(readFileSync(join(dir, "out", "raw", files[0]!), "utf8")).toContain("answer alpha");
    expect(existsSync(join(dir, "out", "setup", "claude-settings.json"))).toBe(true);
  });

  test("the default number of runs is 5 and the default warm-up is 1", async () => {
    const calls: unknown[] = [];
    await runBench({ ...base(), agents: ["claude"], configs: ["none"], spawn: async (...args) => { calls.push(args); return fakeSpawn()(...args); } });
    expect(calls.length).toBe(2 * 5 + 1);
  });

  test("the table has one row per agent, configuration and question", async () => {
    const table = await runBench({ ...base(), runs: 1, agents: ["claude", "codex"], configs: ["none", "hub"], spawn: fakeSpawn() });
    const rows = table.split("\n").slice(2).filter((r) => r.startsWith("| "));
    expect(rows.length).toBe(2 * 2 * 2);
    expect(rows.filter((r) => r.startsWith("| codex | hub | q1 |")).length).toBe(1);
    expect(readFileSync(join(dir, "out", "report.md"), "utf8").trim()).toBe(table);
  });

  test("scores answers and uses the measured seconds for wall time", async () => {
    const table = await runBench({ ...base(), runs: 1, agents: ["codex"], configs: ["none"], spawn: fakeSpawn() });
    const q1 = table.split("\n").find((r) => r.includes("| q1 |"))!;
    expect(q1).toContain("| 1 (1-1) |");
    expect(q1).toContain("| 7 (7-7) |");
    expect(table.split("\n").find((r) => r.includes("| q2 |"))).toContain("chưa chấm");
  });

  test("a non-zero exit code marks the run broken", async () => {
    const table = await runBench({ ...base(), runs: 1, agents: ["codex"], configs: ["none"], spawn: async () => ({ stdout: codexStream("alpha"), code: 1, seconds: 1 }) });
    expect(table).toContain("broken 1/1");
  });

  test("the sample question file parses and every question has an answer key", () => {
    const questions = loadQuestions(new URL("../bench/sample-questions.json", import.meta.url).pathname);
    expect(questions.length).toBe(6);
    for (const q of questions) {
      expect(q.key.length).toBeGreaterThan(0);
      expect(q.expected?.length ?? 0).toBeGreaterThan(0);
    }
    expect(questions.flatMap((q) => q.expected!)).toEqual([
      "POST api/M02F00720/CUPrescription", "GET api/M02F00720/GetPrescription", "M02_Prescription", "GET api/IAMF40030/GetUsers",
      "Case287_RoundsHalfTablet", "expected 0.5 but was 0.4999", "13", "worker-4", "320", "PX-2290",
    ]);
  });
});

describe("fair measurement", () => {
  const codexOrder = (order: string[]): Spawn => async (cmd, env) => {
    const config = env.CODEX_HOME!.split("/").pop()!;
    const q = cmd.includes("first?") ? "q1" : "q2";
    order.push(`${config}-${q}`);
    return { stdout: codexStream("answer alpha"), code: 0, seconds: 1 };
  };
  const count = (order: string[]) => { const seen = new Map<string, number>(); return order.map((x) => { const n = (seen.get(x) ?? 0) + 1; seen.set(x, n); return n; }); };

  test("runs are interleaved across configurations, round by round", async () => {
    const order: string[] = [];
    await runBench({ ...base(), runs: 2, warmup: 0, agents: ["codex"], configs: ["hub", "real"], spawn: codexOrder(order) });
    expect(order).toEqual(["hub-q1", "real-q1", "hub-q2", "real-q2", "hub-q1", "real-q1", "hub-q2", "real-q2"]);
    expect(count(order).slice(0, 4)).toEqual([1, 1, 1, 1]);
  });

  test("warm-up runs come first, use the first question, are not counted and keep their raw output", async () => {
    const order: string[] = [];
    const table = await runBench({ ...base(), runs: 2, warmup: 1, agents: ["codex"], configs: ["hub", "real"], spawn: codexOrder(order) });
    expect(order.slice(0, 2)).toEqual(["hub-q1", "real-q1"]);
    expect(order.length).toBe(2 + 8);
    const rows = table.split("\n").filter((r) => r.startsWith("| codex"));
    expect(rows.length).toBe(4);
    for (const row of rows) expect(row.split(" | ")[3]).toBe("2");
    const files = readdirSync(join(dir, "out", "raw"));
    expect(files).toContain("codex-hub-warmup.txt");
    expect(files).toContain("codex-real-warmup.txt");
  });

  test("the report has a per-configuration total line", async () => {
    const table = await runBench({ ...base(), runs: 3, warmup: 0, agents: ["claude"], configs: ["none"], spawn: fakeSpawn() });
    const total = table.split("\n").find((l) => /tổng/i.test(l))!;
    expect(total).toContain("claude");
    expect(total).toContain("none");
    expect(total).toContain("$0.02 (0.02-0.02)");
  });

  test("large-output questions: the log is generated in the output dir and the web question is skipped without the flag", async () => {
    const file = join(dir, "big.json");
    writeFileSync(file, JSON.stringify([
      { key: "log", text: "find in {{BIG_LOG}}", expected: ["worker-4"] },
      { key: "web", text: "fetch {{PAGE_URL}}", expected: ["PX-2290"] },
    ]));
    const prompts: string[] = [];
    const spawn: Spawn = async (cmd) => { prompts.push(cmd.join(" ")); return { stdout: codexStream("worker-4"), code: 0, seconds: 1 }; };
    const table = await runBench({ ...base(), questionsFile: file, runs: 1, warmup: 0, agents: ["codex"], configs: ["none"], spawn });
    const log = join(dir, "out", "fixtures", "big.log");
    const text = readFileSync(log, "utf8");
    const facts = bigLogFacts();
    expect(facts).toEqual({ workers: 13, topWarnWorker: "worker-4", topWarnCount: 320 });
    expect(new Set([...text.matchAll(/worker-(\d+)/g)].map((m) => m[1])).size).toBe(facts.workers);
    expect(text.split("\n").filter((l) => l.includes(" WARN worker-4 ")).length).toBe(facts.topWarnCount);
    expect(text).not.toContain("ERROR");
    expect(prompts.length).toBe(1);
    expect(prompts[0]).toContain(log);
    expect(table).not.toContain("| web |");
  });

  test("with the web fixture on, the page is served locally and its URL is put into the question", async () => {
    const file = join(dir, "web.json");
    writeFileSync(file, JSON.stringify([{ key: "web", text: "fetch {{PAGE_URL}}", expected: ["PX-2290"] }]));
    let url = "";
    let body = "";
    const spawn: Spawn = async (cmd) => {
      url = cmd.join(" ").match(/http:\/\/127\.0\.0\.1:\d+\//)![0];
      body = await (await fetch(url)).text();
      return { stdout: codexStream("PX-2290"), code: 0, seconds: 1 };
    };
    await runBench({ ...base(), questionsFile: file, runs: 1, warmup: 0, agents: ["codex"], configs: ["none"], webFixture: true, spawn });
    expect(body).toContain("PX-2290");
    await expect(fetch(url)).rejects.toThrow();
  });
  test("the total line shows broken runs; a skipped web question and a failed warm-up are reported on stderr", async () => {
    const file = join(dir, "w.json");
    writeFileSync(file, JSON.stringify([{ key: "q1", text: "first?" }, { key: "web", text: "fetch {{PAGE_URL}}" }]));
    let n = 0;
    const spawn: Spawn = async () => ({ stdout: codexStream("a"), code: n++ === 0 ? 1 : n === 3 ? 2 : 0, seconds: 1 });
    const lines: string[] = [];
    const orig = console.error;
    console.error = (...a: unknown[]) => { lines.push(a.join(" ")); };
    let table: string;
    try { table = await runBench({ ...base(), questionsFile: file, runs: 2, warmup: 1, agents: ["codex"], configs: ["none"], spawn }); } finally { console.error = orig; }
    expect(table.split("\n").find((l) => /tổng/i.test(l))).toContain("broken 1");
    expect(lines.some((l) => l.includes("PAGE_URL") && l.includes("web"))).toBe(true);
    expect(lines.some((l) => /warm-up/i.test(l) && l.includes("codex") && l.includes("none"))).toBe(true);
  });
});
