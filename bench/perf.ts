// Performance of the Bun hub and of the Rust `ctxhub` on one data folder (mode `perf` of bench/compare.ts).
// Everything runs on temporary copies: the data folder is copied, its own config folder and workdir are made, no real folder is touched.
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

export type Side = "bun" | "rust";
export type PerfArgs = { side: Side; repos: string[]; hub: string; out?: string; scratch?: string; project?: string; query?: string; symbol?: string };
export type HookFigure = { p95_ms: number; median_ms: number; runs: number; context: boolean };
export type IndexFigure = { repo: string; wall_ms: number; peak_rss_mb: number | null };
export type PerfResult = {
  side: Side;
  migrate_ms: number | null;
  server_idle_rss_mb: number;
  bridge_idle_rss_mb: number;
  hooks: Record<string, HookFigure>;
  index_full: IndexFigure[];
  hub_tool_p95_ms: Record<string, number>;
  /** What the hub tool calls were about and how much they answered (a call that answers nothing proves nothing). */
  hub_tool_target: { project: string; repo: string; symbol: string; reply_bytes: Record<string, number> };
};

const ROOT = resolve(import.meta.dir, "..");
const RUNS = 30;
export const USAGE = "usage: bun bench/compare.ts perf --side bun|rust --repo <path> [--repo <path>] --hub <data-dir-copy> [--out <json>] [--scratch <dir>] [--project <slug>] [--query <text>] [--symbol <name>]";

export function parsePerfArgs(argv: string[]): PerfArgs | string {
  const repos: string[] = [];
  const one = new Map<string, string>();
  for (let i = 0; i < argv.length; i += 2) {
    const k = argv[i]!;
    const v = argv[i + 1];
    if (!k.startsWith("--") || v === undefined) return USAGE;
    if (k === "--repo") repos.push(resolve(v));
    else one.set(k.slice(2), v);
  }
  const side = one.get("side");
  const hub = one.get("hub");
  if ((side !== "bun" && side !== "rust") || !hub || repos.length === 0) return USAGE;
  return { side, repos, hub: resolve(hub), out: one.get("out") && resolve(one.get("out")!), scratch: one.get("scratch") && resolve(one.get("scratch")!), project: one.get("project"), query: one.get("query"), symbol: one.get("symbol") };
}

/** The value at the 95th percentile (nearest rank). */
export const p95 = (values: number[]): number => [...values].sort((a, b) => a - b)[Math.ceil(values.length * 0.95) - 1]!;
export const median = (values: number[]): number => [...values].sort((a, b) => a - b)[Math.floor((values.length - 1) / 2)]!;

type Cmds = { server: string[]; admin: string[]; hook: string[]; stop: string[]; bridge: string[]; index: string[]; installDir: string };
/** The Bun code is gone from this tree (git tag v0.6.0-bun); the bun side needs a checkout of that tag, named by CTXHUB_BUN_ROOT. */
export function bunRoot(): string {
  const root = process.env.CTXHUB_BUN_ROOT;
  if (!root) throw new Error("the Bun side needs CTXHUB_BUN_ROOT=<a checkout of git tag v0.6.0-bun> (git worktree add <dir> v0.6.0-bun); the Bun code is no longer in this tree");
  return resolve(root);
}

function commands(side: Side): Cmds {
  if (side === "bun") {
    const bun = process.execPath;
    const root = bunRoot();
    return {
      server: [bun, join(root, "src/server.ts")], admin: [bun, join(root, "src/admin.ts")],
      hook: [bun, join(root, "plugin/hooks/hook.ts"), "--agent", "claude-code"], stop: [bun, join(root, "plugin/hooks/stop.ts")],
      bridge: [bun, join(root, "plugin/bin/mcp-bridge.ts")], index: [bun, join(root, "engine/cli.ts")], installDir: root,
    };
  }
  const bin = resolve(process.env.CTXHUB_BIN ?? join(ROOT, "hub/target/release/ctxhub"));
  return {
    server: [bin, "serve"], admin: [bin, "admin"], hook: [bin, "hook", "--agent", "claude-code"], stop: [bin, "stop"],
    bridge: [bin, "bridge"], index: [bin, "index"], installDir: resolve(bin, ".."),
  };
}

const cleanEnv = (extra: Record<string, string>): Record<string, string> => {
  const env: Record<string, string | undefined> = { ...process.env };
  for (const k of Object.keys(env)) if (k.startsWith("CTXHUB_")) delete env[k];
  return { ...env, ...extra } as Record<string, string>;
};

async function run(cmd: string[], env: Record<string, string>, stdin?: string, cwd?: string) {
  const started = performance.now();
  const p = Bun.spawn(cmd, { env, cwd, stdin: stdin === undefined ? "ignore" : new TextEncoder().encode(stdin), stdout: "pipe", stderr: "pipe" });
  const [stdout, stderr, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  return { stdout, stderr, code, ms: performance.now() - started };
}

/** Resident set of a process now, in MB (ps reports KB). */
async function rssMb(pid: number): Promise<number> {
  const out = (await run(["ps", "-o", "rss=", "-p", String(pid)], process.env as Record<string, string>)).stdout.trim();
  return Math.round((Number(out) / 1024) * 10) / 10;
}

async function freePort(): Promise<number> {
  const probe = Bun.serve({ port: 0, fetch: () => new Response("") });
  const port = probe.port as number;
  probe.stop(true);
  return port;
}

export async function perf(args: PerfArgs): Promise<PerfResult> {
  const cmds = commands(args.side);
  const scratch = args.scratch ?? mkdtempSync(join(tmpdir(), "ctxhub-perf-"));
  const data = join(scratch, "data");
  const cfg = join(scratch, "cfg");
  const work = join(scratch, "work");
  mkdirSync(scratch, { recursive: true });
  cpSync(args.hub, data, { recursive: true });
  mkdirSync(cfg, { recursive: true, mode: 0o700 });
  mkdirSync(work, { recursive: true });
  const baseEnv = cleanEnv({ CTXHUB_DATA: data, CTXHUB_CONFIG_DIR: cfg, CTXHUB_WORKDIR: work, HOME: join(scratch, "home"), CLAUDE_SETTINGS_PATH: join(scratch, "settings.json") });
  mkdirSync(join(scratch, "home"), { recursive: true });
  let server: ReturnType<typeof Bun.spawn> | undefined;
  try {
    let migrateMs: number | null = null;
    if (args.side === "rust") {
      const m = await run([...cmds.admin, "migrate"], baseEnv);
      if (m.code !== 0) throw new Error("admin migrate: " + m.stderr + m.stdout);
      migrateMs = Math.round(m.ms);
    }
    const added = await run([...cmds.admin, "user", "add", "perf-" + Date.now(), "--role", "dev"], baseEnv);
    const token = /^token: (\S+)$/m.exec(added.stdout)?.[1];
    if (added.code !== 0 || !token) throw new Error("admin user add: " + added.stderr + added.stdout);

    const port = await freePort();
    const url = "http://127.0.0.1:" + port;
    server = Bun.spawn(cmds.server, { env: { ...baseEnv, PORT: String(port), HOST: "127.0.0.1" }, stdin: "ignore", stdout: "ignore", stderr: "ignore" });
    for (let i = 0; ; i++) {
      if (await fetch(url + "/health").then((r) => r.ok, () => false)) break;
      if (i > 600) throw new Error("the server did not answer /health in 60 s");
      await Bun.sleep(100);
    }
    writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: url, mode: "local", data_dir: data, install_dir: cmds.installDir }));
    writeFileSync(join(cfg, "token"), token);
    chmodSync(join(cfg, "token"), 0o600);

    const rpc = async (name: string, a: Record<string, unknown>): Promise<{ ms: number; text: string; isError: boolean }> => {
      const started = performance.now();
      const res = await fetch(url + "/mcp", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: "Bearer " + token },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: a } }),
      });
      const body = (await res.json()) as { result?: { isError?: boolean; content: { text: string }[] } };
      const ms = performance.now() - started;
      return { ms, text: body.result?.content[0]?.text ?? "", isError: !!body.result?.isError };
    };

    // the hub tool calls go to the last repo given (the big one), in the project the hub lists it under
    const repoName = args.repos.at(-1)!.split("/").filter(Boolean).pop()!;
    const listed = (await run([...cmds.admin, "repo", "list"], baseEnv)).stdout.split("\n").map((l) => l.split("\t"));
    const project = args.project ?? (listed.find((c) => c[1] === repoName) ?? listed[0])?.[0] ?? "";
    const query = args.query ?? repoName;
    const scope = { project, repo: repoName };

    // warm-up, then the idle RSS of the server
    for (let i = 0; i < 5; i++) await rpc("hub", { mode: "find", q: query, ...scope });
    await Bun.sleep(3000);
    const serverRss = await rssMb(server.pid);

    // the hub's own answers: a symbol the hub knows, found through find
    const found = await rpc("hub", { mode: "find", q: query, ...scope });
    if (found.isError) throw new Error("hub find answered an error: " + found.text.slice(0, 300));
    const symbolName = args.symbol ?? /"(?:qualified|name)":"([^"]{3,80})"/.exec(found.text)?.[1] ?? query;
    const tools: Record<string, Record<string, unknown>> = {
      find: { mode: "find", q: query, ...scope },
      symbol: { mode: "symbol", q: symbolName, ...scope },
      impact: { mode: "impact", q: symbolName, ...scope },
    };
    const replyBytes: Record<string, number> = {};
    const hubTool: Record<string, number> = {};
    for (const [mode, a] of Object.entries(tools)) {
      replyBytes[mode] = new TextEncoder().encode((await rpc("hub", a)).text).length;
      const times: number[] = [];
      for (let i = 0; i < RUNS; i++) {
        const r = await rpc("hub", a);
        if (r.isError) throw new Error("hub " + mode + " answered an error: " + r.text.slice(0, 200));
        times.push(r.ms);
      }
      hubTool[mode] = Math.round(p95(times) * 10) / 10;
    }

    // the bridge, idle after tools/list
    const bridge = Bun.spawn(cmds.bridge, { env: baseEnv, cwd: args.repos[0], stdin: "pipe", stdout: "pipe", stderr: "ignore" });
    const reader = bridge.stdout.getReader();
    let buffer = "";
    const line = async (): Promise<string> => {
      for (;;) {
        const i = buffer.indexOf("\n");
        if (i >= 0) { const l = buffer.slice(0, i); buffer = buffer.slice(i + 1); return l; }
        const { value, done } = await reader.read();
        if (done) throw new Error("the bridge closed its stdout");
        buffer += new TextDecoder().decode(value);
      }
    };
    const ask = async (msg: unknown) => { bridge.stdin.write(JSON.stringify(msg) + "\n"); bridge.stdin.flush(); return JSON.parse(await line()); };
    await ask({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "perf", version: "0" } } });
    await ask({ jsonrpc: "2.0", id: 2, method: "tools/list" });
    await Bun.sleep(2000);
    const bridgeRss = await rssMb(bridge.pid);
    try { bridge.stdin.end(); } catch { /* closed */ }
    bridge.kill();

    // hooks: 30 runs each in a checkout the hub knows; a new session every run
    const cwd = args.repos[0]!;
    const note = "Sửa tiếp giúp tôi";
    const kinds: Record<string, (s: string) => { cmd: string[]; input: unknown }> = {
      "session start": (s) => ({ cmd: cmds.hook, input: { session_id: s, cwd, hook_event_name: "SessionStart", source: "startup" } }),
      prompt: (s) => ({ cmd: cmds.hook, input: { session_id: s, cwd, hook_event_name: "UserPromptSubmit", prompt: note } }),
      Read: (s) => ({ cmd: cmds.hook, input: { session_id: s, cwd, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: { file_path: join(cwd, "package.json") } } }),
      Edit: (s) => ({ cmd: cmds.hook, input: { session_id: s, cwd, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: join(cwd, "package.json") } } }),
      Bash: (s) => ({ cmd: cmds.hook, input: { session_id: s, cwd, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "git status" }, tool_response: { stdout: "ok", exit_code: 0 } } }),
      stop: (s) => ({ cmd: cmds.stop, input: { session_id: s, cwd, hook_event_name: "Stop", stop_hook_active: false, last_assistant_message: "Đã sửa xong.\n\nKết luận: chạy đúng." } }),
    };
    const hooks: Record<string, HookFigure> = {};
    for (const [label, make] of Object.entries(kinds)) {
      for (let w = 0; w < 2; w++) { const m = make("warm-" + label + w); await run(m.cmd, baseEnv, JSON.stringify(m.input), cwd); }
      const times: number[] = [];
      let context = false;
      for (let i = 0; i < RUNS; i++) {
        const m = make(`perf-${label.replace(/ /g, "-")}-${i}`);
        const r = await run(m.cmd, baseEnv, JSON.stringify(m.input), cwd);
        if (r.code !== 0) throw new Error(`hook ${label} exit ${r.code}: ${r.stderr.slice(0, 300)}`);
        times.push(r.ms);
        if (r.stdout.trim() !== "") context = true;
      }
      hooks[label] = { p95_ms: Math.round(p95(times)), median_ms: Math.round(median(times)), runs: RUNS, context };
    }

    // index --full: wall time and peak RSS (the repo is only read; output and workdir are in the scratch folder)
    const indexFull: IndexFigure[] = [];
    for (const [i, repo] of args.repos.entries()) {
      const iw = join(scratch, "index-work-" + i);
      mkdirSync(iw, { recursive: true });
      const out = join(iw, "index.json.gz");
      const r = await run(["/usr/bin/time", "-l", ...cmds.index, "run", "--full", "--repo", repo, "--out", out], { ...baseEnv, CTXHUB_WORKDIR: iw }, undefined, iw);
      if (r.code !== 0) throw new Error("index run --full " + repo + ": " + r.stderr.slice(-400));
      const rss = /(\d+)\s+maximum resident set size/.exec(r.stderr);
      indexFull.push({ repo, wall_ms: Math.round(r.ms), peak_rss_mb: rss ? Math.round(Number(rss[1]) / 1048576) : null });
    }

    return { side: args.side, migrate_ms: migrateMs, server_idle_rss_mb: serverRss, bridge_idle_rss_mb: bridgeRss, hooks, index_full: indexFull, hub_tool_p95_ms: hubTool, hub_tool_target: { ...scope, symbol: symbolName, reply_bytes: replyBytes } };
  } finally {
    server?.kill();
    if (!args.scratch) rmSync(scratch, { recursive: true, force: true });
  }
}

/** A plain-text table of the figures. */
export function formatPerf(r: PerfResult): string {
  const rows: string[][] = [["metric", "value"]];
  if (r.migrate_ms !== null) rows.push(["migrate (ms)", String(r.migrate_ms)]);
  rows.push(["server idle RSS (MB)", String(r.server_idle_rss_mb)], ["bridge idle RSS (MB)", String(r.bridge_idle_rss_mb)]);
  for (const [k, h] of Object.entries(r.hooks)) rows.push([`hook p95 ${k} (ms)`, `${h.p95_ms} (median ${h.median_ms}, ${h.context ? "with context" : "silent"})`]);
  for (const f of r.index_full) rows.push([`index --full ${f.repo.split("/").pop()}`, `${(f.wall_ms / 1000).toFixed(1)} s, peak ${f.peak_rss_mb ?? "?"} MB`]);
  for (const [k, v] of Object.entries(r.hub_tool_p95_ms)) rows.push([`hub ${k} p95 (ms)`, String(v)]);
  const widths = rows[0]!.map((_, i) => Math.max(...rows.map((x) => x[i]!.length)));
  return rows.map((x) => x.map((c, i) => c.padEnd(widths[i]!)).join("  ").trimEnd()).join("\n");
}

export async function perfMain(argv: string[]): Promise<number> {
  const args = parsePerfArgs(argv);
  if (typeof args === "string") return (console.error(args), 1);
  const result = await perf(args);
  if (args.out) writeFileSync(args.out, JSON.stringify(result, null, 2) + "\n");
  console.log(formatPerf(result));
  return 0;
}

export const readJson = (path: string): PerfResult => JSON.parse(readFileSync(path, "utf8"));
