// Read-only probe of fast_search on a real hub: p50/p95 per query, and a top-12 seed snapshot to compare across a change.
// bun bench/fast-search-real.ts [--url http://127.0.0.1:7777] [--token-file ~/.config/ctxhub/token] [--save f.json | --compare f.json]
// Only sends initialize, notifications/initialized and tools/call fast_search.
import { readFileSync, writeFileSync } from "fs";

const argv = process.argv.slice(2);
const opt = (name: string): string | undefined => {
  const i = argv.indexOf(name);
  return i >= 0 ? argv[i + 1] : undefined;
};
const base = (opt("--url") ?? "http://127.0.0.1:7777").replace(/\/$/, "");
const tokenFile = opt("--token-file") ?? `${process.env.HOME}/.config/ctxhub/token`;
const saveTo = opt("--save");
const compareTo = opt("--compare");
const RUNS = 5;
const TOP = 12;

const token = readFileSync(tokenFile, "utf8").trim();
let sid = "";
async function mcp(body: unknown): Promise<string> {
  const headers: Record<string, string> = {
    authorization: `Bearer ${token}`,
    "content-type": "application/json",
    accept: "application/json, text/event-stream",
  };
  if (sid) headers["mcp-session-id"] = sid;
  const r = await fetch(`${base}/mcp`, { method: "POST", headers, body: JSON.stringify(body) });
  const s = r.headers.get("mcp-session-id");
  if (s) sid = s;
  return r.text();
}

// The reply is plain JSON or an SSE stream whose `data:` line carries the JSON-RPC message.
function rpcMessage(raw: string): any {
  const t = raw.trim();
  if (t.startsWith("{")) return JSON.parse(t);
  const data = t.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trim()).filter(Boolean);
  return JSON.parse(data[data.length - 1]);
}

type Seed = { repo: string; id: string };
function seedsOf(raw: string): Seed[] {
  const msg = rpcMessage(raw);
  const text = msg?.result?.content?.[0]?.text;
  if (typeof text !== "string") return [];
  let body: any;
  try {
    body = JSON.parse(text);
  } catch {
    return [];
  }
  const seeds: any[] = Array.isArray(body?.seeds) ? body.seeds : [];
  return seeds.slice(0, TOP).map((s) => ({ repo: String(s.repo ?? s.source?.repo ?? ""), id: String(s.id ?? "") }));
}

const cases: { name: string; args: Record<string, unknown> }[] = [
  { name: "đơn thuốc d0", args: { query: "đơn thuốc", project: "medviet", depth: 0 } },
  { name: "đơn thuốc d1", args: { query: "đơn thuốc", project: "medviet", depth: 1 } },
  { name: "prescription d1", args: { query: "prescription", project: "medviet", depth: 1 } },
  { name: "PrescriptionService d1", args: { query: "PrescriptionService", project: "medviet", depth: 1 } },
  { name: "đơn thuốc d1 his-server", args: { query: "đơn thuốc", project: "medviet", repo: "his-server", depth: 1 } },
];

const pct = (xs: number[], p: number) => {
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.ceil(p * s.length) - 1)];
};

await mcp({ jsonrpc: "2.0", id: 0, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "fast-search-real", version: "0" } } });
await mcp({ jsonrpc: "2.0", method: "notifications/initialized" });

const snapshot: Record<string, Seed[]> = {};
console.log("query".padEnd(28), "p50 ms".padStart(9), "p95 ms".padStart(9), " seeds");
for (const c of cases) {
  const ts: number[] = [];
  let seeds: Seed[] = [];
  for (let i = 0; i < RUNS; i++) {
    const t = performance.now();
    const raw = await mcp({ jsonrpc: "2.0", id: i + 1, method: "tools/call", params: { name: "fast_search", arguments: c.args } });
    ts.push(Math.round(performance.now() - t));
    seeds = seedsOf(raw);
  }
  snapshot[c.name] = seeds;
  console.log(c.name.padEnd(28), String(pct(ts, 0.5)).padStart(9), String(pct(ts, 0.95)).padStart(9), ` ${seeds.length}`);
}

if (saveTo) {
  writeFileSync(saveTo, JSON.stringify(snapshot, null, 2));
  console.log(`saved ${saveTo}`);
}
if (compareTo) {
  const before: Record<string, Seed[]> = JSON.parse(readFileSync(compareTo, "utf8"));
  console.log("\nseed overlap (same repo+id) vs " + compareTo);
  for (const c of cases) {
    const old = before[c.name] ?? [];
    const keys = new Set(old.map((s) => `${s.repo}\u0000${s.id}`));
    const same = (snapshot[c.name] ?? []).filter((s) => keys.has(`${s.repo}\u0000${s.id}`)).length;
    console.log(c.name.padEnd(28), `${same}/${TOP}`);
  }
}
