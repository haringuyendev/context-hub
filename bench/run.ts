// Benchmark runner: every question x agent x configuration x run, raw output kept, one comparison table out.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { parseClaudeStream, parseCodexStream } from "./collect";
import { generateBigLog, startPageServer } from "./fixtures";
import { buildCommand, prepareClaudeSettings, prepareCodexHome, type Agent, type ConfigName } from "./configs";
import { renderTable, renderTotals, type ReportRow, type RunStats } from "./report";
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
  /** Warm-up runs per configuration (first question, not counted), default 1. */
  warmup?: number;
  /** Serve the local page that `{{PAGE_URL}}` questions need; without it those questions are skipped. */
  webFixture?: boolean;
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

export const DEFAULT_RUNS = 5
export const DEFAULT_WARMUP = 1;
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
  const runs = opts.runs ?? DEFAULT_RUNS;
  const warmup = opts.warmup ?? DEFAULT_WARMUP;
  const spawn = opts.spawn ?? defaultSpawn;
  const outDir = resolve(opts.outDir);
  const rawDir = join(outDir, "raw");
  const setupDir = join(outDir, "setup");
  mkdirSync(rawDir, { recursive: true });
  mkdirSync(setupDir, { recursive: true });

  // Large-output fixtures: {{BIG_LOG}} is a log generated into the output dir; {{PAGE_URL}} is a local page (only with webFixture).
  let questions = loadQuestions(opts.questionsFile);
  const bigLog = join(outDir, "fixtures", "big.log");
  if (questions.some((q) => q.text.includes("{{BIG_LOG}}"))) generateBigLog(bigLog);
  const pageServer = opts.webFixture && questions.some((q) => q.text.includes("{{PAGE_URL}}")) ? startPageServer() : undefined;
  const skippedWeb = pageServer ? [] : questions.filter((q) => q.text.includes("{{PAGE_URL}}"));
  if (skippedWeb.length) console.error(`bench: skipping ${skippedWeb.map((q) => q.key).join(", ")}: {{PAGE_URL}} needs --web-fixture true`);
  questions = questions
    .filter((q) => pageServer || !q.text.includes("{{PAGE_URL}}"))
    .map((q) => ({ ...q, text: q.text.replaceAll("{{BIG_LOG}}", bigLog).replaceAll("{{PAGE_URL}}", pageServer?.url ?? "") }));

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

  const runOne = (agent: Agent, config: ConfigName, question: Question) => {
    const { cmd, env } = buildCommand(agent, config, question.text, {
      cwd: opts.cwd,
      hubPlugin: opts.hubPlugin ?? "",
      extraPlugins: opts.extraPlugins ?? [],
      settingsFile,
      codexHome: codexHomes.get(config),
      model: opts.model,
      seeded: !!question.seed,
    });
    return spawn(cmd, env, opts.cwd);
  };

  const rows: ReportRow[] = [];
  try {
    for (const agent of opts.agents) {
      // Warm-up: the first question once per configuration, before any counted run, so no configuration pays alone for a cold prompt cache.
      if (warmup > 0 && questions[0]) {
        for (let w = 1; w <= warmup; w++) {
          for (const config of opts.configs) {
            const first = questions[0];
            const seedError = await seedRun(first);
            const name = `${agent}-${config}-${w === 1 ? "warmup" : `warmup${w}`}.txt`;
            if (seedError) { writeFileSync(join(rawDir, name), `seed failed: ${seedError}\n`); continue; }
            const result = await runOne(agent, config, first);
            writeFileSync(join(rawDir, name), result.stdout);
            const probe = agent === "claude" ? parseClaudeStream(result.stdout) : parseCodexStream(result.stdout);
            if (result.code !== 0 || probe.broken) console.error(`bench: warm-up ${w} failed for ${agent}/${config} (exit ${result.code}); see raw/${name}`);
          }
        }
      }
      // Counted runs: round by round, question by question, configuration by configuration (interleaved).
      const cells = new Map<string, ReportRow>();
      for (const config of opts.configs) for (const q of questions) cells.set(`${config}\0${q.key}`, { agent, config, question: q.key, runs: [], scores: [] });
      for (let n = 1; n <= runs; n++) {
        for (const question of questions) {
          for (const config of opts.configs) {
            const row = cells.get(`${config}\0${question.key}`)!;
            const rawFile = join(rawDir, `${agent}-${config}-${question.key}-run${n}.txt`);
            const seedError = await seedRun(question);
            if (seedError) {
              const answer = `seed failed: ${seedError}`;
              writeFileSync(rawFile, answer + "\n");
              row.runs.push({ ...EMPTY_STATS, broken: true, answer });
              row.scores.push(null);
              continue;
            }
            const result = await runOne(agent, config, question);
            writeFileSync(rawFile, result.stdout);
            const run = agent === "claude" ? parseClaudeStream(result.stdout) : parseCodexStream(result.stdout);
            run.wallSeconds = result.seconds;
            if (result.code !== 0) run.broken = true;
            row.runs.push(run);
            row.scores.push(scoreAnswer(run.answer, question.expected).score);
          }
        }
      }
      rows.push(...cells.values());
    }
  } finally {
    pageServer?.stop();
  }
  const table = [renderTable(rows), "", ...renderTotals(rows)].join("\n");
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
    warmup: flags.has("warmup") ? Number(flags.get("warmup")) : undefined,
    webFixture: flags.get("web-fixture") === "true",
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
