import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import { initTypeScript } from "../engine/typescript.ts";
import type { IndexJson } from "../engine/types.ts";
import { createUser, type AuthUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { hasGraph } from "../src/ingest-graph.ts";
import { deleteSubmission } from "../src/submissions.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const TS = join(import.meta.dir, "fixtures", "mini-ts");
const G_TABLES = ["g_file", "g_symbol", "g_edge", "g_route", "g_entity", "g_flow", "g_flow_step", "g_unresolved", "g_contract", "g_link"];

const dirs: string[] = [];
const tempDir = (prefix: string): string => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};

let his: IndexJson;
let ts: IndexJson;
let savedWorkdir: string | undefined;

async function indexOf(src: string): Promise<IndexJson> {
  const root = tempDir("ctxhub-ginfix-");
  cpSync(src, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  return (await buildIndex(root, {})).index;
}

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-gwork-");
  await initParser();
  await initTypeScript();
  his = await indexOf(HIS);
  ts = await indexOf(TS);
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
});

let db: Database;
let dataDir: string;
let user: AuthUser;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'Other', 'main')");
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = tempDir("ctxhub-gdata-");
});
afterEach(() => {
  for (const d of dirs.splice(0).filter((d) => d !== dataDir && !d.includes("ctxhub-gwork-") && !d.includes("ctxhub-ginfix-"))) rmSync(d, { recursive: true, force: true });
});
afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

const gz = (index: unknown) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
const submit = (index: IndexJson, project = "his") => ingestCodeIndex(db, dataDir, { user, project, indexGz: gz(index), summary: "s" });
const count = (sql: string, ...p: any[]) => (db.query(sql).get(...p) as { n: number }).n;
const rowsOf = (t: string) => count(`SELECT COUNT(*) n FROM ${t}`);
const links = () => db.query("SELECT match, confidence FROM g_link").all() as { match: string; confidence: string }[];

describe("graph ingest", () => {
  test("ingesting an index with a graph fills every g_ table", () => {
    const { id } = submit(his);
    const g = his.graph!;
    expect(count("SELECT COUNT(*) n FROM g_file WHERE submission_id = ?", id)).toBe(g.files.length);
    expect(count("SELECT COUNT(*) n FROM g_symbol WHERE submission_id = ?", id)).toBe(g.symbols.length);
    expect(count("SELECT COUNT(*) n FROM g_edge WHERE submission_id = ?", id)).toBe(g.edges.length);
    expect(count("SELECT COUNT(*) n FROM g_route WHERE submission_id = ?", id)).toBe(g.routes.length);
    expect(count("SELECT COUNT(*) n FROM g_entity WHERE submission_id = ?", id)).toBe(g.entities.length);
    expect(count("SELECT COUNT(*) n FROM g_flow WHERE submission_id = ?", id)).toBe(g.flows.length);
    expect(count("SELECT COUNT(*) n FROM g_flow_step WHERE submission_id = ?", id)).toBe(g.flows.reduce((n, f) => n + f.steps.length, 0));
    expect(count("SELECT COUNT(*) n FROM g_unresolved WHERE submission_id = ?", id)).toBe(g.unresolved.length);
    expect(count("SELECT COUNT(*) n FROM g_contract WHERE submission_id = ?", id)).toBe(g.contracts.length);
    expect(rowsOf("g_symbol_fts")).toBe(g.symbols.length);
    expect(g.symbols.length).toBeGreaterThan(0);
    expect(g.routes.length).toBeGreaterThan(0);
    expect(hasGraph(db, id)).toBe(true);
    const route = g.routes[0]!;
    const hit = db.query("SELECT rowid FROM g_symbol_fts WHERE g_symbol_fts MATCH ?").all(`"${route.path.replace(/[^A-Za-z0-9]+/g, " ").trim().split(" ")[0]}"`);
    expect(hit.length).toBeGreaterThan(0);
  });

  test("an index without a graph still ingests and hasGraph is false", () => {
    const { graph: _drop, ...plain } = his;
    const { id } = submit(plain as IndexJson);
    expect(count("SELECT COUNT(*) n FROM submissions WHERE id = ?", id)).toBe(1);
    expect(hasGraph(db, id)).toBe(false);
    for (const t of G_TABLES) expect(rowsOf(t)).toBe(0);
  });

  test("replacing a submission removes its old graph rows", () => {
    const first = submit(his);
    const second = submit({ ...his, commit: his.commit });
    expect(second.id).not.toBe(first.id);
    expect(count("SELECT COUNT(*) n FROM g_symbol WHERE submission_id = ?", first.id)).toBe(0);
    expect(count("SELECT COUNT(*) n FROM g_contract WHERE submission_id = ?", first.id)).toBe(0);
    expect(count("SELECT COUNT(*) n FROM g_symbol WHERE submission_id = ?", second.id)).toBe(his.graph!.symbols.length);
    expect(rowsOf("g_symbol_fts")).toBe(his.graph!.symbols.length);
  });

  test("deleting a submission removes its graph rows and its links", () => {
    const provider = submit(his);
    const consumer = submit(ts);
    expect(rowsOf("g_link")).toBeGreaterThan(0);
    deleteSubmission(db, dataDir, provider.id);
    expect(rowsOf("g_link")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM g_symbol WHERE submission_id = ?", provider.id)).toBe(0);
    expect(count("SELECT COUNT(*) n FROM g_symbol WHERE submission_id = ?", consumer.id)).toBe(ts.graph!.symbols.length);
    deleteSubmission(db, dataDir, consumer.id);
    for (const t of G_TABLES) expect(rowsOf(t)).toBe(0);
    expect(rowsOf("g_symbol_fts")).toBe(0);
  });

  test("the mini-ts consumer links to the mini-his provider with an exact match", () => {
    expect(ts.repo).not.toBe(his.repo);
    submit(his);
    submit(ts);
    const exact = db.query(
      `SELECT p.verb, p.path, c.symbol FROM g_link l JOIN g_contract p ON p.id = l.provider_contract_id
       JOIN g_contract c ON c.id = l.consumer_contract_id WHERE l.match = 'exact' AND l.confidence = 'high'`,
    ).all() as { verb: string; path: string; symbol: string }[];
    expect(exact.length).toBeGreaterThan(0);
    const consumers = new Set(ts.graph!.contracts.filter((c) => c.role === "consumer").map((c) => `${c.verb} ${c.path}`));
    for (const e of exact) expect(consumers.has(`${e.verb} ${e.path}`)).toBe(true);
  });

  test("a provider in another project is never linked", () => {
    submit(his, "other");
    submit(ts);
    expect(rowsOf("g_link")).toBe(0);
    submit(his);
    expect(rowsOf("g_link")).toBeGreaterThan(0);
    expect(count("SELECT COUNT(*) n FROM g_link l JOIN g_contract p ON p.id = l.provider_contract_id JOIN submissions s ON s.id = p.submission_id WHERE s.project_id != (SELECT id FROM projects WHERE slug = 'his')")).toBe(0);
  });

  test("a param segment links with match param when no exact provider exists", () => {
    const provider = (path: string): IndexJson => ({
      ...his, repo: "prov", graph: { ...his.graph!, contracts: [{ role: "provider", verb: "GET", path, symbol: "p#h" }] },
    });
    const consumer: IndexJson = { ...ts, graph: { ...ts.graph!, contracts: [{ role: "consumer", verb: "GET", path: "/api/kham/{}", symbol: "c.ts" }] } };
    submit(provider("/api/kham/5"));
    submit(consumer);
    expect(links()).toEqual([{ match: "param", confidence: "low" }]);
    submit({ ...provider("/api/kham/{}"), commit: his.commit });
    expect(links()).toEqual([{ match: "exact", confidence: "high" }]);
  });

  test("the old symbols and calls tables are unchanged by a graph ingest", () => {
    const { graph: _drop, ...plain } = his;
    const snap = (d: Database) =>
      JSON.stringify([d.query("SELECT * FROM symbols ORDER BY id").all(), d.query("SELECT * FROM calls ORDER BY id").all()]);
    submit(his);
    const withGraph = snap(db);

    const bare = openDb(":memory:");
    bare.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    createUser(bare, "hai", "dev");
    const u = bare.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
    ingestCodeIndex(bare, dataDir, { user: u, project: "his", indexGz: gz(plain), summary: "s" });
    expect(withGraph.length).toBeGreaterThan(10);
    expect(withGraph).toBe(snap(bare));
    expect(count("SELECT COUNT(*) n FROM symbols")).toBe(his.symbols.length);
  });
});
