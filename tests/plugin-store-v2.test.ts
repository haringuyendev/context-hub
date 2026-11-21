import { afterEach, beforeEach, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";

const ROOT = join(import.meta.dir, "..");
let base: string, prevCfg: string | undefined;
let stores: OutputStore[] = [];
const open = (dir = join(base, "sandbox"), retention = false) => {
  const s = openStore(dir, { retention });
  stores.push(s);
  return s;
};

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-store2-"));
  const cfg = join(base, "cfg");
  mkdirSync(cfg, { recursive: true });
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "local", install_dir: ROOT }));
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

test("a 0.3.0 store without kind opens, upgrades and old rows stay searchable", () => {
  const dir = join(base, "old");
  mkdirSync(dir, { recursive: true });
  const db = new Database(join(dir, "outputs.db"));
  db.run("PRAGMA journal_mode=WAL");
  db.run("CREATE TABLE IF NOT EXISTS outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)");
  db.run("CREATE TABLE IF NOT EXISTS chunks(output_id TEXT NOT NULL, seq INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(output_id, seq))");
  db.run("CREATE INDEX IF NOT EXISTS outputs_created ON outputs(created_at)");
  db.run("CREATE VIRTUAL TABLE IF NOT EXISTS chunks_words USING fts5(text, tokenize='porter unicode61')");
  db.run("CREATE VIRTUAL TABLE IF NOT EXISTS chunks_frag USING fts5(text, tokenize='trigram')");
  db.run("INSERT INTO outputs(id, session, label, bytes, created_at) VALUES ('old1','s','legacy label',6,?)", [Date.now()]);
  const r = db.run("INSERT INTO chunks(output_id, seq, text) VALUES ('old1',0,'legacy')");
  db.run("INSERT INTO chunks_words(rowid, text) VALUES (?, 'legacy')", [r.lastInsertRowid]);
  db.run("INSERT INTO chunks_frag(rowid, text) VALUES (?, 'legacy')", [r.lastInsertRowid]);
  db.close();

  const s = open(dir);
  expect(s.find("legacy").hits.length).toBe(1);
  expect(s.stats().byKind).toEqual({ exec: 1 });
  // reopening an upgraded store is fine
  s.close();
  stores = [];
  expect(open(dir).find("legacy").hits.length).toBe(1);
});

test("re-indexing the same label and kind replaces the old entry", async () => {
  const s = open();
  await s.put({ session: "a", label: "doc", text: "one", kind: "file" });
  await s.put({ session: "a", label: "doc", text: "two", kind: "file" });
  expect(s.find("one").hits.length).toBe(0);
  expect(s.find("two").hits.length).toBe(1);
  await s.put({ session: "a", label: "doc", text: "three", kind: "url" });
  expect(s.stats().outputs).toBe(2);
});

test("exec outputs with the same label are kept side by side", async () => {
  const s = open();
  await s.put({ session: "a", label: "bun test", text: "x1" });
  await s.put({ session: "a", label: "bun test", text: "x2" });
  expect(s.stats().outputs).toBe(2);
  expect(s.stats().byKind).toEqual({ exec: 2 });
});

test("find over several ids", async () => {
  const s = open();
  const a = (await s.put({ session: "a", label: "A", text: "needle in a" }))!.id;
  const b = (await s.put({ session: "a", label: "B", text: "needle in b" }))!.id;
  const c = (await s.put({ session: "a", label: "C", text: "needle in c" }))!.id;
  const hits = s.find("needle", { ids: [a, b] }).hits;
  expect(hits.length).toBe(2);
  expect(hits.every((h) => [a, b].includes(h.id) && h.id !== c)).toBe(true);
  expect(s.find("needle", { ids: [] }).hits.length).toBe(0);
});

test("find limit caps the number of candidates", async () => {
  const s = open();
  for (let i = 0; i < 5; i++) await s.put({ session: "a", label: `L${i}`, text: "needle" });
  const r = s.find("needle", { limit: 2, maxBytes: 100_000 });
  expect(r.hits.length).toBe(2);
  expect(r.next).toBeDefined();
});

test("usage_local survives purge and is cut after 30 days", async () => {
  const s = open();
  s.recordUsage({ session: "a", tool: "hub_exec", served: 10, source: 100 });
  await s.put({ session: "a", label: "x", text: "y" });
  s.purge({ all: true });
  const rows = s.usageSince(0);
  expect(rows[0]!.calls).toBe(1);
  expect(rows[0]!.served).toBe(10);
  expect(rows[0]!.source).toBe(100);
  expect(s.usageSince(0, "other")).toEqual([]);
  s.cleanup(Date.now() + 31 * 86_400_000);
  expect(s.usageSince(0)).toEqual([]);
});

test("current session per repo", () => {
  const s = open();
  s.setCurrentSession("/r", "s1");
  s.setCurrentSession("/r", "s2");
  expect(s.currentSession("/r")).toBe("s2");
  expect(s.currentSession("/x")).toBeNull();
});

test("purge by session, by label, all", async () => {
  const s = open();
  await s.put({ session: "a", label: "one", text: "1" });
  await s.put({ session: "a", label: "two", text: "2" });
  await s.put({ session: "b", label: "L", text: "3" });
  await s.put({ session: "c", label: "keep", text: "4" });
  expect(s.purge({ session: "a" }).removed).toBe(2);
  expect(s.purge({ label: "L" }).removed).toBe(1);
  expect(s.stats().outputs).toBe(1);
  expect(s.purge({ all: true }).removed).toBe(1);
  expect(s.stats()).toEqual({ outputs: 0, bytes: 0, byKind: {} });
});

test("named results: save, load, list, overwrite", async () => {
  const s = open();
  expect(await s.saveNamed("/p", "endpoints", [{ a: 1 }, { a: 2 }])).toEqual({ bytes: JSON.stringify([{ a: 1 }, { a: 2 }]).length });
  expect(s.loadNamed("/p", "endpoints")).toEqual([{ a: 1 }, { a: 2 }]);
  expect(s.loadNamed("/p", "missing")).toBeUndefined();
  await s.saveNamed("/p", "endpoints", { n: 3 });
  await s.saveNamed("/p", "other.v-2_x", "text");
  expect(s.loadNamed("/p", "endpoints")).toEqual({ n: 3 });
  expect(s.listNamed("/p").map((r) => r.name).sort()).toEqual(["endpoints", "other.v-2_x"]);
});

test("named results: bad names, over 1 MB and unserialisable values throw", async () => {
  const s = open();
  for (const bad of ["", "a b", "a/b", "x".repeat(81), "tên"]) await expect(s.saveNamed("/p", bad, 1)).rejects.toThrow(/tên/);
  await s.saveNamed("/p", "x".repeat(80), 1);
  await expect(s.saveNamed("/p", "big", "x".repeat(1_048_576))).rejects.toThrow(/1 MB/);
  await expect(s.saveNamed("/p", "undef", undefined)).rejects.toThrow(/JSON/);
  const cyc: any = {}; cyc.self = cyc;
  await expect(s.saveNamed("/p", "cyc", cyc)).rejects.toThrow(/JSON/);
  expect(s.listNamed("/p").map((r) => r.name)).toEqual(["x".repeat(80)]);
});

test("named results: secrets are masked on disk and on load; projects are separate", async () => {
  const s = open();
  const key = "AKIA" + "ABCDEFGHIJKLMNOP";
  await s.saveNamed("/p1", "cfg", { aws: key, note: "ok" });
  const loaded = JSON.stringify(s.loadNamed("/p1", "cfg"));
  expect(loaded).not.toContain(key);
  expect(s.loadNamed("/p1", "cfg")).toEqual({ aws: "[REDACTED:aws_key]", note: "ok" });
  expect(s.loadNamed("/p2", "cfg")).toBeUndefined();
  expect(s.listNamed("/p2")).toEqual([]);
  const raw = new Database(join(base, "sandbox", "outputs.db"));
  try { expect((raw.query("SELECT value FROM named").get() as { value: string }).value).not.toContain(key); } finally { raw.close(); }
});

test("named results: cleanup drops entries after 7 days only", async () => {
  const s = open();
  await s.saveNamed("/p", "old", 1);
  s.cleanup(Date.now() + 6 * 86_400_000);
  expect(s.loadNamed("/p", "old")).toBe(1);
  s.cleanup(Date.now() + 8 * 86_400_000);
  expect(s.loadNamed("/p", "old")).toBeUndefined();
  expect(s.listNamed("/p")).toEqual([]);
});

test("named table is added to an older store", async () => {
  const dir = join(base, "old-sandbox");
  mkdirSync(dir, { recursive: true });
  const db = new Database(join(dir, "outputs.db"));
  db.run("CREATE TABLE outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)");
  db.close();
  const s = open(dir);
  await s.saveNamed("/p", "a", 1);
  expect(s.loadNamed("/p", "a")).toBe(1);
});

test("named results: a secret blanks only its own value, structure and other values stay", async () => {
  const s = open();
  await s.saveNamed("/p", "pw", { password: "hunter2hunter2", n: 1 });
  expect(s.loadNamed("/p", "pw")).toEqual({ password: "[REDACTED:password_assign]", n: 1 });
  const key = "AKIA" + "ABCDEFGHIJKLMNOP";
  await s.saveNamed("/p", "arr", [{ id: 1, k: key }, { id: 2, k: "fine" }, { id: 3, nested: { list: [key, "x"] } }]);
  expect(s.loadNamed("/p", "arr")).toEqual([{ id: 1, k: "[REDACTED:aws_key]" }, { id: 2, k: "fine" }, { id: 3, nested: { list: ["[REDACTED:aws_key]", "x"] } }]);
  await s.saveNamed("/p", "bare", key);
  expect(s.loadNamed("/p", "bare")).toBe("[REDACTED:aws_key]");
  expect((await s.saveNamed("/p", "sz", [1, 2]))!.bytes).toBe(5);
});

test("named results: an unparseable stored value is reported as corrupt", async () => {
  const s = open();
  await s.saveNamed("/p", "x", 1);
  const raw = new Database(join(base, "sandbox", "outputs.db"));
  try { raw.run("UPDATE named SET value='{oops'"); } finally { raw.close(); }
  expect(() => s.loadNamed("/p", "x")).toThrow(/bị hỏng/);
});

test("named results: secrets inside string values are masked after JSON decoding (A1)", async () => {
  const s = open();
  const a = 'API_KEY="sk_live_abcdefghijklmnop"';
  const b = '<add password="hunter2hunter2" />';
  const c = 'token="abcdefghijklmnopqrstu"';
  await s.saveNamed("/p", "conf", { a, b, c, multi: `line one\n${a}\nline three`, ok: "plain" });
  const v = s.loadNamed("/p", "conf") as Record<string, string>;
  expect(v.ok).toBe("plain");
  for (const raw of ["sk_live_abcdefghijklmnop", "hunter2hunter2", "abcdefghijklmnopqrstu"]) expect(JSON.stringify(v)).not.toContain(raw);
  expect(v.multi.split("\n")[0]).toBe("line one");
  expect(v.multi.split("\n")[2]).toBe("line three");
  expect(v.multi).toContain("[REDACTED:");
  const rawDb = new Database(join(base, "sandbox", "outputs.db"));
  try {
    const stored = (rawDb.query("SELECT value FROM named").get() as { value: string }).value;
    for (const raw of ["sk_live_abcdefghijklmnop", "hunter2hunter2", "abcdefghijklmnopqrstu"]) expect(stored).not.toContain(raw);
  } finally { rawDb.close(); }
});

test("named results: a secret-looking key with an object value is renamed, not thrown (A1)", async () => {
  const s = open();
  const key = "AKIA" + "ABCDEFGHIJKLMNOP";
  await s.saveNamed("/p", "k", { [key]: { x: 1 }, other: 2, bool: true });
  const v = s.loadNamed("/p", "k") as Record<string, unknown>;
  expect(JSON.stringify(v)).not.toContain(key);
  expect(Object.values(v)).toContainEqual({ x: 1 });
  expect(v.other).toBe(2);
});

test("named results: expire after 7 days on load and list, without cleanup() (A3)", async () => {
  const s = open();
  await s.saveNamed("/p", "stale", 1);
  await s.saveNamed("/p", "fresh", 2);
  const raw = new Database(join(base, "sandbox", "outputs.db"));
  try { raw.run("UPDATE named SET updated_at=? WHERE name='stale'", [Date.now() - 8 * 86_400_000]); } finally { raw.close(); }
  expect(s.loadNamed("/p", "stale")).toBeUndefined();
  const raw2 = new Database(join(base, "sandbox", "outputs.db"));
  try { expect((raw2.query("SELECT COUNT(*) AS n FROM named WHERE name='stale'").get() as { n: number }).n).toBe(0); } finally { raw2.close(); }
  await s.saveNamed("/p", "stale2", 3);
  const raw3 = new Database(join(base, "sandbox", "outputs.db"));
  try { raw3.run("UPDATE named SET updated_at=? WHERE name='stale2'", [Date.now() - 8 * 86_400_000]); } finally { raw3.close(); }
  expect(s.listNamed("/p").map((r) => r.name)).toEqual(["fresh"]);
});

test("purge all removes named results; purge by session or label keeps them (A3)", async () => {
  const s = open();
  await s.saveNamed("/p", "keep", 1);
  await s.put({ session: "s1", label: "l1", text: "hello" });
  s.purge({ session: "s1" });
  s.purge({ label: "zzz" });
  expect(s.loadNamed("/p", "keep")).toBe(1);
  s.purge({ all: true });
  expect(s.loadNamed("/p", "keep")).toBeUndefined();
  expect(s.listNamed("/p")).toEqual([]);
});

test("opening a store runs cleanup once: old outputs and named rows go (A3)", async () => {
  const dir = join(base, "fresh-open");
  const first = openStore(dir);
  await first.put({ session: "s", label: "old", text: "old text" });
  await first.saveNamed("/p", "oldnamed", 1);
  first.close();
  const raw = new Database(join(dir, "outputs.db"));
  try {
    raw.run("UPDATE outputs SET created_at=?", [Date.now() - 9 * 86_400_000]);
    raw.run("UPDATE named SET updated_at=?", [Date.now() - 9 * 86_400_000]);
  } finally { raw.close(); }
  // same process, same file: the run-once guard means this second open must NOT be what removes them... so use a new dir copy
  const dir2 = join(base, "fresh-open2");
  mkdirSync(dir2, { recursive: true });
  await Bun.write(join(dir2, "outputs.db"), Bun.file(join(dir, "outputs.db")));
  const s = open(dir2, true);
  expect(s.stats().outputs).toBe(0);
  const r2 = new Database(join(dir2, "outputs.db"));
  try { expect((r2.query("SELECT COUNT(*) AS n FROM named").get() as { n: number }).n).toBe(0); } finally { r2.close(); }
});

const seedOld = async (dir: string, n: number) => {
  const s = openStore(dir);
  for (let i = 0; i < n; i++) await s.put({ session: "s", label: `old-${i}`, text: `old text ${i}` });
  await s.saveNamed("/p", "oldnamed", 1);
  s.close();
  const raw = new Database(join(dir, "outputs.db"));
  try {
    raw.run("UPDATE outputs SET created_at=?", [Date.now() - 9 * 86_400_000]);
    raw.run("UPDATE named SET updated_at=?", [Date.now() - 9 * 86_400_000]);
  } finally { raw.close(); }
};
const count = (dir: string, table: string) => {
  const raw = new Database(join(dir, "outputs.db"));
  try { return (raw.query(`SELECT COUNT(*) AS n FROM ${table}`).get() as { n: number }).n; } finally { raw.close(); }
};

test("retention is off by default: a plain open leaves expired rows (round 2)", async () => {
  const dir = join(base, "noret");
  await seedOld(dir, 3);
  const s = open(dir);
  s.close();
  expect(count(dir, "outputs")).toBe(3);
  expect(count(dir, "named")).toBe(1);
});

test("hook-path openers call openStore() without retention; only the bridge store opts in (round 2)", async () => {
  const { readFileSync } = await import("node:fs");
  const src = (p: string) => readFileSync(join(ROOT, "plugin", "core", p), "utf8");
  for (const p of ["session-track.ts", "events/sandbox.ts", "script-sdk.ts"]) expect(src(p)).not.toContain("retention");
  expect(src("local-tools.ts")).toContain("openStore(undefined, { retention: true })");
  // the default store location (what hooks open) keeps expired rows
  const def = join(base, "cfg", "sandbox");
  await seedOld(def, 3);
  const st = openStore();
  st.close();
  expect(count(def, "outputs")).toBe(3);
});

test("retention:true removes expired rows, in bounded batches (round 2)", async () => {
  const dir = join(base, "ret");
  await seedOld(dir, 45);
  const probe = open(join(base, "probe"));
  void probe;
  // an interruption after one batch keeps that batch's deletions
  const s0 = openStore(dir);
  const r1 = s0.cleanup(Date.now(), { maxBatches: 1 });
  s0.close();
  expect(r1.removed).toBe(20);
  expect(count(dir, "outputs")).toBe(25);
  const s = openStore(dir, { retention: true });
  s.close();
  expect(count(dir, "outputs")).toBe(0);
  expect(count(dir, "chunks")).toBe(0);
  expect(count(dir, "named")).toBe(0);
});

test("a Date and a URL round-trip as their JSON strings (round 2)", async () => {
  const s = open();
  const d = new Date("2026-01-02T03:04:05.000Z");
  await s.saveNamed("/p", "d", { d, u: new URL("https://example.com/a") });
  expect(s.loadNamed("/p", "d")).toEqual({ d: d.toISOString(), u: "https://example.com/a" });
});

test("a secret-looking ancestor key masks deeper leaves (round 2)", async () => {
  const s = open();
  await s.saveNamed("/p", "deep", { password: { inner: "hunter2hunter2" }, api_key: { a: { b: "sk_live_abcdefghijklmnop" } }, list: ["fine"] });
  const out = JSON.stringify(s.loadNamed("/p", "deep"));
  expect(out).not.toContain("hunter2hunter2");
  expect(out).not.toContain("sk_live_abcdefghijklmnop");
  expect(out).toContain("fine");
});
