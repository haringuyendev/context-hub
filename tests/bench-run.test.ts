import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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
    await runBench({ ...base(), runs: 2, agents: ["claude", "codex"], configs: ["none", "hub"], spawn: fakeSpawn(calls) });
    expect(calls.length).toBe(2 * 2 * 2 * 2);
    expect(calls.filter((c) => c.cmd[0] === "claude" && c.cmd.includes("first?")).length).toBe(4);
    expect(calls.every((c) => c.cwd === dir)).toBe(true);
    const codexHomes = new Set(calls.filter((c) => c.cmd[0] === "codex").map((c) => c.env.CODEX_HOME));
    expect(codexHomes.size).toBe(2);
  });

  test("writes the raw output of each run under the output directory", async () => {
    await runBench({ ...base(), runs: 2, agents: ["claude"], configs: ["none"], spawn: fakeSpawn() });
    const files = readdirSync(join(dir, "out", "raw")).sort();
    expect(files).toEqual([
      "claude-none-q1-run1.txt", "claude-none-q1-run2.txt", "claude-none-q2-run1.txt", "claude-none-q2-run2.txt",
    ]);
    expect(readFileSync(join(dir, "out", "raw", files[0]!), "utf8")).toContain("answer alpha");
    expect(existsSync(join(dir, "out", "setup", "claude-settings.json"))).toBe(true);
  });

  test("the default number of runs is 3", async () => {
    const calls: unknown[] = [];
    await runBench({ ...base(), agents: ["claude"], configs: ["none"], spawn: async (...args) => { calls.push(args); return fakeSpawn()(...args); } });
    expect(calls.length).toBe(2 * 3);
  });

  test("the table has one row per agent, configuration and question", async () => {
    const table = await runBench({ ...base(), runs: 1, agents: ["claude", "codex"], configs: ["none", "hub"], spawn: fakeSpawn() });
    const rows = table.split("\n").slice(2);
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
    expect(questions.length).toBe(3);
    for (const q of questions) {
      expect(q.key.length).toBeGreaterThan(0);
      expect(q.expected?.length ?? 0).toBeGreaterThan(0);
    }
    expect(questions.flatMap((q) => q.expected!)).toEqual([
      "POST api/M02F00720/CUPrescription", "GET api/M02F00720/GetPrescription", "M02_Prescription", "GET api/IAMF40030/GetUsers",
    ]);
  });
});
