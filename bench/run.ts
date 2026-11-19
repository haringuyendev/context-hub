// Benchmark runner: every question x agent x configuration x run, raw output kept, one comparison table out.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { parseClaudeStream, parseCodexStream } from "./collect";
import { buildCommand, prepareClaudeSettings, prepareCodexHome, type Agent, type ConfigName } from "./configs";
import { renderTable, type ReportRow, type RunStats } from "./report";
import { scoreAnswer } from "./score";
import { seedSession, type SeedSpec } from "./seed-session";

/** `seed`: JSON file (a SeedSpec) of a fake session posted to the hub before the question runs; relative paths resolve against the questions file. Seeds with real project data live outside the repo. */
export type Question = { key: string; text: string; expected?: string[]; seed?: string };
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
  /** Hub base URL and bearer token (dev or admin) used to seed sessions. */
  hubUrl?: string;
  hubToken?: string;
  /** Replaces the `seed` file of every seeded question. */
  seed?: string;
};

export const DEFAULT_RUNS = 3;
const EMPTY_STATS: RunStats = { wallSeconds: 0, rounds: 0, inputTokens: 0, cachedTokens: 0, outputTokens: 0, cost: 0, costKind: "usd", toolCalls: {}, gitDenied: 0, broken: false, answer: "" };

export function loadQuestions(path: string): Question[] {
  const data = JSON.parse(readFileSync(path, "utf8"));
  if (!Array.isArray(data)) throw new Error(`${path}: expected a JSON array of questions`);
  return data.map((q, i) => {
    if (typeof q?.key !== "string" || typeof q?.text !== "string") throw new Error(`${path}: question ${i} needs string "key" and "text"`);
    if (q.seed !== undefined && typeof q.seed !== "string") throw new Error(`${path}: question ${i} "seed" must be a file path`);
    return { key: q.key, text: q.text, expected: q.expected, seed: q.seed === undefined ? undefined : isAbsolute(q.seed) ? q.seed : resolve(dirname(path), q.seed) };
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

  // A seeded question is seeded again before every run, under a fresh session and epoch, so the seed is always the
  // newest session of the repo: earlier runs and the plugin's own recording would otherwise be "the last session".
  const benchId = Date.now().toString(36);
  let seedNo = 0;
  const seedRun = async (q: Question): Promise<string | null> => {
    if (!q.seed) return null;
    try {
      if (!opts.hubUrl || !opts.hubToken) throw new Error("--hub-url and --hub-token are required for a question with a seed");
      const file = opts.seed ? resolve(opts.seed) : q.seed;
      await seedSession(opts.hubUrl, opts.hubToken, JSON.parse(readFileSync(file, "utf8")) as SeedSpec, `${benchId}-${++seedNo}`);
      return null;
    } catch (err) {
      return String((err as Error)?.message ?? err).replace(/^seed failed: /, "");
    }
  };

  const rows: ReportRow[] = [];
  for (const agent of opts.agents) {
    for (const config of opts.configs) {
      for (const question of questions) {
        const seedError = await seedRun(question);
        if (seedError) {
          const answer = `seed failed: ${seedError}`;
          writeFileSync(join(rawDir, `${agent}-${config}-${question.key}-run1.txt`), answer + "\n");
          rows.push({ agent, config, question: question.key, runs: [{ ...EMPTY_STATS, broken: true, answer }], scores: [null] });
          continue;
        }
        const stats: RunStats[] = [];
        const scores: (number | null)[] = [];
        for (let n = 1; n <= runs; n++) {
          const later = n > 1 ? await seedRun(question) : null;
          if (later) {
            const answer = `seed failed: ${later}`;
            writeFileSync(join(rawDir, `${agent}-${config}-${question.key}-run${n}.txt`), answer + "\n");
            stats.push({ ...EMPTY_STATS, broken: true, answer });
            scores.push(null);
            continue;
          }
          const { cmd, env } = buildCommand(agent, config, question.text, {
            cwd: opts.cwd,
            hubPlugin: opts.hubPlugin ?? "",
            extraPlugins: opts.extraPlugins ?? [],
            settingsFile,
            codexHome: codexHomes.get(config),
            model: opts.model,
            seeded: !!question.seed,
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
    hubUrl: flags.get("hub-url") ?? process.env.CTXHUB_URL,
    hubToken: flags.get("hub-token") ?? process.env.CTXHUB_TOKEN,
    seed: flags.get("seed"),
  });
  console.log(table);
}

if (import.meta.main) {
  main().catch((err) => {
    console.error(String(err?.message ?? err));
    process.exit(1);
  });
}
