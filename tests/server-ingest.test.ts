import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { openDb } from "../src/db";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest";
import type { IndexJson } from "../engine/types";

function makeIndex(over: Partial<IndexJson> = {}): IndexJson {
  const commit = over.commit ?? "a1";
  return {
    engine_version: SERVER_VERSION,
    repo: "his-server",
    branch: "main",
    commit,
    ancestors: [],
    indexed_at: "2026-10-27T00:00:00Z",
    conventions: "Dùng MediatR",
    files: [],
    features: [{ code: "KB01", module: "KB", name: "Khám bệnh", files: ["a.cs"] }],
    endpoints: [{ verb: "GET", route: `/api/${commit}`, controller: "KhamController", method: "Get", feature: "KB01", loc: { file: "a.cs", line: 3 } }],
    handlers: [{ request: "GetKham", handler: "GetKhamHandler", kind: "query", feature: "KB01", loc: { file: "h.cs", line: 1, end_line: 9 }, body: "return 1;" }],
    services: [{ class: "KhamService", deps: ["IRepo"], methods: ["Get"], module: "KB", loc: { file: "s.cs", line: 1 } }],
    entities: [{ table: "kham", module: "KB", props: [{ name: "Id", type: "int" }], loc: { file: "e.cs", line: 1 } }],
    migrations: [{ date: "2026-01-01", name: "init", statements: ["CREATE TABLE kham(id int)"], loc: { file: "m.sql", line: 1 } }],
    reports: [{ code: "R01", file: "r.frx" }],
    tests: [{ file: "t.cs", module: "KB" }],
    symbols: [{ id: `a.cs#Kham.Get_${commit}`, kind: "method", name: `Get_${commit}`, container: "Kham", signature: "int Get()", body: "{ return 1; }", attributes: [], loc: { file: "a.cs", line: 3, end_line: 5 } }],
    calls: [{ from: `a.cs#Kham.Get_${commit}`, to: "s.cs#KhamService.Get", resolution: "by-name" }],
    commits: [{ hash: commit, date: "2026-10-27", author: "dev", message: `commit ${commit}`, features: ["KB01"], jira: [], files: ["a.cs"] }],
    docs: [{ file: "docs/kham.md", heading: "Khám", text: `tài liệu ${commit}`, features: ["KB01"], loc: { file: "docs/kham.md", line: 1 } }],
    warnings: [{ file: "x.cs", reason: "parse_error" }],
    ...over,
  };
}

const gz = (index: unknown) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));

let db: Database;
let dataDir: string;
let user: AuthUser;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "ingest-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const ingest = (index: unknown, summary = "Tóm tắt", project = "his") =>
  ingestCodeIndex(db, dataDir, { user, project, indexGz: gz(index), summary });

const routes = () => (db.query("SELECT route FROM endpoints ORDER BY route").all() as { route: string }[]).map((r) => r.route);
const count = (sql: string) => (db.query(sql).get() as { n: number }).n;

async function expectHttp(fn: () => unknown, status: number, message: string): Promise<HttpError> {
  let err: unknown;
  try { await fn(); } catch (e) { err = e; }
  expect(err).toBeInstanceOf(HttpError);
  expect((err as HttpError).status).toBe(status);
  expect((err as HttpError).message).toBe(message);
  return err as HttpError;
}

function expectNothingStored() {
  expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
  expect(count("SELECT COUNT(*) n FROM repo_state")).toBe(0);
  expect(count("SELECT COUNT(*) n FROM chunks")).toBe(0);
  expect(count("SELECT COUNT(*) n FROM endpoints")).toBe(0);
  expect(existsSync(join(dataDir, "submissions"))).toBe(false);
}

describe("ingestCodeIndex ancestry", () => {
  test("first submission is replaced, stores rows, files and meta", async () => {
    const r = await ingest(makeIndex());
    expect(r.status).toBe("replaced");
    expect(r.warnings).toEqual(["x.cs: parse_error"]);
    expect(routes()).toEqual(["/api/a1"]);
    const sub = db.query("SELECT * FROM submissions WHERE id = ?").get(r.id) as any;
    expect(sub.kind).toBe("code-index");
    expect(sub.submitter_id).toBe(user.id);
    expect(sub.commit).toBe("a1");
    expect(sub.divergent).toBe(0);
    expect(sub.summary).toBe("Tóm tắt");
    expect(JSON.parse(sub.meta_json)).toEqual({ warnings: 1, conventions: "Dùng MediatR", indexed_at: "2026-10-27T00:00:00Z" });
    const dir = join(dataDir, "submissions", String(r.id));
    expect(existsSync(join(dir, "index.json.gz"))).toBe(true);
    expect(await Bun.file(join(dir, "summary.md")).text()).toBe("Tóm tắt");
    const state = db.query("SELECT * FROM repo_state").get() as any;
    expect(state.commit).toBe("a1");
    expect(state.submission_id).toBe(r.id);
    const rsk = db.query("SELECT repo_state_key k FROM symbols").get() as { k: string };
    expect(rsk.k).toMatch(/^\d+\|his-server\|main$/);
    for (const t of ["features", "handlers", "services", "entities", "migrations", "reports", "tests", "symbols", "calls", "commits"]) {
      expect(count(`SELECT COUNT(*) n FROM ${t}`)).toBe(1);
    }
    expect(count("SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH 'Get_a1'")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM features_fts WHERE features_fts MATCH 'kham'")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM commits_fts WHERE commits_fts MATCH 'a1'")).toBe(1);
  });

  test("descendant replaces data; resubmitting the ancestor is stale and changes nothing", async () => {
    await ingest(makeIndex());
    const b = await ingest(makeIndex({ commit: "b1", ancestors: ["a1"] }));
    expect(b.status).toBe("replaced");
    expect(routes()).toEqual(["/api/b1"]);
    expect(count("SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH 'Get_a1'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH 'Get_b1'")).toBe(1);

    const chunksBefore = count("SELECT COUNT(*) n FROM chunks");
    const a = await ingest(makeIndex());
    expect(a.status).toBe("stale");
    expect(routes()).toEqual(["/api/b1"]);
    expect(count("SELECT COUNT(*) n FROM symbols")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM chunks")).toBe(chunksBefore);
    expect((db.query("SELECT \"commit\" c, submission_id s FROM repo_state").get() as any)).toEqual({ c: "b1", s: b.id });
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(3);
  });

  test("unrelated history is replaced with divergent = 1", async () => {
    await ingest(makeIndex());
    await ingest(makeIndex({ commit: "b1", ancestors: ["a1"] }));
    const c = await ingest(makeIndex({ commit: "c1", ancestors: ["a1"] }));
    expect(c.status).toBe("divergent");
    expect(routes()).toEqual(["/api/c1"]);
    expect((db.query("SELECT divergent FROM submissions WHERE id = ?").get(c.id) as any).divergent).toBe(1);
    expect((db.query("SELECT \"commit\" c FROM repo_state").get() as any).c).toBe("c1");
  });

  test("same commit resubmitted is replaced, not divergent", async () => {
    await ingest(makeIndex());
    const again = await ingest(makeIndex({ endpoints: [] }));
    expect(again.status).toBe("replaced");
    expect(routes()).toEqual([]);
    expect((db.query("SELECT divergent FROM submissions WHERE id = ?").get(again.id) as any).divergent).toBe(0);
  });

  test("another branch keeps its own data", async () => {
    await ingest(makeIndex());
    await ingest(makeIndex({ branch: "dev", commit: "d1" }));
    expect(routes()).toEqual(["/api/a1", "/api/d1"]);
  });
});

describe("ingestCodeIndex chunks", () => {
  test("repo docs are replaced, summaries kept, stale inserts nothing", async () => {
    const a = await ingest(makeIndex(), "tóm tắt một");
    const b = await ingest(makeIndex({ commit: "b1", ancestors: ["a1"] }), "tóm tắt hai");
    const rows = db.query("SELECT submission_id s, origin, file, heading, line, text FROM chunks ORDER BY id").all() as any[];
    expect(rows).toEqual([
      { s: a.id, origin: "summary", file: "summary.md", heading: "", line: 1, text: "tóm tắt một" },
      { s: b.id, origin: "repo-doc", file: "docs/kham.md", heading: "Khám", line: 1, text: "tài liệu b1" },
      { s: b.id, origin: "summary", file: "summary.md", heading: "", line: 1, text: "tóm tắt hai" },
    ]);
    expect(count("SELECT COUNT(*) n FROM chunks_fts WHERE chunks_fts MATCH 'a1'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM chunks_fts WHERE chunks_fts MATCH 'b1'")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM chunks_fts")).toBe(3);

    await ingest(makeIndex(), "tóm tắt cũ");
    expect(count("SELECT COUNT(*) n FROM chunks")).toBe(3);
  });
});

describe("ingestCodeIndex rejections", () => {
  const SECRET = "supersecret123";
  const base = makeIndex();
  const cases: [string, Partial<IndexJson>, string?][] = [
    ["handler body", { handlers: [{ ...base.handlers[0]!, body: `var password = "${SECRET}";` }] }],
    ["symbol body", { symbols: [{ ...base.symbols[0]!, body: `{ password = "${SECRET}"; }` }] }],
    ["signature default", { symbols: [{ ...base.symbols[0]!, signature: `void Login(string password = "${SECRET}")` }] }],
    ["route", { endpoints: [{ ...base.endpoints[0]!, route: `/api/login?token=${SECRET}` }] }],
    ["commit message", { commits: [{ ...base.commits[0]!, message: `set password=${SECRET}` }] }],
    ["migration statement", { migrations: [{ ...base.migrations[0]!, statements: [`INSERT INTO cfg VALUES ('password=${SECRET}')`] }] }],
    ["doc text", { docs: [{ ...base.docs[0]!, text: `api_key: ${SECRET}` }] }],
    ["summary", {}, `Mật khẩu: password=${SECRET}`],
  ];
  for (const [field, over, summary] of cases) {
    test(`secret in ${field} → 422 secret_found, nothing stored`, async () => {
      const err = await expectHttp(() => ingest(makeIndex(over), summary), 422, "secret_found");
      expect(JSON.stringify({ ...err, message: err.message })).not.toContain(SECRET);
      expectNothingStored();
    });
  }

  test("redaction markers are not secrets", async () => {
    const r = await ingest(makeIndex({
      symbols: [{ ...base.symbols[0]!, body: "{\n/* [ctxhub: redacted password_assign] */\n}" }],
      docs: [{ ...base.docs[0]!, text: "[ctxhub: redacted password_assign]" }],
    }), "[ctxhub: redacted bearer]");
    expect(r.status).toBe("replaced");
  });

  test("engine major mismatch → 422 engine_version_mismatch", async () => {
    await expectHttp(() => ingest(makeIndex({ engine_version: "9.0.0" })), 422, "engine_version_mismatch");
    expectNothingStored();
  });

  test("unknown project → 404 project_not_found", async () => {
    await expectHttp(() => ingest(makeIndex(), "s", "nope"), 404, "project_not_found");
    expectNothingStored();
  });

  test("malformed gzip, JSON or header → 422 invalid_index", async () => {
    const call = (indexGz: Uint8Array) => ingestCodeIndex(db, dataDir, { user, project: "his", indexGz, summary: "" });
    await expectHttp(() => call(new TextEncoder().encode("not gzip")), 422, "invalid_index");
    await expectHttp(() => call(Bun.gzipSync(new TextEncoder().encode("{not json"))), 422, "invalid_index");
    for (const k of ["engine_version", "repo", "branch", "commit", "ancestors"] as const) {
      const idx: any = makeIndex();
      delete idx[k];
      await expectHttp(() => call(gz(idx)), 422, "invalid_index");
    }
    await expectHttp(() => call(gz(makeIndex({ ancestors: "a1" as any }))), 422, "invalid_index");
    await expectHttp(() => call(gz(makeIndex({ symbols: [{ name: "x" } as any] }))), 422, "invalid_index");
    expectNothingStored();
  });

  test("payload write failure rolls back everything; earlier data and ancestry stay intact", async () => {
    await ingest(makeIndex());
    const b = await ingest(makeIndex({ commit: "b1", ancestors: ["a1"] }));
    const blocker = join(dataDir, "blocker");
    writeFileSync(blocker, "a file, not a directory");
    let err: unknown;
    try {
      await ingestCodeIndex(db, blocker, { user, project: "his", indexGz: gz(makeIndex({ commit: "c1", ancestors: ["a1", "b1"] })), summary: "s" });
    } catch (e) { err = e; }
    expect(err).toBeDefined();

    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(2);
    expect(routes()).toEqual(["/api/b1"]);
    expect((db.query("SELECT name FROM symbols").all() as any[]).map((r) => r.name)).toEqual(["Get_b1"]);
    expect(count("SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH 'Get_b1'")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH 'Get_c1'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM commits_fts WHERE commits_fts MATCH 'b1'")).toBe(1);
    expect(db.query(`SELECT submission_id s, "commit" c, ancestors_json a FROM repo_state`).get())
      .toEqual({ s: b.id, c: "b1", a: '["a1"]' });
    expect(db.query("SELECT submission_id s, text FROM chunks WHERE origin = 'repo-doc'").all()).toEqual([{ s: b.id, text: "tài liệu b1" }]);
    expect(count("SELECT COUNT(*) n FROM chunks_fts WHERE chunks_fts MATCH 'b1'")).toBe(1);

    expect((await ingest(makeIndex())).status).toBe("stale");
  });

  test("a transaction failing after the payload was written removes the files", async () => {
    db.run("CREATE TRIGGER boom BEFORE INSERT ON repo_state BEGIN SELECT RAISE(ABORT, 'boom'); END");
    let err: unknown;
    try { await ingest(makeIndex()); } catch (e) { err = e; }
    expect(String(err)).toContain("boom");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM endpoints")).toBe(0);
    expect(existsSync(join(dataDir, "submissions", "1"))).toBe(false);
  });
});

describe("ingestCodeIndex pruning", () => {
  const submitMany = async (n: number) => {
    const ids: number[] = [];
    for (let i = 0; i < n; i++) ids.push((await ingest(makeIndex({ commit: `c${i}`, ancestors: i ? [`c${i - 1}`] : [] }))).id);
    return ids;
  };
  const pruned = () => db.query("SELECT id, payload_path p, payload_pruned x FROM submissions ORDER BY id").all() as any[];

  test("20 submissions keep every payload", async () => {
    await submitMany(20);
    expect(pruned().every((r) => r.x === 0 && r.p !== null)).toBe(true);
  });

  test("the 21st submission prunes the oldest payload only", async () => {
    const ids = await submitMany(21);
    const rows = pruned();
    expect(rows[0]).toEqual({ id: ids[0], p: null, x: 1 });
    expect(existsSync(join(dataDir, "submissions", String(ids[0])))).toBe(false);
    for (const r of rows.slice(1)) {
      expect(r.x).toBe(0);
      expect(existsSync(join(dataDir, "submissions", String(r.id), "index.json.gz"))).toBe(true);
    }
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(21);
  });
});

describe("ingestCodeIndex performance", () => {
  test("20,000 symbols + 20,000 calls ingest under 5000 ms", async () => {
    const symbols = Array.from({ length: 20000 }, (_, i) => ({
      id: `f${i % 690}.cs#C.M${i}`, kind: "method" as const, name: `M${i}`, container: "C",
      signature: `int M${i}(int a)`, body: `{ return a + ${i}; }`, attributes: ["HttpGet"], feature: "KB01", module: "KB",
      loc: { file: `f${i % 690}.cs`, line: i, end_line: i + 2 },
    }));
    const calls = symbols.map((s, i) => ({ from: s.id, to: symbols[(i + 1) % symbols.length]!.id, resolution: "by-name" as const }));
    const index = makeIndex({ symbols, calls });
    const t0 = performance.now();
    await ingest(index);
    await ingest({ ...index, commit: "b1", ancestors: ["a1"] });
    const ms = performance.now() - t0;
    console.log(`perf: two ingests of 20k symbols + 20k calls took ${ms.toFixed(0)} ms`);
    expect(ms).toBeLessThan(5000);
    expect(count("SELECT COUNT(*) n FROM symbols")).toBe(20000);
  }, 20000);
});
