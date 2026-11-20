import { afterEach, beforeEach, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";

const ROOT = join(import.meta.dir, "..");
let base: string, prevCfg: string | undefined;
let stores: OutputStore[] = [];
const open = (dir = join(base, "sandbox")) => {
  const s = openStore(dir);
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
