import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";

const ROOT = join(import.meta.dir, "..");
let base: string, cfg: string, bareCfg: string, prevCfg: string | undefined;
let stores: OutputStore[] = [];
const open = (dir = join(base, "sandbox")) => {
  const s = openStore(dir);
  stores.push(s);
  return s;
};

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-store-"));
  cfg = join(base, "cfg");
  bareCfg = join(base, "bare");
  for (const [d, extra] of [[cfg, { install_dir: ROOT }], [bareCfg, {}]] as const) {
    rmSync(d, { recursive: true, force: true });
    require("node:fs").mkdirSync(d, { recursive: true });
    writeFileSync(join(d, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "local", ...extra }));
  }
  prevCfg = process.env.CTXHUB_CONFIG_DIR;
  process.env.CTXHUB_CONFIG_DIR = cfg;
});
afterEach(() => {
  for (const s of stores) s.close();
  stores = [];
  if (prevCfg === undefined) delete process.env.CTXHUB_CONFIG_DIR;
  else process.env.CTXHUB_CONFIG_DIR = prevCfg;
  rmSync(base, { recursive: true, force: true });
});

test("put masks secrets before storing", async () => {
  const store = open();
  const r = await store.put({ session: "s", label: "env", text: "Password=hunter2secret;\nok" });
  expect(r).not.toBeNull();
  const c = store.chunk(r!.id, 0)!;
  expect(c).not.toContain("hunter2secret");
  expect(c).toContain("ok");
  expect(store.find("hunter2secret").hits.length).toBe(0);
});

test("put cuts into chunks of at most 4096 bytes on line boundaries", async () => {
  const store = open();
  const r = await store.put({ session: "s", label: "log", text: "x".repeat(100) + "\n" + "line\n".repeat(3000) });
  expect(r!.chunks).toBeGreaterThan(1);
  let all = "";
  for (let i = 0; i < r!.chunks; i++) {
    const c = store.chunk(r!.id, i)!;
    expect(Buffer.byteLength(c)).toBeLessThanOrEqual(4096);
    if (i < r!.chunks - 1) expect(c.endsWith("\n")).toBe(true);
    all += c;
  }
  expect(all).toBe("x".repeat(100) + "\n" + "line\n".repeat(3000));
  expect(store.chunk(r!.id, r!.chunks)).toBeNull();
});

test("a line longer than 4096 bytes is cut hard", async () => {
  const store = open();
  const r = await store.put({ session: "s", label: "long", text: "é".repeat(5000) });
  expect(r!.chunks).toBeGreaterThan(1);
  let all = "";
  for (let i = 0; i < r!.chunks; i++) {
    const c = store.chunk(r!.id, i)!;
    expect(Buffer.byteLength(c)).toBeLessThanOrEqual(4096);
    all += c;
  }
  expect(all).toBe("é".repeat(5000));
});

test("find matches words and path fragments", async () => {
  const store = open();
  await store.put({ session: "s", label: "t", text: "FAIL tests/order-cancel.test.ts\nTimeoutError at step 3" });
  expect(store.find("TimeoutError").hits.length).toBe(1);
  expect(store.find("order-canc").hits.length).toBe(1);
  expect(store.find("nothingmatchesthis").hits.length).toBe(0);
});

test("find pages with a cursor and stays under maxBytes", async () => {
  const store = open();
  const r = await store.put({ session: "s", label: "n", text: Array.from({ length: 30 }, (_, i) => `needle ${i} ${"pad ".repeat(900)}`).join("\n") });
  expect(r!.chunks).toBeGreaterThanOrEqual(25);
  const p1 = store.find("needle", { maxBytes: 4096 });
  expect(Buffer.byteLength(JSON.stringify(p1))).toBeLessThanOrEqual(4096);
  expect(p1.hits.length).toBeGreaterThan(0);
  expect(p1.next).toBeDefined();
  const p2 = store.find("needle", { maxBytes: 4096, cursor: p1.next });
  expect(Buffer.byteLength(JSON.stringify(p2))).toBeLessThanOrEqual(4096);
  const seen = new Set(p1.hits.map((h) => h.seq));
  for (const h of p2.hits) expect(seen.has(h.seq)).toBe(false);
  let cur: string | undefined = p1.next, total = p1.hits.length, guard = 0;
  while (cur && guard++ < 100) {
    const p = store.find("needle", { maxBytes: 4096, cursor: cur });
    total += p.hits.length;
    cur = p.next;
  }
  expect(total).toBe(r!.chunks);
});

test("find can be limited to one output", async () => {
  const store = open();
  const a = await store.put({ session: "s", label: "a", text: "alpha shared" });
  await store.put({ session: "s", label: "b", text: "beta shared" });
  expect(store.find("shared").hits.length).toBe(2);
  const only = store.find("shared", { id: a!.id });
  expect(only.hits.length).toBe(1);
  expect(only.hits[0]!.id).toBe(a!.id);
  expect(only.hits[0]!.label).toBe("a");
});

test("cleanup drops outputs older than 7 days", async () => {
  const store = open();
  const r = await store.put({ session: "s", label: "old", text: "keep me not" });
  expect(store.cleanup(Date.now() + 6 * 86_400_000).removed).toBe(0);
  expect(store.cleanup(Date.now() + 8 * 86_400_000).removed).toBe(1);
  expect(store.chunk(r!.id, 0)).toBeNull();
  expect(store.find("keep").hits.length).toBe(0);
});

test("store file is created with mode 0600", async () => {
  const store = open();
  await store.put({ session: "s", label: "x", text: "a" });
  const f = require("node:fs").readdirSync(join(base, "sandbox")).filter((n: string) => n.endsWith(".db"));
  expect(f.length).toBe(1);
  expect(statSync(join(base, "sandbox", f[0]!)).mode & 0o777).toBe(0o600);
});

test("put returns null and stores nothing when the masker cannot load", async () => {
  process.env.CTXHUB_CONFIG_DIR = bareCfg;
  const bare = open(join(base, "bare-sandbox"));
  expect(await bare.put({ session: "s", label: "x", text: "a" })).toBeNull();
  expect(bare.find("a").hits.length).toBe(0);
});

test("two stores on one file write concurrently without throwing", async () => {
  const a = open(), b = open();
  const big = { session: "s", label: "big", text: "payload line\n".repeat(20000) };
  const [ra, rb] = await Promise.all([a.put(big), b.put(big)]);
  expect(ra!.id).not.toBe(rb!.id);
  expect(a.chunk(rb!.id, 0)).not.toBeNull();
});

test("a single 5 MB line without newline is cut quickly into chunks of at most 4096 bytes", async () => {
  const store = open();
  const text = "ab".repeat(2_500_000);
  const t0 = performance.now();
  const r = await store.put({ session: "s", label: "huge", text });
  expect(performance.now() - t0).toBeLessThan(1000);
  for (let i = 0; i < r!.chunks; i++) expect(Buffer.byteLength(store.chunk(r!.id, i)!)).toBeLessThanOrEqual(4096);
});

test("find throws on a non-syntax error but returns no hits for odd punctuation", async () => {
  const store = open();
  await store.put({ session: "s", label: "t", text: "hello world" });
  for (const q of ['"', "((", "a AND", "***", "NEAR(", "-", "\\"]) expect(store.find(q).hits).toEqual([]);
  store.close();
  expect(() => store.find("hello")).toThrow();
});

test("label is masked like the text", async () => {
  const store = open();
  const token = "abcdefghijklmnopqrstuvwxyz0123456789";
  const r = await store.put({ session: "s", label: `curl -H 'Authorization: Bearer ${token}'`, text: "needle" });
  expect(r).not.toBeNull();
  const hit = store.find("needle").hits[0]!;
  expect(hit.label).not.toContain(token);
});
