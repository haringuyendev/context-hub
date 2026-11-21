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
import { MODE_BYTES, hubTool, type HubArgs } from "../src/hub-tool.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { syntheticHub } from "./hub-synthetic.ts";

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

const load = (withGraph: boolean) => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  dev = authenticate(db, createUser(db, "hai", "dev").token)!;
  dataDir = tempDir("ctxhub-odata-");
  const { graph, ...bare } = his;
  const index = withGraph ? his : bare;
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
    expect(r.callees.length).toBeGreaterThan(0);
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
    const codes = (hub({ mode: "find", q: "prescription" }).items as any[]).filter((i) => i.type === "feature");
    expect(codes.length).toBeGreaterThan(0);
    const { hub: s } = { hub: syntheticHub({ features: 3 }) };
    const r = hubTool(s.db, s.dataDir, s.user, { mode: "feature", q: "Tính năng", project: "syn" }) as any;
    expect(r.reason).toBe("ambiguous");
    expect(r.candidates.map((c: any) => c.code)).toEqual(["M01F00001", "M01F00002", "M01F00003"]);
    expect(r.feature).toBeUndefined();
  });

  test("an unknown feature is an empty answer with staleness", () => {
    const r = hub({ mode: "feature", q: "M99F99999" });
    expect(r.reason).toBeTruthy();
    expect(r.staleness).toBeDefined();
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
