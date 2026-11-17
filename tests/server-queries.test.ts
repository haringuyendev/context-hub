import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex, ingestDocument, ingestSessionNote, SERVER_VERSION } from "../src/ingest";
import {
  getFeature, getSource, getSymbol, impact, listFeatures, listProjects, logTool, search, timeline,
  type Empty, type Source,
} from "../src/queries";
import { SEARCH_MAX, searchLimit } from "../src/queries/search";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const SERVICE = "HIS.Server/Service/M02/M02F00720Service.cs";
const LOOP_CS = `namespace Web
{
    public class Loop
    {
        public void Ping()
        {
            Pong();
        }

        public void Pong()
        {
            Ping();
        }
    }
}
`;
const dirs: string[] = [];

function tempDir(prefix = "ctxhub-q-"): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}

async function git(cwd: string, ...args: string[]): Promise<void> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "ignore", stderr: "pipe" });
  const [err, code] = await Promise.all([new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
}

async function initRepo(dir: string, branch: string, repo: string, message: string): Promise<void> {
  await git(dir, "init", "-q", "-b", branch);
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  await git(dir, "config", "commit.gpgsign", "false");
  await git(dir, "remote", "add", "origin", `https://example.com/${repo}.git`);
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", message);
}

const gz = (index: IndexJson) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
const isEmpty = (r: unknown): r is Empty => !!r && typeof r === "object" && Array.isArray((r as Empty).items) && "reason" in r;
const expectEmpty = (r: unknown, reason: string) => {
  expect(isEmpty(r)).toBe(true);
  expect((r as Empty).items).toEqual([]);
  expect((r as Empty).reason).toBe(reason);
};
const hasSource = (x: { source: Source }) => typeof x.source.submission_id === "number" && x.source.submission_id > 0;
const qualified = (s: { container?: string | null; name: string }) => (s.container ? `${s.container}.${s.name}` : s.name);

let v1: IndexJson; // fixture, branch main, repo his-server
let v2: IndexJson; // same repo, next commit: Save() body changed
let web: IndexJson; // repo his-web, branch develop only, Ping <-> Pong cycle

function seedUser(db: Database, name: string, role: "ba" | "dev"): AuthUser {
  createUser(db, name, role);
  return db.query("SELECT id, name, role FROM users WHERE name = ?").get(name) as AuthUser;
}

beforeAll(async () => {
  delete process.env.CTXHUB_WORKDIR;
  const main = tempDir();
  cpSync(FIXTURE, main, { recursive: true });
  await initRepo(main, "main", "his-server", "feat(M02F00720): kê đơn");
  v1 = (await buildIndex(main, {})).index;
  const service = join(main, SERVICE);
  writeFileSync(service, readFileSync(service, "utf8").replace("_db.Add(entity);", "_db.Add(entity); // v2"));
  await git(main, "commit", "-q", "-am", "fix(M02F00720): v2");
  v2 = (await buildIndex(main, {})).index;

  const webDir = tempDir();
  mkdirSync(join(webDir, "Web"));
  writeFileSync(join(webDir, "Web", "Loop.cs"), LOOP_CS);
  await initRepo(webDir, "develop", "his-web", "chore: loop");
  web = (await buildIndex(webDir, {})).index;
});

afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("read queries on a hub with code index, document and note", () => {
  let db: Database;
  let dataDir: string;
  let codeSub: number;
  let noteSub: number;

  beforeAll(async () => {
    db = openDb(":memory:");
    dataDir = tempDir("ctxhub-qdata-");
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main'), ('empty', 'Trống', 'main')");
    const dev1 = seedUser(db, "dev1", "dev");
    const dev2 = seedUser(db, "dev2", "dev");
    const ba1 = seedUser(db, "ba1", "ba");
    codeSub = ingestCodeIndex(db, dataDir, { user: dev1, project: "his", indexGz: gz(v1), summary: "Thêm kê đơn M02F00720" }).id;
    ingestCodeIndex(db, dataDir, { user: dev2, project: "his", indexGz: gz(web), summary: "Vòng lặp" });
    const spec = new Uint8Array(readFileSync(join(import.meta.dir, "fixtures", "docs", "spec.md")));
    await ingestDocument(db, dataDir, { user: ba1, project: "his", filename: "spec.md", bytes: spec });
    noteSub = ingestSessionNote(db, dataDir, {
      user: dev1, project: "his", repo: v1.repo, branch: "main", commit: v1.commit,
      text: "Đã sửa M02F00720Service.Save để lưu Frequency",
    }).id;
  });

  describe("search", () => {
    test("Vietnamese phrase: a doc chunk comes first; every item cites a source", () => {
      const r = search(db, "chỉ định thuốc", { project: "his" });
      if (isEmpty(r)) throw new Error("expected results");
      expect(r[0].kind).toBe("doc");
      expect(r.every(hasSource)).toBe(true);
    });

    test("without diacritics still finds the doc", () => {
      const r = search(db, "chi dinh thuoc", { project: "his" });
      if (isEmpty(r)) throw new Error("expected results");
      expect(r.some((x) => x.kind === "doc")).toBe(true);
    });

    test("lower-case feature code finds the feature, boosted by +10", () => {
      const r = search(db, "m02f00720", { project: "his" });
      if (isEmpty(r)) throw new Error("expected results");
      const feature = r.find((x) => x.kind === "feature");
      expect(feature?.title).toContain("M02F00720");
      expect(feature!.score).toBeGreaterThan(10);
      expect(feature!.source).toMatchObject({ submission_id: codeSub, repo: v1.repo, branch: "main", commit: v1.commit, kind: "code" });
    });

    test("no match, no usable tokens, unknown project", () => {
      expectEmpty(search(db, "zzzz"), "no_match");
      expectEmpty(search(db, '  " ""  '), "no_match");
      expectEmpty(search(db, "thuốc", { project: "nope" }), "project_not_found");
    });

    test("quotes inside the query do not break FTS", () => {
      const r = search(db, 'chỉ "định" thu"ốc', { project: "his" });
      expect(isEmpty(r)).toBe(false);
    });

    test("kinds restrict results; limit caps them", () => {
      const commits = search(db, "M02F00720", { project: "his", kinds: ["commit"] });
      if (isEmpty(commits)) throw new Error("expected commits");
      expect(commits.every((x) => x.kind === "commit" && x.source.kind === "commit")).toBe(true);
      const notes = search(db, "Frequency", { project: "his", kinds: ["note"] });
      if (isEmpty(notes)) throw new Error("expected notes");
      expect(notes.map((x) => x.source.submission_id)).toContain(noteSub);
      const one = search(db, "M02F00720", { project: "his", limit: 1 });
      expect(isEmpty(one) ? 0 : one.length).toBe(1);
    });

    test("a limit above the cap is brought down to the cap, so one search cannot flood the agent", () => {
      expect(searchLimit(undefined)).toBe(20);
      expect(searchLimit(5)).toBe(5);
      expect(searchLimit(100)).toBe(SEARCH_MAX);
      expect(SEARCH_MAX).toBe(20);
      const many = search(db, "a e i o u n t M02F00720 thuốc", { limit: 1000 });
      expect(isEmpty(many) ? 0 : many.length).toBeLessThanOrEqual(SEARCH_MAX);
    });
  });

  describe("getFeature", () => {
    test("M02F00720: endpoints and docs, every element has a source", () => {
      const r = getFeature(db, "his", "M02F00720");
      if (isEmpty(r)) throw new Error("expected feature");
      expect(r.feature.code).toBe("M02F00720");
      expect(r.endpoints.length).toBeGreaterThanOrEqual(1);
      expect(r.docs.length).toBeGreaterThanOrEqual(1);
      const lists = [r.endpoints, r.handlers, r.services, r.entities, r.migrations, r.tests, r.reports, r.docs, r.commits];
      for (const list of lists) expect((list as { source: Source }[]).every(hasSource)).toBe(true);
      expect(r.sources.every((s) => typeof s.submission_id === "number")).toBe(true);
      expect(r.endpoints[0]).toMatchObject({ repo: v1.repo, branch: "main" });
    });

    test("lower-case code is accepted", () => {
      expect(isEmpty(getFeature(db, "his", "m02f00720"))).toBe(false);
    });

    test("unknown feature, project without code index, unknown project", () => {
      expectEmpty(getFeature(db, "his", "X99F00000"), "feature_not_found");
      expectEmpty(getFeature(db, "empty", "M02F00720"), "no_index");
      expectEmpty(getFeature(db, "nope", "M02F00720"), "project_not_found");
    });
  });

  describe("getSymbol", () => {
    test("two symbols named CUPrescription: ambiguous with candidates", () => {
      const r = getSymbol(db, "his", "CUPrescription");
      if (!("candidates" in r)) throw new Error("expected ambiguous");
      expect(r.reason).toBe("ambiguous");
      expect(r.candidates.map(qualified).sort()).toEqual(["M02F00720Commands.CUPrescription", "M02F00720Controller.CUPrescription"]);
      expect(r.candidates.every(hasSource)).toBe(true);
    });

    test("CUPrescription request: callers contain the controller method", () => {
      const r = getSymbol(db, "his", "M02F00720Commands.CUPrescription");
      if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
      expect(r.callers.map(qualified)).toContain("M02F00720Controller.CUPrescription");
      expect(r.feature).toBe("M02F00720");
      expect(r.source).toMatchObject({ submission_id: codeSub, kind: "code", line: r.symbol.source.line });
    });

    test("Class.Method: callers and callees", () => {
      const r = getSymbol(db, "his", "CUPrescriptionHandler.Handle");
      if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
      expect(r.callees.map(qualified).sort()).toEqual(["IM02F00720Service.Save", "M02F00720Service.Save"]);
    });

    test("repo without the default branch falls back to its latest branch, labelled", () => {
      const r = getSymbol(db, "his", "Loop.Ping");
      if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
      expect(r.symbol).toMatchObject({ repo: web.repo, branch: "develop" });
      expect(r.source).toMatchObject({ repo: web.repo, branch: "develop" });
    });

    test("unknown symbol, project without index", () => {
      expectEmpty(getSymbol(db, "his", "Nope"), "symbol_not_found");
      expectEmpty(getSymbol(db, "empty", "Ping"), "no_index");
    });
  });

  describe("impact", () => {
    test("M02F00720Service: level 0 holds its members, callers follow", () => {
      const r = impact(db, "his", "M02F00720Service");
      if (isEmpty(r)) throw new Error("expected impact");
      expect(r.resolution).toBe("by-name");
      expect(r.levels[0].symbols.length).toBeGreaterThanOrEqual(1);
      expect(r.levels[0].features).toContain("M02F00720");
      expect(r.levels[1].symbols.map(qualified)).toContain("M02F00720Commands.CUPrescriptionHandler.Handle");
    });

    test("controller method lists its endpoint", () => {
      const r = impact(db, "his", "M02F00720Controller.CUPrescription");
      if (isEmpty(r)) throw new Error("expected impact");
      expect(r.levels[0].endpoints.map((e) => e.route)).toEqual(["api/M02F00720/CUPrescription"]);
      expect(r.levels[0].endpoints.every(hasSource)).toBe(true);
    });

    test("crosses MediatR: service and its interface reach the controller endpoint", () => {
      for (const target of ["M02F00720Service", "IM02F00720Service"]) {
        const r = impact(db, "his", target);
        if (isEmpty(r)) throw new Error("expected impact");
        const endpoints = r.levels.flatMap((l) => l.endpoints.map((e) => `${e.verb} ${e.route}`));
        expect(endpoints).toContain("POST api/M02F00720/CUPrescription");
        expect(r.levels.flatMap((l) => l.symbols.map(qualified))).toContain("M02F00720Controller.CUPrescription");
      }
    });

    test("a call cycle terminates", () => {
      const r = impact(db, "his", "Ping", undefined, 10);
      if (isEmpty(r)) throw new Error("expected impact");
      expect(r.levels.map((l) => l.symbols.map((s) => s.name))).toEqual([["Ping"], ["Pong"]]);
    });

    test("unknown target", () => {
      expectEmpty(impact(db, "his", "Nope"), "symbol_not_found");
    });
  });

  describe("timeline", () => {
    test("dev1 has 2 submissions, newest first, with summary and features", () => {
      const r = timeline(db, "his", { author: "dev1" });
      if (isEmpty(r)) throw new Error("expected timeline");
      expect(r.submissions.length).toBe(2);
      expect(r.submissions.map((s) => s.kind)).toEqual(["session-note", "code-index"]);
      expect(r.submissions[0].summary).toContain("Frequency");
      expect(r.submissions[0].features).toEqual(["M02F00720"]);
      expect(r.submissions.every(hasSource)).toBe(true);
    });

    test("git author matches case-insensitively by substring", () => {
      const r = timeline(db, "his", { author: "test" });
      if (isEmpty(r)) throw new Error("expected timeline");
      expect(r.submissions).toEqual([]);
      expect(r.commits.length).toBeGreaterThanOrEqual(1);
      expect(r.commits.every(hasSource)).toBe(true);
    });

    test("feature and since filters", () => {
      const r = timeline(db, "his", { feature: "m02f00720" });
      if (isEmpty(r)) throw new Error("expected timeline");
      expect(r.submissions.map((s) => s.kind).sort()).toEqual(["code-index", "document", "session-note"]);
      expect(r.commits.every((c) => c.features.includes("M02F00720"))).toBe(true);
      expectEmpty(timeline(db, "his", { since: "2999-01-01" }), "no_match");
      expectEmpty(timeline(db, "nope", {}), "project_not_found");
    });

    test("since = today midnight UTC keeps today's submissions and commits; garbage is invalid_since", () => {
      const today = new Date().toISOString().slice(0, 10);
      const r = timeline(db, "his", { since: `${today}T00:00:00Z` });
      if (isEmpty(r)) throw new Error("expected timeline");
      expect(r.submissions.length).toBe(4);
      expect(r.commits.length).toBeGreaterThanOrEqual(1);
      let err: unknown;
      try { timeline(db, "his", { since: "hôm qua" }); } catch (e) { err = e; }
      expect(err).toBeInstanceOf(HttpError);
      expect((err as HttpError).status).toBe(422);
      expect((err as HttpError).message).toBe("invalid_since");
    });
  });

  test("listProjects: repos with commit, submitter, divergent, warnings", () => {
    const projects = listProjects(db);
    const his = projects.find((p) => p.slug === "his")!;
    expect(his.repos.map((r) => `${r.repo}@${r.branch}`).sort()).toEqual([`${v1.repo}@main`, `${web.repo}@develop`]);
    expect(his.repos.find((r) => r.repo === v1.repo)).toMatchObject({
      commit: v1.commit, submitter: "dev1", divergent: false, warnings: 0, submission_id: codeSub,
      source: { submission_id: codeSub, repo: v1.repo, branch: "main", commit: v1.commit, file: "summary.md", line: 1, kind: "note" },
    });
    expect(his.repos.every(hasSource)).toBe(true);
    expect(projects.find((p) => p.slug === "empty")!.repos).toEqual([]);
  });

  test("listFeatures: counts, module and query filters", () => {
    const all = listFeatures(db, "his");
    if (isEmpty(all)) throw new Error("expected features");
    const m02 = all.find((f) => f.code === "M02F00720")!;
    expect(m02.counts).toMatchObject({ endpoints: 2, handlers: 2, entities: 1 });
    expect(m02.counts.docs).toBeGreaterThanOrEqual(1);
    expect(all.every(hasSource)).toBe(true);
    const iam = listFeatures(db, "his", { module: "IAM" });
    expect(isEmpty(iam) ? [] : iam.map((f) => f.code)).toEqual(["IAMF40030"]);
    const byName = listFeatures(db, "his", { query: "chi dinh" });
    expect(isEmpty(byName) ? [] : byName.map((f) => f.code)).toEqual(["M02F00720"]);
    expectEmpty(listFeatures(db, "his", { query: "zzzz" }), "no_match");
    expectEmpty(listFeatures(db, "empty"), "no_index");
  });

  describe("getSource", () => {
    test("code: the symbol body at file:line", () => {
      const r = getSymbol(db, "his", "M02F00720Service.Save");
      if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
      const src = getSource(db, dataDir, r.source);
      if (isEmpty(src)) throw new Error("expected text");
      expect(src.text).toContain("_db.Add(entity);");
      expect(src.meta).toMatchObject({ submission_id: codeSub, current: true });
    });

    test("doc and note: the chunk text", () => {
      const docs = search(db, "cảnh báo tương tác", { project: "his", kinds: ["doc"] });
      if (isEmpty(docs)) throw new Error("expected doc");
      const doc = getSource(db, dataDir, docs[0].source);
      expect(isEmpty(doc) ? "" : doc.text).toContain("cảnh báo tương tác");
      const note = getSource(db, dataDir, { submission_id: noteSub, file: "note.md", line: 1, kind: "note" });
      expect(isEmpty(note) ? "" : note.text).toContain("Frequency");
    });

    test("commit: message and files", () => {
      const commits = search(db, "kê đơn", { project: "his", kinds: ["commit"] });
      if (isEmpty(commits)) throw new Error("expected commit");
      const src = getSource(db, dataDir, commits[0].source);
      if (isEmpty(src)) throw new Error("expected text");
      expect(src.text).toContain("feat(M02F00720): kê đơn");
      expect(src.text).toContain(SERVICE);
    });

    test("report and test files resolve to their path and row", () => {
      const at = { submission_id: codeSub, repo: v1.repo, branch: "main", commit: v1.commit, kind: "code" as const };
      const report = getSource(db, dataDir, { ...at, file: "REPORT/R04R90001.repx" });
      if (isEmpty(report)) throw new Error("expected report");
      expect(report.text).toBe("REPORT/R04R90001.repx");
      expect(report.meta.row).toMatchObject({ code: "R04R90001", file: "REPORT/R04R90001.repx" });
      const testFile = getSource(db, dataDir, { ...at, file: "HIS.Tests/M02/PrescriptionTests.cs" });
      if (isEmpty(testFile)) throw new Error("expected test file");
      expect(testFile.meta.row).toMatchObject({ file: "HIS.Tests/M02/PrescriptionTests.cs", module: "M02" });
    });

    test("unknown submission", () => {
      expectEmpty(getSource(db, dataDir, { submission_id: 9999, file: "x", kind: "code" }), "no_match");
    });
  });

  test("logTool records one row", () => {
    const user = db.query("SELECT id FROM users WHERE name = 'ba1'").get() as { id: number };
    logTool(db, user.id, "search", { query: "thuốc" }, 3);
    expect(db.query("SELECT tool, args_json, result_count FROM tool_log").all()).toEqual([
      { tool: "search", args_json: JSON.stringify({ query: "thuốc" }), result_count: 3 },
    ]);
  });
});

describe("superseded and pruned sources", () => {
  test("old submission is read from its payload until pruned", () => {
    const db = openDb(":memory:");
    const dataDir = tempDir("ctxhub-qprune-");
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    const dev1 = seedUser(db, "dev1", "dev");
    const submit = (index: IndexJson) => ingestCodeIndex(db, dataDir, { user: dev1, project: "his", indexGz: gz(index), summary: "s" });
    const first = submit(v1).id;
    const before = getSymbol(db, "his", "M02F00720Service.Save");
    if (isEmpty(before) || "candidates" in before) throw new Error("expected one symbol");
    const repoDocs = search(db, "bác sĩ nội trú", { project: "his", kinds: ["doc"] });
    if (isEmpty(repoDocs)) throw new Error("expected repo doc");
    expect(repoDocs[0].source.submission_id).toBe(first);

    expect(submit(v2).status).toBe("replaced");
    const old = getSource(db, dataDir, before.source);
    if (isEmpty(old)) throw new Error("expected payload text");
    expect(old.text).toContain("_db.Add(entity);");
    expect(old.text).not.toContain("// v2");
    expect(old.meta).toMatchObject({ submission_id: first, current: false });
    const oldDoc = getSource(db, dataDir, repoDocs[0].source);
    expect(isEmpty(oldDoc) ? "" : oldDoc.text).toContain("nội trú");
    const now = getSymbol(db, "his", "M02F00720Service.Save");
    if (isEmpty(now) || "candidates" in now) throw new Error("expected one symbol");
    expect((getSource(db, dataDir, now.source) as { text: string }).text).toContain("// v2");

    for (let i = 0; i < 20; i++) submit(v2);
    expectEmpty(getSource(db, dataDir, before.source), "source_pruned");
  });
});

/** A hand-made index for scale and precision cases; it still goes through `ingestCodeIndex`. */
function syntheticIndex(over: Partial<IndexJson>): IndexJson {
  return {
    engine_version: SERVER_VERSION, repo: "synthetic", branch: "main", commit: "c1", ancestors: [],
    indexed_at: "2026-10-27T00:00:00Z", conventions: "his-server", files: [],
    features: [], endpoints: [], handlers: [], services: [], entities: [], migrations: [], reports: [], tests: [],
    symbols: [], calls: [], commits: [], docs: [], warnings: [],
    ...over,
  };
}

function ingestSynthetic(index: IndexJson): { db: Database; dataDir: string } {
  const db = openDb(":memory:");
  const dataDir = tempDir("ctxhub-qsyn-");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('syn', 'Synthetic', 'main')");
  ingestCodeIndex(db, dataDir, { user: seedUser(db, "dev1", "dev"), project: "syn", indexGz: gz(index), summary: "s" });
  return { db, dataDir };
}

describe("entity linkage", () => {
  test("whole-word match: Order is not linked from a body that only says OrderBy", () => {
    const loc = (file: string) => ({ file, line: 1 });
    const { db } = ingestSynthetic(syntheticIndex({
      features: [{ code: "A01F00001", module: "A01", files: ["a.cs"] }],
      entities: [
        { table: "Order", module: "A01", props: [], loc: loc("Order.cs") },
        { table: "Prescription", module: "A01", props: [], loc: loc("Prescription.cs") },
      ],
      migrations: [
        { date: "20260101", name: "orderby", statements: ["ALTER TABLE OrderBy ADD X INT"], loc: loc("1.sql") },
        { date: "20260102", name: "rx", statements: ["ALTER TABLE Prescription ADD X INT"], loc: loc("2.sql") },
      ],
      symbols: [{
        id: "a.cs#A.Run", kind: "method", name: "Run", container: "A", signature: "void Run()", attributes: [],
        body: "{ rows.OrderBy(x => x.Id); db.Add(new Prescription()); }", feature: "A01F00001", loc: loc("a.cs"),
      }],
    }));
    const r = getFeature(db, "syn", "A01F00001");
    if (isEmpty(r)) throw new Error("expected feature");
    expect(r.entities.map((e) => e.table)).toEqual(["Prescription"]);
    expect(r.migrations.map((m) => m.name)).toEqual(["rx"]);
    const list = listFeatures(db, "syn");
    expect(isEmpty(list) ? -1 : list[0].counts.entities).toBe(1);
  });

  test("scale: 300 features, 300 entities, 20 000 symbols", () => {
    const code = (i: number) => `M01F${String(i).padStart(5, "0")}`;
    const loc = (file: string, line = 1) => ({ file, line });
    const F = 300, E = 300, S = 20_000;
    const features = Array.from({ length: F }, (_, i) => ({ code: code(i), module: "M01", name: `Chức năng ${i}`, files: [`f${i}.cs`] }));
    const entities = Array.from({ length: E }, (_, i) => ({ table: `Tbl${i}`, module: "M01", props: [], loc: loc(`e${i}.cs`) }));
    const symbols = Array.from({ length: S }, (_, i) => {
      const tables = Array.from({ length: 1 + (i % 3) }, (_, k) => `Tbl${(i * 7 + k * 31) % E}`);
      return {
        id: `s${i}.cs#C${i}.Run`, kind: "method" as const, name: "Run", container: `C${i}`, signature: "void Run()", attributes: [],
        body: `{ ${tables.map((t) => `db.Set<${t}>().Add(x);`).join(" ")} }`, feature: code(i % F), loc: loc(`s${i}.cs`, 3),
      };
    });
    const endpoints = features.map((f, i) => ({
      verb: "GET", route: `api/${f.code}/Get`, controller: `${f.code}Controller`, method: "Get", feature: f.code, loc: loc(`f${i}.cs`),
    }));
    const docs = features.map((f, i) => ({ file: `docs/${f.code}.md`, heading: f.code, text: `Tài liệu ${f.code}`, features: [f.code], loc: loc(`docs/${f.code}.md`, i + 1) }));
    const { db } = ingestSynthetic(syntheticIndex({ features, entities, symbols, endpoints, docs }));

    let started = performance.now();
    const list = listFeatures(db, "syn");
    const listMs = performance.now() - started;
    if (isEmpty(list)) throw new Error("expected features");
    expect(list.length).toBe(F);
    expect(list[0].counts).toMatchObject({ endpoints: 1, docs: 1 });
    expect(list[0].counts.entities).toBeGreaterThan(0);

    started = performance.now();
    const one = getFeature(db, "syn", code(7));
    const oneMs = performance.now() - started;
    if (isEmpty(one)) throw new Error("expected feature");
    expect(one.entities.length).toBeGreaterThan(0);
    console.log(`perf: listFeatures ${Math.round(listMs)} ms, getFeature ${Math.round(oneMs)} ms`);
    expect(listMs).toBeLessThan(2000);
    expect(oneMs).toBeLessThan(500);
  }, 60_000);
});

describe("empty hub", () => {
  test("no projects, nothing to search", () => {
    const db = openDb(":memory:");
    expect(listProjects(db)).toEqual([]);
    expectEmpty(search(db, "thuốc"), "no_match");
    expectEmpty(timeline(db, "his", {}), "project_not_found");
  });
});
