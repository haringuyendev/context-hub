import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import { initTypeScript } from "../engine/typescript.ts";
import type { IndexJson } from "../engine/types.ts";
import { HttpError, authenticate, createUser, type AuthUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { decodeCursor } from "../src/reply.ts";
import { MODE_BYTES, hubTool, type HubArgs } from "../src/hub-tool.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { syntheticGraph, syntheticHub } from "./hub-synthetic.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const dirs: string[] = [];
const tempDir = (prefix: string): string => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};
const bytes = (v: unknown): number => Buffer.byteLength(JSON.stringify(v));

let his: IndexJson;
let savedWorkdir: string | undefined;
let db: Database;
let dataDir: string;
let dev: AuthUser;

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-owork-");
  await initParser();
  await initTypeScript();
  const root = tempDir("ctxhub-ofix-");
  cpSync(HIS, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  his = (await buildIndex(root, {})).index;
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

const load = (withGraph: boolean, commits?: IndexJson["commits"]) => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  dev = authenticate(db, createUser(db, "hai", "dev").token)!;
  dataDir = tempDir("ctxhub-odata-");
  const { graph, ...bare } = his;
  const index = { ...(withGraph ? his : bare), ...(commits ? { commits } : {}) };
  ingestCodeIndex(db, dataDir, { user: dev, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...index, repo: "his-server", branch: "main", commit: "abc1234", ancestors: [] }))), summary: "s" });
};
beforeEach(() => load(true));
const hub = (args: HubArgs): any => hubTool(db, dataDir, dev, { project: "his", ...args });

describe("hub mode feature", () => {
  test("a feature code gives endpoints with source, callees of Handle, by-name tables, files and staleness", () => {
    const r = hub({ mode: "feature", q: "M02F00720" });
    expect(r.feature.code).toBe("M02F00720");
    expect(r.endpoints.length).toBeGreaterThan(0);
    for (const e of r.endpoints) {
      expect(e.method).toBeTruthy();
      expect(e.path).toBeTruthy();
      expect(e.source).toContain("his-server");
    }
    const withHandler = r.endpoints.find((e: any) => e.handler?.includes("Handler"));
    expect(withHandler).toBeDefined();
    expect(r.callees.map((c: any) => c.name)).toEqual(expect.arrayContaining(["M02F00720Service.Save", "IM02F00720Service.Save"]));
    expect(r.callees_skipped).toBeUndefined();
    expect(r.flows.length).toBeGreaterThan(0);
    expect(r.flows.some((fl: any) => fl.steps.some((st: any) => st.name === "Save"))).toBe(true);
    for (const c of r.callees) expect(c.source).toContain("his-server");
    expect(r.tables.length).toBeGreaterThan(0);
    for (const t of r.tables) expect(t.resolution).toBe("by-name");
    expect(r.files.length).toBeGreaterThan(0);
    expect(r.files.length).toBeLessThanOrEqual(5);
    expect(r.graph).toBeUndefined();
    expect(r.staleness).toBe("unknown");
    expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.feature);
    expect(MODE_BYTES.feature).toBe(4096);
  });

  test("the code is accepted in lower case", () => {
    expect(hub({ mode: "feature", q: "m02f00720" }).feature.code).toBe("M02F00720");
  });

  test("a name that matches several features returns candidates, not a pick", () => {
    const s = syntheticHub({ features: 3 });
    const r = hubTool(s.db, s.dataDir, s.user, { mode: "feature", q: "Tính năng", project: "syn" }) as any;
    expect(r.reason).toBe("ambiguous");
    expect(r.candidates.map((c: any) => c.code)).toEqual(["M01F00001", "M01F00002", "M01F00003"]);
    expect(r.feature).toBeUndefined();
  });

  test("an unknown feature is an empty answer with staleness", () => {
    const r = hub({ mode: "feature", q: "M99F99999" });
    expect(r.reason).toBe("no_match");
    expect(r.staleness).toBe("unknown");
  });

  const ingestAs = (indexes: [string, any][]) => {
    db = openDb(":memory:");
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    dev = authenticate(db, createUser(db, "hai", "dev").token)!;
    dataDir = tempDir("ctxhub-odata-");
    for (const [repo, index] of indexes) {
      ingestCodeIndex(db, dataDir, { user: dev, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...index, repo, branch: "main", commit: "abc1234", ancestors: [] }))), summary: "s" });
    }
  };

  test("a handler name shared by two repos resolves per endpoint repo, not silently to nothing", () => {
    ingestAs([["his-server", his], ["his-server-2", his]]);
    const r = hub({ mode: "feature", q: "M02F00720" });
    expect(r.callees_skipped).toBeUndefined();
    expect(r.callees.map((c: any) => c.name)).toContain("M02F00720Service.Save");
  });

  test("a handler that cannot be told apart inside its repo is skipped and the answer says so", () => {
    const dupIndex = structuredClone(his);
    const dup = dupIndex.symbols.filter((s) => s.id.includes("CUPrescriptionHandler"));
    dupIndex.symbols.push(...dup.map((s) => ({ ...s, id: "Other/Dup.cs#" + s.id.split("#")[1], loc: { ...s.loc, file: "Other/Dup.cs" } })));
    ingestAs([["his-server", dupIndex]]);
    const r = hub({ mode: "feature", q: "M02F00720" });
    expect(r.callees_skipped).toBeGreaterThan(0);
    expect(r.epistemic).toEqual({ bound: "lower", reasons: ["ambiguous"] });
  });

  test("a repo without a graph says graph absent", () => {
    load(false);
    const r = hub({ mode: "feature", q: "M02F00720" });
    expect(r.feature.code).toBe("M02F00720");
    expect(r.graph).toBe("absent");
    expect(r.endpoints.length).toBeGreaterThan(0);
  });

  test("a feature with 300 endpoints stays within 4096 bytes and more continues without repeats", () => {
    const s = syntheticHub({ features: 1, endpointsPerFeature: 300 });
    const seen: string[] = [];
    let args: HubArgs = { mode: "feature", q: "M01F00001", project: "syn" };
    let pages = 0;
    for (;;) {
      const r = hubTool(s.db, s.dataDir, s.user, args) as any;
      expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.feature);
      seen.push(...r.endpoints.map((e: any) => e.path));
      pages++;
      if (!r.more) break;
      expect(pages).toBeLessThan(100);
      expect(r.more.tool).toBe("hub");
      args = r.more.args as HubArgs;
    }
    expect(pages).toBeGreaterThan(1);
    expect(seen.length).toBe(300);
    expect(new Set(seen).size).toBe(300);
  });

  test("a hub with two projects needs project: 422", () => {
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'Other', 'main')");
    let err: unknown;
    try {
      hubTool(db, dataDir, dev, { mode: "feature", q: "M02F00720" });
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(HttpError);
    expect((err as HttpError).status).toBe(422);
    expect((err as HttpError).message).toBe("missing_field:project");
  });
});

// ---- mode overview ----
const SERVICE = "HIS.Server/Service/M02/M02F00720Service.cs";
const COMMANDS = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";
const seven = Array.from({ length: 7 }, (_, i) => ({
  hash: `c${i}0000000`, date: `2026-11-0${i + 1}T10:00:00+07:00`, author: "hai", message: `sửa Save lần ${i}`, files: [SERVICE], features: [], jira: [],
}));
const withCommits = () => load(true, seven);

describe("hub mode overview", () => {
  test("MODE_BYTES.overview is 4096", () => {
    expect(MODE_BYTES.overview).toBe(4096);
  });

  test("a symbol gives callers, full-depth impact with risk, flows, routes, last 5 changes, feature and staleness in one answer", () => {
    withCommits();
    const r = hub({ mode: "overview", q: "M02F00720Service.Save", head: "abc1234" });
    expect(r.target).toMatchObject({ kind: "symbol", name: "Save", file: SERVICE, line: 17 });
    expect(r.callers.map((c: any) => c.name)).toEqual(["Handle"]);
    expect(r.callers[0].at).toContain("his-server");
    expect(r.callers[0].ref).toBeTruthy();
    expect(r.depth1.map((c: any) => c.name)).toEqual(["Handle"]);
    expect(r.counts).toEqual([1, 1]);
    expect(r.risk).toBe("low");
    expect(r.routes).toContainEqual({ verb: "POST", path: "/api/m02f00720/cuprescription", repo: "his-server" });
    expect(r.target.at).toContain("his-server");
    expect(r.target.ref).toBeTruthy();
    expect(r.flows.length).toBe(2);
    expect(r.epistemic.bound).toBe("lower");
    expect(r.changes.length).toBe(5);
    for (const c of r.changes) expect(Object.keys(c).sort()).toEqual(["commit", "date", "message", "source"].sort());
    expect(r.features).toEqual(["M02F00720"]);
    expect(r.staleness).toBe("current");
    expect(r.more).toBeUndefined();
    expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.overview);
  });

  test("a controller action gives its route", () => {
    const r = hub({ mode: "overview", q: "M02F00720Controller.CUPrescription" });
    expect(r.routes).toEqual([{ verb: "POST", path: "/api/m02f00720/cuprescription", repo: "his-server" }]);
    expect(r.depth1).toEqual([]);
    expect(r.counts).toEqual([0]);
  });

  test("overview and mode impact agree on risk, counts, flows and routes", () => {
    for (const q of ["M02F00720Service.Save", "CUPrescriptionHandler.Handle", "M02F00720Controller.CUPrescription"]) {
      const o = hub({ mode: "overview", q });
      const i = hub({ mode: "impact", q });
      expect({ q, risk: o.risk }).toEqual({ q, risk: i.risk });
      expect(o.counts).toEqual(i.counts);
      expect(o.flows).toEqual(i.flows);
      expect(o.routes).toEqual(i.routes);
    }
  });

  test("staleness is unknown without head", () => {
    expect(hub({ mode: "overview", q: "M02F00720Service.Save" }).staleness).toBe("unknown");
  });

  test("a file path gives the file history and the impact of up to 3 of its symbols", () => {
    withCommits();
    const r = hub({ mode: "overview", q: SERVICE });
    expect(r.target).toMatchObject({ kind: "file", file: SERVICE, repo: "his-server" });
    expect(r.changes.length).toBe(5);
    expect(r.features).toEqual(["M02F00720"]);
    expect(Array.isArray(r.notes)).toBe(true);
    expect(Array.isArray(r.knowledge)).toBe(true);
    expect(r.impacts.length).toBeGreaterThan(0);
    expect(r.impacts.length).toBeLessThanOrEqual(3);
    const save = r.impacts.find((i: any) => i.symbol === "M02F00720Service.Save");
    expect(save).toBeDefined();
    expect(save.risk).toBe("low");
    expect(save.depth1.map((d: any) => d.name)).toEqual(["Handle"]);
    expect(r.impacts.some((i: any) => i.symbol.endsWith(".Save") || i.symbol.includes("Service"))).toBe(true);
    expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.overview);
  });

  test("path:line inside a method gives that method", () => {
    const r = hub({ mode: "overview", q: `${SERVICE}:18` });
    expect(r.target).toMatchObject({ kind: "symbol", name: "Save", file: SERVICE, line: 17 });
    expect(r.callers.map((c: any) => c.name)).toEqual(["Handle"]);
  });

  test("path:line picks the innermost symbol (Handle, not its class)", () => {
    const r = hub({ mode: "overview", q: `${COMMANDS}:22` });
    expect(r.target).toMatchObject({ kind: "symbol", name: "Handle", file: COMMANDS, line: 20 });
    expect(r.callees.map((c: any) => c.name)).toEqual(["Save", "Save"]);
  });

  test("a line outside every symbol says why", () => {
    const r = hub({ mode: "overview", q: `${SERVICE}:1` });
    expect(r.reason).toBe("no_symbol_at_line");
    expect(r.target).toMatchObject({ kind: "file", file: SERVICE, line: 1 });
    expect(r.staleness).toBeDefined();
    expect(r.target.name).toBeUndefined();
  });

  test("a name shared by several symbols returns candidates", () => {
    const r = hub({ mode: "overview", q: "Handle" });
    expect(r.reason).toBe("ambiguous");
    expect(r.candidates.length).toBe(2);
    expect(r.candidates[0].ref).toBeTruthy();
    expect(r.target).toBeUndefined();
  });

  test("an unknown symbol is an empty answer with staleness", () => {
    const r = hub({ mode: "overview", q: "NoSuchThing" });
    expect(r.reason).toBe("symbol_not_found");
    expect(r.staleness).toBeDefined();
  });

  test("without a graph the answer says graph absent but keeps callers", () => {
    load(false);
    const r = hub({ mode: "overview", q: "M02F00720Service.Save" });
    expect(r.graph).toBe("absent");
    expect(r.epistemic.bound).toBe("lower");
    expect(r.callers.map((c: any) => c.name)).toEqual(["Handle"]);
    expect(r.depth1).toEqual([]);
  });

  test("q is required and capped", () => {
    expect(() => hub({ mode: "overview" })).toThrow("missing_field:q");
    expect(() => hub({ mode: "overview", q: "x".repeat(501) })).toThrow("invalid_field:q");
  });

  test("a big symbol answer stays within 4096 bytes and more continues without repeats", () => {
    const sym = (i: number) => ({ id: `Svc${i}.cs#Svc${i}.Call`, kind: "method", name: "Call", container: `Svc${i}`, signature: "void Call()", attributes: [], loc: { file: `src/Hospital/Modules/Prescription/Services/Implementation/Svc${i}.cs`, line: 3 } });
    const target = { id: "Target.cs#Target.Run", kind: "method", name: "Run", container: "Target", signature: "void Run()", attributes: [], loc: { file: "Target.cs", line: 7, end_line: 20 } };
    const s = syntheticHub({
      index: {
        symbols: [target, ...Array.from({ length: 40 }, (_, i) => sym(i))] as any,
        calls: Array.from({ length: 40 }, (_, i) => ({ from: `Svc${i}.cs#Svc${i}.Call`, to: target.id, resolution: "by-name" })) as any,
        commits: Array.from({ length: 8 }, (_, i) => ({ hash: `h${i}`, date: "2026-11-01", author: "a", message: `thay đổi lớn ${i} ` + "dài ".repeat(150), files: ["Target.cs"], features: [], jira: [] })),
        graph: syntheticGraph(40, 20),
      },
    });
    let args: HubArgs = { mode: "overview", q: "Target.Run", project: "syn" };
    const names: string[] = [];
    let depth1Total: number | undefined;
    let pages = 0;
    for (;;) {
      const r = hubTool(s.db, s.dataDir, s.user, args) as any;
      expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.overview);
      names.push(...r.callers.map((c: any) => c.at));
      depth1Total ??= r.depth1_total;
      expect(r.depth1.length).toBeLessThanOrEqual(10);
      pages++;
      if (!r.more) break;
      expect(pages).toBeLessThan(50);
      expect(r.more.tool).toBe("hub");
      expect(decodeCursor("hub:overview", r.more.args.cursor)).toBeGreaterThan(0);
      args = r.more.args as HubArgs;
    }
    expect(pages).toBeGreaterThan(1);
    expect(new Set(names).size).toBe(names.length);
    expect(names.length).toBe(40); // every caller is reachable through more
    expect(depth1Total).toBe(40); // the depth-1 list is cut to 10 and says how many there are
  });

  test("a path:line whose file is in no repo says file_not_found with the path", () => {
    const r = hub({ mode: "overview", q: "Nope/Missing.cs:18" });
    expect(r.reason).toBe("file_not_found");
    expect(r.path).toBe("Nope/Missing.cs");
    expect(r.staleness).toBeDefined();
  });
});

describe("hub mode feature: completeness and repo", () => {
  test("a feature with 15 tables returns all of them through more, with no repeats", () => {
    const body = Array.from({ length: 15 }, (_, i) => `db.Tbl${i}.ToList();`).join(" ");
    const s = syntheticHub({
      features: 1,
      index: {
        symbols: [{ id: "A.cs#A.Run", kind: "method", name: "Run", container: "A", signature: "void Run()", body, feature: "M01F00001", module: "M01", attributes: [], loc: { file: "A.cs", line: 1 } }] as any,
        entities: Array.from({ length: 15 }, (_, i) => ({ table: `Tbl${i}`, module: "M01", props: [], loc: { file: `E${i}.cs`, line: 1 } })) as any,
      },
    });
    const seen: string[] = [];
    let args: HubArgs = { mode: "feature", q: "M01F00001", project: "syn" };
    for (let pages = 0; pages < 50; pages++) {
      const r = hubTool(s.db, s.dataDir, s.user, args) as any;
      expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.feature);
      seen.push(...r.tables.map((x: any) => x.name));
      if (!r.more) break;
      args = r.more.args as HubArgs;
    }
    expect(seen.length).toBe(15);
    expect(new Set(seen).size).toBe(15);
  });

  test("a feature with 40 callees returns all of them through more", () => {
    const sym = (i: number) => ({ id: `C.cs#C.Do${i}`, kind: "method", name: `Do${i}`, container: "C", signature: "void Do()", attributes: [], loc: { file: "C.cs", line: i + 1 } });
    const run = { id: "K.cs#K.Action1", kind: "method", name: "Action1", container: "M01F00001Controller", signature: "void Action1()", attributes: [], loc: { file: "K.cs", line: 1 } };
    const s = syntheticHub({
      features: 1,
      index: {
        symbols: [run, ...Array.from({ length: 40 }, (_, i) => sym(i))] as any,
        calls: Array.from({ length: 40 }, (_, i) => ({ from: run.id, to: `C.cs#C.Do${i}`, resolution: "by-name" })) as any,
      },
    });
    const seen: string[] = [];
    let args: HubArgs = { mode: "feature", q: "M01F00001", project: "syn" };
    for (let pages = 0; pages < 50; pages++) {
      const r = hubTool(s.db, s.dataDir, s.user, args) as any;
      seen.push(...r.callees.map((x: any) => x.name));
      if (!r.more) break;
      args = r.more.args as HubArgs;
    }
    expect(seen.length).toBe(40);
    expect(new Set(seen).size).toBe(40);
  });

  test("repo restricts endpoints, callees and tables to that repo", () => {
    const s = syntheticHub({ features: 1, repos: 2 });
    const all = hubTool(s.db, s.dataDir, s.user, { mode: "feature", q: "M01F00001", project: "syn" }) as any;
    expect(all.endpoints.length).toBe(4);
    for (const [repo, other] of [["synthetic", "synthetic-2@"], ["synthetic-2", "synthetic@"]] as const) {
      const r = hubTool(s.db, s.dataDir, s.user, { mode: "feature", q: "M01F00001", project: "syn", repo }) as any;
      expect(r.endpoints.length).toBe(2);
      for (const e of r.endpoints) {
        expect(e.source.startsWith(`${repo}@`)).toBe(true);
        expect(e.source.startsWith(other)).toBe(false);
      }
    }
  });
});
