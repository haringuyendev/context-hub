import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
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
import { MAX_REPLY_BYTES } from "../src/reply.ts";
import { decodeRef } from "../src/ref.ts";
import { findFlows, type FlowAnswer } from "../src/queries/flows.ts";
import { getSource } from "../src/queries/source.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const dirs: string[] = [];
const tempDir = (prefix: string): string => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};

let his: IndexJson;
let savedWorkdir: string | undefined;
let db: Database;
let dataDir: string;
let user: AuthUser;

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-fwork-");
  await initParser();
  await initTypeScript();
  const root = tempDir("ctxhub-ffix-");
  cpSync(HIS, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  his = (await buildIndex(root, {})).index;
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});
beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = tempDir("ctxhub-fdata-");
});

const submit = (index: IndexJson) =>
  ingestCodeIndex(db, dataDir, { user, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index))), summary: "s" });
const flowsOf = (r: unknown) => r as FlowAnswer;
const withGraph = (): IndexJson => structuredClone(his);

describe("findFlows", () => {
  test('"prescription" on mini-his returns the flow from the endpoint handler to M02_Prescription in one call', () => {
    submit(his);
    const r = flowsOf(findFlows(db, "his", "prescription"));
    expect(r.graph).toBe("present");
    expect(r.flows.length).toBeGreaterThan(0);
    const hit = r.flows.find((f) => f.steps.some((s) => s.name === "M02_Prescription"));
    expect(hit).toBeDefined();
    expect(hit!.hits).toBeGreaterThan(0);
    const g = his.graph!;
    const flow = g.flows.find((f) => f.id === hit!.id)!;
    expect(hit!.steps.length).toBe(flow.steps.length + 1);
    expect(hit!.steps[0]!.name).toBe(g.symbols.find((s) => s.id === flow.entry)!.name);
    expect(hit!.steps.at(-1)!.name).toBe("M02_Prescription");
    expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(MAX_REPLY_BYTES);
  });

  test("each step carries at and a ref that hub_get resolves", () => {
    submit(his);
    const r = flowsOf(findFlows(db, "his", "prescription"));
    const steps = r.flows.flatMap((f) => f.steps);
    expect(steps.length).toBeGreaterThan(0);
    for (const s of steps) {
      expect(s.at).toMatch(/:\d+$/);
      expect(s.ref).toMatch(/^c\.\d+\.\d+\./);
    }
    const resolved = steps.map((s) => getSource(db, dataDir, decodeRef(s.ref)));
    expect(resolved.some((x) => "text" in x && x.text.length > 0)).toBe(true);
    for (const x of resolved) expect("meta" in x ? x.meta.kind : "code").toBe("code");
    const last = r.flows.find((f) => f.steps.some((s) => s.name === "M02_Prescription"))!.steps.at(-1)!;
    const got = getSource(db, dataDir, decodeRef(last.ref));
    expect("text" in got && got.text.length > 0).toBe(true);
  });

  test("a symbol outside any flow is listed under symbols", () => {
    const idx = withGraph();
    const g = idx.graph!;
    g.symbols.push({ ...g.symbols[0]!, id: "loose-1", name: "ZebraLoneHelper", qualified: "His.ZebraLoneHelper", summary: undefined, module: "x" });
    submit(idx);
    const r = flowsOf(findFlows(db, "his", "zebra"));
    expect(r.flows).toEqual([]);
    expect(r.symbols.map((s) => s.name)).toEqual(["ZebraLoneHelper"]);
    expect(r.symbols[0]!.ref).toMatch(/^c\./);
  });

  test("a project without a graph answers with graph absent and a reason", () => {
    const idx = withGraph();
    delete idx.graph;
    submit(idx);
    const r = flowsOf(findFlows(db, "his", "prescription"));
    expect(r.graph).toBe("absent");
    expect(r.flows).toEqual([]);
    expect(r.reason).toBe("chưa có đồ thị");
  });

  test("the reply stays under 4096 bytes and pages with more", () => {
    const idx = withGraph();
    const g = idx.graph!;
    const base = g.symbols[0]!;
    for (let i = 0; i < 55; i++) {
      const ids = [0, 1, 2].map((k) => `bulk-${i}-${k}`);
      ids.forEach((id, k) => g.symbols.push({ ...base, id, name: `BulkPrescription${i}_${k}`, qualified: `His.Bulk.BulkPrescription${i}_${k}`, file: `src/Bulk${i}.cs`, line: k + 1, end_line: k + 2 }));
      g.flows.push({ id: `bulk-flow-${i}`, label: `bulk prescription flow ${i}`, entry: ids[0]!, terminal: ids[2]!, kind: "data", steps: ids });
    }
    submit(idx);
    const first = flowsOf(findFlows(db, "his", "bulk_prescription".replace("_", " ")));
    expect(Buffer.byteLength(JSON.stringify(first))).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(first.more).toBeDefined();
    const seen = new Set(first.flows.map((f) => f.id));
    let page = first;
    for (let n = 0; page.more && n < 200; n++) {
      const cursor = page.more.args.cursor as string;
      page = flowsOf(findFlows(db, "his", "bulk prescription", { cursor }));
      expect(Buffer.byteLength(JSON.stringify(page))).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      for (const f of page.flows) seen.add(f.id);
    }
    expect([...seen].filter((id) => id.startsWith("bulk-flow-")).length).toBe(55);
  });

  test("FTS special characters in the query do not break the search", () => {
    submit(his);
    for (const q of ['prescription"', "prescription OR", "pres* NEAR(", '"', "a:b -c", "(((", "***"]) {
      expect(() => findFlows(db, "his", q)).not.toThrow();
    }
    const r = flowsOf(findFlows(db, "his", 'M02_Prescription" OR ('));
    expect(r.flows.length).toBeGreaterThan(0);
  });

  test("the appended entity step is marked as a guess and call steps are not; it adds nothing to hits", () => {
    submit(his);
    const r = flowsOf(findFlows(db, "his", "prescription"));
    const flow = r.flows.find((f) => f.steps.some((s) => s.name === "M02_Prescription"))!;
    const last = flow.steps.at(-1)!;
    expect(last.name).toBe("M02_Prescription");
    expect(last.confidence).toBe("low");
    expect(last.reason).toBe("name-unique-guess");
    for (const s of flow.steps.slice(0, -1)) {
      expect(s.confidence).toBeUndefined();
      expect(s.reason).toBeUndefined();
    }
    expect(flow.hits).toBeLessThanOrEqual(flow.steps.length - 1);
    // a query matching only the entity still finds the flow, with no score from the guess
    const only = flowsOf(findFlows(db, "his", "PrescriptionID M02_Prescription"));
    expect(only.flows.length).toBeGreaterThan(0);
  });

  test("repos without a graph are listed in without_graph, and the list is left out when empty", () => {
    submit(his);
    const bare = withGraph();
    delete bare.graph;
    bare.repo = "bare-repo";
    submit(bare);
    const r = flowsOf(findFlows(db, "his", "prescription"));
    expect(r.graph).toBe("present");
    expect(r.without_graph).toEqual(["bare-repo"]);
    expect(r.flows.length).toBeGreaterThan(0);
    const only = flowsOf(findFlows(db, "his", "prescription", { repo: his.repo }));
    expect("without_graph" in only).toBe(false);
  });

  test("a match list cut at the cap says truncated", () => {
    submit(his);
    const cut = flowsOf(findFlows(db, "his", "prescription", { limit: 2 }));
    expect(cut.truncated).toBe(true);
    const full = flowsOf(findFlows(db, "his", "prescription"));
    expect(full.truncated).toBeUndefined();
  });
});
