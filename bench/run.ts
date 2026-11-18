// Benchmark runner: every question x agent x configuration x run, raw output kept, one comparison table out.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { parseClaudeStream, parseCodexStream } from "./collect";
import { buildCommand, prepareClaudeSettings, prepareCodexHome, type Agent, type ConfigName } from "./configs";
import { renderTable, type ReportRow, type RunStats } from "./report";
import { scoreAnswer } from "./score";

export type Question = { key: string; text: string; expected?: string[] };
export type SpawnResult = { stdout: string; code: number; seconds: number };
export type Spawn = (cmd: string[], env: Record<string, string>, cwd: string) => Promise<SpawnResult>;

export type BenchOptions = {
  questionsFile: string;
  outDir: string;
  /** Repository the agents work in. */
  cwd: string;
  runs?: number;
  agents: Agent[];
  configs: ConfigName[];
  spawn?: Spawn;
  hubPlugin?: string;
  extraPlugins?: string[];
  userCodexHome?: string;
  hubServer?: string;
  extraServers?: string[];
  model?: string;
};

export const DEFAULT_RUNS = 3;

export function loadQuestions(path: string): Question[] {
  const data = JSON.parse(readFileSync(path, "utf8"));
  if (!Array.isArray(data)) throw new Error(`${path}: expected a JSON array of questions`);
  return data.map((q, i) => {
    if (typeof q?.key !== "string" || typeof q?.text !== "string") throw new Error(`${path}: question ${i} needs string "key" and "text"`);
    return { key: q.key, text: q.text, expected: q.expected };
  });
}

async function defaultSpawn(cmd: string[], env: Record<string, string>, cwd: string): Promise<SpawnResult> {
  const started = performance.now();
  const proc = Bun.spawn(cmd, { cwd, env: { ...process.env, ...env }, stdout: "pipe", stderr: "ignore", stdin: "ignore" });
  const stdout = await new Response(proc.stdout).text();
  const code = await proc.exited;
  return { stdout, code, seconds: (performance.now() - started) / 1000 };
}

/** Runs the whole matrix and returns the markdown table (also written to `<outDir>/report.md`). */
export async function runBench(opts: BenchOptions): Promise<string> {
  const questions = loadQuestions(opts.questionsFile);
  const runs = opts.runs ?? DEFAULT_RUNS;
  const spawn = opts.spawn ?? defaultSpawn;
  const outDir = resolve(opts.outDir);
  const rawDir = join(outDir, "raw");
  const setupDir = join(outDir, "setup");
  mkdirSync(rawDir, { recursive: true });
  mkdirSync(setupDir, { recursive: true });

  const settingsFile = join(setupDir, "claude-settings.json");
  if (opts.agents.includes("claude")) prepareClaudeSettings(settingsFile);
  const codexHomes = new Map<ConfigName, string>();
  if (opts.agents.includes("codex")) {
    for (const config of opts.configs) {
      codexHomes.set(config, prepareCodexHome(config, {
        userCodexHome: opts.userCodexHome ?? join(homedir(), ".codex"),
        hubServer: opts.hubServer ?? "context-hub",
        extraServers: opts.extraServers ?? [],
        dir: join(setupDir, "codex"),
      }));
    }
  }

  const rows: ReportRow[] = [];
  for (const agent of opts.agents) {
    for (const config of opts.configs) {
      for (const question of questions) {
        const stats: RunStats[] = [];
        const scores: (number | null)[] = [];
        for (let n = 1; n <= runs; n++) {
          const { cmd, env } = buildCommand(agent, config, question.text, {
            cwd: opts.cwd,
            hubPlugin: opts.hubPlugin ?? "",
            extraPlugins: opts.extraPlugins ?? [],
            settingsFile,
            codexHome: codexHomes.get(config),
            model: opts.model,
          });
          const result = await spawn(cmd, env, opts.cwd);
          writeFileSync(join(rawDir, `${agent}-${config}-${question.key}-run${n}.txt`), result.stdout);
          const run = agent === "claude" ? parseClaudeStream(result.stdout) : parseCodexStream(result.stdout);
          run.wallSeconds = result.seconds;
          if (result.code !== 0) run.broken = true;
          stats.push(run);
          scores.push(scoreAnswer(run.answer, question.expected).score);
        }
        rows.push({ agent, config, question: question.key, runs: stats, scores });
      }
    }
  }
  const table = renderTable(rows);
  writeFileSync(join(outDir, "report.md"), table + "\n");
  return table;
}

function parseArgs(argv: string[]): Map<string, string> {
  const flags = new Map<string, string>();
  for (let i = 0; i < argv.length; i += 2) {
    const name = argv[i];
    const value = argv[i + 1];
    if (!name?.startsWith("--") || value === undefined) throw new Error(`bad argument near "${name ?? ""}"; flags look like --name value`);
    flags.set(name.slice(2), value);
  }
  return flags;
}

const list = (value: string | undefined) => (value ? value.split(",").filter(Boolean) : []);

async function main() {
  const flags = parseArgs(process.argv.slice(2));
  const need = (name: string) => {
    const value = flags.get(name);
    if (!value) throw new Error(`--${name} is required`);
    return value;
  };
  const agents = list(flags.get("agents") ?? "claude,codex") as Agent[];
  const configs = list(flags.get("configs") ?? "none,hub,real") as ConfigName[];
  for (const a of agents) if (a !== "claude" && a !== "codex") throw new Error(`unknown agent "${a}"`);
  for (const c of configs) if (c !== "none" && c !== "hub" && c !== "real") throw new Error(`unknown config "${c}"`);
  if (configs.some((c) => c !== "none") && !flags.get("hub-plugin") && agents.includes("claude")) throw new Error("--hub-plugin is required for the hub and real configurations with claude");
  const table = await runBench({
    questionsFile: need("questions"),
    outDir: need("out"),
    cwd: resolve(need("cwd")),
    runs: flags.has("runs") ? Number(flags.get("runs")) : undefined,
    agents,
    configs,
    hubPlugin: flags.get("hub-plugin") ? resolve(flags.get("hub-plugin")!) : undefined,
    extraPlugins: list(flags.get("extra-plugins")).map((p) => resolve(p)),
    userCodexHome: flags.get("codex-home") ? resolve(flags.get("codex-home")!) : undefined,
    hubServer: flags.get("hub-server"),
    extraServers: list(flags.get("extra-servers")),
  });
  console.log(table);
}

if (import.meta.main) {
  main().catch((err) => {
    console.error(String(err?.message ?? err));
    process.exit(1);
  });
}
