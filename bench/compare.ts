#!/usr/bin/env bun
// Compare the Bun indexer (engine/cli.ts of git tag v0.6.0-bun, a checkout named by CTXHUB_BUN_ROOT) with the Rust one (ctxhub index run) on one repo.
//   bun bench/compare.ts parity --repo <path>   counts endpoints, handlers, entities, flows; last line "parity: ok" | "parity: FAIL <kinds>"
//   bun bench/compare.ts perf --side bun|rust --repo <path> [--repo <path>] --hub <data-dir-copy> [--out <json>]   see bench/perf.ts
// The repo is only read: both indexers write --out and CTXHUB_WORKDIR under a scratch folder (--scratch, default a temp dir).
// Rust binary: CTXHUB_BIN (default hub/target/release/ctxhub). Needs /usr/bin/time -l (macOS) for peak RSS.
import { mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { gunzipSync } from "node:zlib";
import { bunRoot, perfMain, USAGE as PERF_USAGE } from "./perf";

const ROOT = resolve(import.meta.dir, "..");
const USAGE = "usage: bun bench/compare.ts parity --repo <path> [--scratch <dir>]\n       " + PERF_USAGE;

type Any = Record<string, any>;
type Side = { name: string; index: Any; wallMs: number; rssMb: number | null };

function arg(argv: string[], name: string): string | undefined {
  const i = argv.indexOf("--" + name);
  return i >= 0 ? argv[i + 1] : undefined;
}

async function runSide(name: string, cmd: string[], repo: string, scratch: string): Promise<Side> {
  const dir = join(scratch, name);
  const work = join(dir, "work");
  const out = join(dir, "index.json.gz");
  mkdirSync(work, { recursive: true });
  const full = ["/usr/bin/time", "-l", ...cmd, "run", "--full", "--repo", repo, "--out", out];
  const started = performance.now();
  const p = Bun.spawn(full, { env: { ...process.env, CTXHUB_WORKDIR: work }, stdout: "pipe", stderr: "pipe", cwd: dir });
  const [stdout, stderr] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text()]);
  const code = await p.exited;
  const wallMs = Math.round(performance.now() - started);
  if (code !== 0) throw new Error(name + " indexer exit " + code + "\n" + stdout + stderr);
  const rss = /(\d+)\s+maximum resident set size/.exec(stderr);
  const index = JSON.parse(gunzipSync(readFileSync(out)).toString("utf8")) as Any;
  return { name, index, wallMs, rssMb: rss ? Math.round(Number(rss[1]) / 1048576) : null };
}

/** Item identities per kind; the first four are the gate, the rest informational. */
const KINDS: { kind: string; gate: boolean; ids: (ix: Any) => string[] }[] = [
  { kind: "endpoints", gate: true, ids: (ix) => (ix.endpoints ?? []).map((e: Any) => JSON.stringify([e.verb, e.path, e.handler ?? e.file ?? ""])) },
  { kind: "handlers", gate: true, ids: (ix) => (ix.handlers ?? []).map((h: Any) => JSON.stringify([h.name ?? h.id, h.file, h.kind ?? ""])) },
  { kind: "entities", gate: true, ids: (ix) => (ix.entities ?? []).map((e: Any) => JSON.stringify([e.name, e.file])) },
  { kind: "flows", gate: true, ids: (ix) => (ix.graph?.flows ?? []).map((f: Any) => f.id) },
  { kind: "symbols", gate: false, ids: (ix) => (ix.symbols ?? []).map((s: Any) => s.id) },
  { kind: "calls", gate: false, ids: (ix) => (ix.calls ?? []).map((c: Any) => JSON.stringify([c.from, c.to])) },
  { kind: "routes", gate: false, ids: (ix) => (ix.graph?.routes ?? []).map((r: Any) => JSON.stringify([r.verb, r.path, r.handler])) },
];

async function parity(argv: string[]): Promise<number> {
  const repoArg = arg(argv, "repo");
  if (!repoArg) return (console.error(USAGE), 1);
  const repo = resolve(repoArg);
  const scratch = resolve(arg(argv, "scratch") ?? mkdtempSync(join(tmpdir(), "ctxhub-compare-")));
  const bin = resolve(process.env.CTXHUB_BIN ?? join(ROOT, "hub/target/release/ctxhub"));
  const bun = await runSide("bun", [process.execPath, join(bunRoot(), "engine/cli.ts")], repo, scratch);
  const rust = await runSide("rust", [bin, "index"], repo, scratch);

  const failed: string[] = [];
  const rows: string[][] = [["kind", "bun", "rust", "gate"]];
  for (const k of KINDS) {
    const b = k.ids(bun.index);
    const r = k.ids(rust.index);
    const ok = r.length >= b.length;
    if (k.gate && !ok) failed.push(k.kind);
    rows.push([k.kind, String(b.length), String(r.length), k.gate ? (ok ? "ok" : "FAIL") : "info"]);
    if (!ok || process.env.COMPARE_DIFF) {
      const rs = new Set(r);
      const missing = b.filter((x) => !rs.has(x));
      if (missing.length) console.log(k.kind + ": " + missing.length + " in bun only, first 20:\n  " + missing.slice(0, 20).join("\n  "));
    }
  }
  const widths = rows[0]!.map((_, i) => Math.max(...rows.map((r) => r[i]!.length)));
  for (const r of rows) console.log(r.map((c, i) => c.padEnd(widths[i]!)).join("  ").trimEnd());
  for (const s of [bun, rust]) console.log(s.name + ": wall " + s.wallMs + " ms, peak RSS " + (s.rssMb ?? "?") + " MB");
  console.log(failed.length ? "parity: FAIL " + failed.join(",") : "parity: ok");
  return failed.length ? 1 : 0;
}

const [mode, ...rest] = Bun.argv.slice(2);
if (mode === "parity") process.exit(await parity(rest));
if (mode === "perf") process.exit(await perfMain(rest));
console.error(USAGE);
process.exit(1);
