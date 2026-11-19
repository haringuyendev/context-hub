import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import type { Graph } from "../engine/graph/types.ts";
import { initTypeScript } from "../engine/typescript.ts";
import type { IndexJson } from "../engine/types.ts";
import { createUser, type AuthUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { graphImpact, riskOf, type GraphImpact } from "../src/queries/graph-impact.ts";
import { syntheticHub } from "./hub-synthetic.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const TS = join(import.meta.dir, "fixtures", "mini-ts");
const SERVICE = "M02F00720Service.Save";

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
  const root = tempDir("ctxhub-gimfix-");
  cpSync(src, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  return (await buildIndex(root, {})).index;
}

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-gimwork-");
  await initParser();
  await initTypeScript();
  his = await indexOf(HIS);
  ts = await indexOf(TS);
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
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
  dataDir = tempDir("ctxhub-gimdata-");
});
afterEach(() => {
  rmSync(dataDir, { recursive: true, force: true });
});

const gz = (index: unknown) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
const submit = (index: IndexJson, project = "his") => ingestCodeIndex(db, dataDir, { user, project, indexGz: gz(index), summary: "s" });
const impactOf = (target: string, opts = {}, project = "his") => graphImpact(db, project, target, opts) as GraphImpact;

/** A graph with one target method and `n` callers spread over two modules; nothing is unresolved. */
function synthGraph(n: number): Graph {
  const sym = (id: string, name: string, module: string) => ({ id, kind: "method" as const, name, qualified: `${name}`, file: `${id.split("#")[0]}`, line: 1, end_line: 2, module });
  return {
    files: [], routes: [], entities: [], flows: [], unresolved: [], contracts: [],
    symbols: [sym("t.ts#Target.Run", "Target.Run", "m0"), ...Array.from({ length: n }, (_, i) => sym(`c${String(i).padStart(3, "0")}.ts#Caller${i}.Go`, `Caller${i}.Go`, `m${i % 2}`))],
    edges: Array.from({ length: n }, (_, i) => ({ src: `c${String(i).padStart(3, "0")}.ts#Caller${i}.Go`, dst: "t.ts#Target.Run", kind: "calls" as const, confidence: "high" as const, reason: "receiver-type" as const })),
  };
}

describe("graph impact", () => {
  test("riskOf hits each band at its exact threshold", () => {
    const zero = { direct: 0, flows: 0, modules: 0, total: 0 };
    expect(riskOf(zero)).toBe("low");
    expect(riskOf({ ...zero, direct: 4, total: 29 })).toBe("low");
    expect(riskOf({ ...zero, direct: 5 })).toBe("medium");
    expect(riskOf({ ...zero, total: 30 })).toBe("medium");
    expect(riskOf({ ...zero, direct: 14, flows: 2, modules: 2, total: 99 })).toBe("medium");
    expect(riskOf({ ...zero, direct: 15 })).toBe("high");
    expect(riskOf({ ...zero, flows: 3 })).toBe("high");
    expect(riskOf({ ...zero, modules: 3 })).toBe("high");
    expect(riskOf({ ...zero, total: 100 })).toBe("high");
    expect(riskOf({ direct: 29, flows: 4, modules: 4, total: 199 })).toBe("high");
    expect(riskOf({ ...zero, direct: 30 })).toBe("critical");
    expect(riskOf({ ...zero, flows: 5 })).toBe("critical");
    expect(riskOf({ ...zero, modules: 5 })).toBe("critical");
    expect(riskOf({ ...zero, total: 200 })).toBe("critical");
  });

  test("impact of the prescription service lists its callers by depth up to 3", () => {
    submit(his);
    const r = impactOf("M02F00720Service");
    expect(r.target.name).toBe("M02F00720Service");
    expect(r.counts).toEqual([1, 1]);
    expect(r.levels.map((l) => l.depth)).toEqual([1, 2]);
    expect(r.levels[0]!.symbols.map((s) => [s.name, s.via])).toEqual([["Handle", "calls"]]);
    expect(r.levels[1]!.symbols.map((s) => [s.name, s.via])).toEqual([["CUPrescription", "calls"]]);
    for (const s of r.levels.flatMap((l) => l.symbols)) {
      expect(s.at).toContain(".cs");
      expect(s.ref).toBeTypeOf("string");
    }
    expect(r.routes).toEqual([{ verb: "POST", path: "/api/m02f00720/cuprescription", repo: his.repo }]);
    expect(r.flows.length).toBeGreaterThan(0);
    expect(r.modules.length).toBeGreaterThan(0);
    expect(impactOf("M02F00720Service", { depth: 1 }).levels.map((l) => l.depth)).toEqual([1]);
  });

  test("each level holds at most 30 symbols and reports the rest as truncated", () => {
    submit({ ...his, graph: synthGraph(40) });
    const r = impactOf("Target.Run");
    expect(r.counts).toEqual([40]);
    expect(r.levels).toHaveLength(1);
    expect(r.levels[0]!.symbols).toHaveLength(30);
    expect(r.levels[0]!.truncated).toBe(10);
    expect(r.risk).toBe("critical");
    expect(r.epistemic).toEqual({ bound: "exact", reasons: [] });
  });

  test("an interface target is a lower bound with the reason named", () => {
    submit(his);
    const r = impactOf("IM02F00720Service");
    expect(r.epistemic.bound).toBe("lower");
    expect(r.epistemic.reasons.some((x) => x.includes("interface"))).toBe(true);
    expect(r.epistemic.reasons.some((x) => x.includes("injects"))).toBe(true);
    expect(r.epistemic.reasons.some((x) => x.includes("g_unresolved"))).toBe(true);
    expect(r.levels[0]!.symbols.map((s) => s.name).sort()).toEqual(["CUPrescriptionHandler", "GetPrescriptionHandler", "Handle"]);
  });

  test("a target with no callers still returns counts [0] and an epistemic field", () => {
    submit({ ...his, graph: synthGraph(0) });
    const r = impactOf("Target.Run");
    expect(r.counts).toEqual([0]);
    expect(r.levels).toEqual([]);
    expect(r.risk).toBe("low");
    expect(r.epistemic.bound).toBe("exact");
    expect(JSON.stringify(r)).not.toMatch(/an toàn|safe/i);
  });

  test("the mini-his provider route reaches the mini-ts consumer across one repo boundary", () => {
    submit(his);
    submit(ts);
    const route = "POST /api/m02f00720/cuprescription";
    expect(impactOf(SERVICE).cross_repo).toEqual([{ repo: ts.repo, route, consumer: "sendPrescription" }]);
    // The same consumer on a second branch collapses into the default branch's entry.
    submit({ ...ts, branch: "feature", commit: "feature-1" });
    expect(db.query("SELECT COUNT(*) n FROM g_link").get()).toEqual({ n: 2 });
    expect(impactOf(SERVICE).cross_repo).toEqual([{ repo: ts.repo, route, consumer: "sendPrescription" }]);
    // The consumer's own repo has no provider contract, so nothing crosses back.
    expect(impactOf("OrderService.create").cross_repo).toEqual([]);
  });

  test("a symbol of the same name in another project is not counted", () => {
    submit(his);
    const extra: Graph = { ...his.graph!, edges: [...his.graph!.edges, ...["a", "b"].map((x) => ({
      src: `HIS.Tests/M02/PrescriptionTests.cs#PrescriptionTests.Save_ReturnsId`, dst: his.graph!.symbols.find((s) => s.qualified === SERVICE)!.id,
      kind: "calls" as const, confidence: "high" as const, reason: x === "a" ? "receiver-type" as const : "same-file" as const,
    }))] };
    submit({ ...his, graph: extra }, "other");
    expect(impactOf(SERVICE).counts).toEqual([1, 1]);
    expect(impactOf(SERVICE, {}, "other").counts[0]).toBe(2);
    expect(graphImpact(db, "nope", SERVICE)).toEqual({ items: [], reason: "project_not_found" });
  });

  test("staleness is current, behind, diverged or unknown for the four head cases", () => {
    submit({ ...his, branch: "main", commit: "base", ancestors: [] });
    submit({ ...his, branch: "feature", commit: "newer", ancestors: ["base"] });
    expect(impactOf(SERVICE).staleness).toBe("unknown");
    expect(impactOf(SERVICE, { head: "base" }).staleness).toBe("current");
    expect(impactOf(SERVICE, { head: "newer" }).staleness).toBe("behind");
    // A head the hub never received (local commits) is unknown, not diverged.
    expect(impactOf(SERVICE, { head: "elsewhere" }).staleness).toBe("unknown");
    // A known head whose ancestors lack the indexed commit has diverged.
    submit({ ...his, branch: "other-line", commit: "side", ancestors: ["unrelated"] });
    expect(impactOf(SERVICE, { head: "side" }).staleness).toBe("diverged");
  });

  test("a repo without a graph makes the answer a lower bound and is named", () => {
    submit({ ...his, graph: synthGraph(2) });
    const { graph: _drop, ...plain } = ts;
    submit(plain as IndexJson);
    const r = impactOf("Target.Run");
    expect(r.counts).toEqual([2]);
    expect(r.epistemic.bound).toBe("lower");
    expect(r.epistemic.reasons.some((x) => x.includes(ts.repo))).toBe(true);
  });

  test("a target that lives only in a repo without a graph is left to the old answer", () => {
    submit({ ...his, graph: synthGraph(2) });
    const { graph: _drop, ...plain } = ts;
    submit(plain as IndexJson);
    expect(graphImpact(db, "his", "OrderService.create")).toBeNull();
    expect(graphImpact(db, "his", "Nothing.Here")).toBeNull();
  });

  test("depth 0 is read as 1", () => {
    submit({ ...his, graph: synthGraph(2) });
    expect(impactOf("Target.Run", { depth: 0 }).counts).toEqual([2]);
  });

  test("a reply with three full levels, long names and every reason pages under 4096 bytes and covers each symbol once", async () => {
    const long = (x: string) => `${x}_${"VeryLongSegment".repeat(4)}`;
    const symbols: Graph["symbols"] = [{ id: "t.ts#Target", kind: "interface", name: "Target", qualified: "Target", file: "t.ts", line: 1, end_line: 2, module: "m0" }];
    const edges: Graph["edges"] = [];
    let prev = Array.from({ length: 1 }, () => "t.ts#Target");
    for (let lv = 1; lv <= 3; lv++) {
      const ids: string[] = [];
      for (let i = 0; i < 30; i++) {
        const id = `${long(`l${lv}`)}${i}.ts#${long(`C${lv}x${i}`)}.Go`;
        ids.push(id);
        symbols.push({ id, kind: "method", name: `Go${lv}x${i}`, qualified: `${long(`C${lv}x${i}`)}.Go`, file: id.split("#")[0]!, line: 1, end_line: 2, module: `m${i % 4}` });
        edges.push({ src: id, dst: prev[lv === 1 ? 0 : i]!, kind: lv === 1 && i === 0 ? "injects" : "calls", confidence: "high", reason: "receiver-type" });
      }
      prev = ids;
    }
    const graph: Graph = { files: [], routes: [], entities: [], flows: [], contracts: [], symbols, edges, unresolved: [{ symbol: "t.ts#Target", cause: "external", count: 1 }] };
    const { call } = syntheticHub({ index: { graph } });
    const pages: { data: any; text: string }[] = [];
    let next: { tool: string; args: object } | undefined = { tool: "hub_impact", args: { project: "syn", target: "Target" } };
    while (next && pages.length < 100) {
      const r = await call(next.tool, next.args);
      expect(r.isError).toBe(false);
      pages.push(r);
      next = r.data.more;
    }
    expect(pages.length).toBeGreaterThan(1);
    for (const pg of pages) expect(Buffer.byteLength(pg.text)).toBeLessThanOrEqual(4096);
    expect(pages[0]!.data.epistemic.reasons).toHaveLength(3);
    const ids = pages.flatMap((pg) => pg.data.levels.flatMap((l: { symbols: { ref: string }[] }) => l.symbols.map((x) => x.ref)));
    expect(ids).toHaveLength(90);
    expect(new Set(ids).size).toBe(90);
  });

  test("hub_impact falls back to the old answer for a submission without a graph", async () => {
    const plain = syntheticHub({ index: {
      symbols: [{ id: "T.cs#Target.Run", kind: "method", name: "Run", container: "Target", signature: "void Run()", attributes: [], loc: { file: "T.cs", line: 1 } }],
    } });
    const old = await plain.call("hub_impact", { project: "syn", target: "Target.Run" });
    expect(old.isError).toBe(false);
    expect(old.data.resolution).toBeDefined();
    expect(old.data.epistemic.bound).toBe("lower"); // S3-I1: was toBeUndefined; the fallback now declares itself a lower bound
    expect(old.data.levels[0]).toHaveProperty("endpoints");

    const graphed = syntheticHub({ index: { graph: synthGraph(3) } });
    const r = await graphed.call("hub_impact", { project: "syn", target: "Target.Run", head: "c1" });
    expect(r.isError).toBe(false);
    expect(r.data.counts).toEqual([3]);
    expect(r.data.resolution).toBe("by-name");
    expect(r.data.epistemic.bound).toBe("exact");
    expect(r.data.staleness).toBe("current");
    expect(r.data.levels[0].symbols).toHaveLength(3);
    expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
  });
  test("hub_impact fallback marks the answer as not graph-based", async () => {
    const hub = syntheticHub({ index: {
      symbols: [{ id: "T.cs#Target.Run", kind: "method", name: "Run", container: "Target", signature: "void Run()", attributes: [], loc: { file: "T.cs", line: 1 } }],
    } });
    const a = await hub.call("hub_impact", { project: "syn", target: "Target.Run" });
    expect(a.isError).toBe(false);
    expect(a.data.resolution).toBe("by-name");
    expect(a.data.levels[0]).toHaveProperty("endpoints");
    expect(a.data.graph).toBe("absent");
    expect(a.data.reason).toBe("chưa có đồ thị");
    expect(a.data.epistemic.bound).toBe("lower");
    expect(a.data.epistemic.reasons[0]).toContain("repo chưa có đồ thị");
    expect(a.data.staleness).toBe("unknown");
    expect(Buffer.byteLength(a.text)).toBeLessThanOrEqual(4096);
    const commit = (hub.db.query("SELECT \"commit\" AS c FROM submissions LIMIT 1").get() as { c: string }).c;
    const b = await hub.call("hub_impact", { project: "syn", target: "Target.Run", head: commit });
    expect(b.data.staleness).toBe("current");
    expect(Buffer.byteLength(b.text)).toBeLessThanOrEqual(4096);
  });

  test("the unresolved reason is repo-wide and worded so; absent without g_unresolved rows", () => {
    submit(his);
    const r = impactOf(SERVICE);
    expect(r.epistemic.reasons.some((x) => x.startsWith("repo có lời gọi chưa phân giải"))).toBe(true);
    db.run("DELETE FROM g_unresolved");
    expect(impactOf(SERVICE).epistemic.reasons.some((x) => x.includes("chưa phân giải"))).toBe(false);
  });
});
