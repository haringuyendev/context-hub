import { afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, relative } from "node:path";
import { createHash } from "node:crypto";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import { buildGraph } from "../engine/graph/build.ts";
import { initTypeScript } from "../engine/typescript.ts";
import { isValidIndex } from "../src/ingest-rows.ts";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest.ts";
import { openDb } from "../src/db.ts";
import { createUser, type AuthUser } from "../src/auth.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const TS = join(import.meta.dir, "fixtures", "mini-ts");
const dirs: string[] = [];
const savedWorkdir = process.env.CTXHUB_WORKDIR;

const tempDir = (): string => {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-gbuild-"));
  dirs.push(dir);
  return dir;
};

function copyFixture(src: string): string {
  const dir = tempDir();
  cpSync(src, dir, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  return dir;
}

function listFiles(root: string, dir = root): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) out.push(...listFiles(root, full));
    else out.push(relative(root, full));
  }
  return out.sort();
}

const reader = (root: string) => (f: string) => readFileSync(join(root, f), "utf8");
const build = (root: string, prev?: Parameters<typeof buildGraph>[3]) => buildGraph(root, listFiles(root), reader(root), prev);
const sha16 = (text: string): string => createHash("sha256").update(text).digest("hex").slice(0, 16);

beforeAll(async () => {
  await initParser();
  await initTypeScript();
});

beforeEach(() => {
  process.env.CTXHUB_WORKDIR = tempDir();
});

afterEach(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("graph in the index", () => {
  test("indexing mini-his writes a graph with files, symbols, edges, routes, entities and flows", async () => {
    const root = copyFixture(HIS);
    const { index } = await buildIndex(root, {});
    const g = index.graph!;
    expect(g).toBeDefined();
    const controller = "HIS.API/Controllers/M02/M02F00720Controller.cs";
    expect(g.files).toContainEqual({ path: controller, language: "csharp", hash: sha16(readFileSync(join(root, controller), "utf8")) });
    expect(g.symbols.length).toBeGreaterThan(5);
    expect(g.edges.some((e) => e.kind === "calls")).toBe(true);
    expect(g.routes.some((r) => r.verb === "POST" && r.handler.startsWith(controller))).toBe(true);
    const entity = g.entities.find((e) => e.name === "M02_Prescription");
    expect(entity).toBeDefined();
    const handler = `${controller}#M02F00720Controller.CUPrescription`;
    const flow = g.flows.find((f) => f.entry === handler && f.kind === "data");
    expect(flow).toBeDefined();
    // the flow ends at the entity through the MediatR hop: the terminal step writes M02_Prescription
    expect(g.edges).toContainEqual(expect.objectContaining({ src: flow!.terminal, dst: entity!.id, kind: "uses_entity" }));
    expect(flow!.terminal).toBe("HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save");
  });

  test("indexing mini-ts writes a TypeScript graph", async () => {
    const root = copyFixture(TS);
    const { index } = await buildIndex(root, {});
    const g = index.graph!;
    expect(g.files.filter((f) => f.language === "typescript").length).toBeGreaterThanOrEqual(6);
    expect(g.symbols.some((s) => s.name === "OrderService")).toBe(true);
    expect(g.routes.length).toBeGreaterThan(0);
    expect(g.edges.some((e) => e.kind === "calls")).toBe(true);
    expect(g.contracts.some((c) => c.role === "consumer")).toBe(true);
    expect(index.warnings).toContainEqual({ file: "src/broken.ts", reason: "parse_error" });
  });

  test("no graph field holds source text", async () => {
    for (const fixture of [HIS, TS]) {
      const root = copyFixture(fixture);
      const { graph } = await build(root);
      const json = JSON.stringify(graph);
      const lines = new Set<string>();
      for (const f of listFiles(root).filter((x) => /\.(cs|tsx?)$/.test(x))) {
        for (const line of readFileSync(join(root, f), "utf8").split("\n")) if (line.trim().length >= 30) lines.add(line.trim());
      }
      expect(lines.size).toBeGreaterThan(10);
      for (const line of lines) expect(json.includes(JSON.stringify(line).slice(1, -1))).toBe(false);
    }
  });
});

describe("incremental rebuilds", () => {
  test("after changing one file the incremental graph equals a full rebuild", async () => {
    const cases: [string, string, string][] = [
      [HIS, "HIS.Server/Service/M02/M02F00720Service.cs", "\n// edited\n"],
      [TS, "src/services/order-service.ts", "\nexport function extraHelper(): number { return summarize([]).length; }\n"],
    ];
    for (const [fixture, file, extra] of cases) {
      const root = copyFixture(fixture);
      const first = await build(root);
      expect(first.mode).toBe("full");
      writeFileSync(join(root, file), readFileSync(join(root, file), "utf8") + extra);
      const incremental = await build(root, { graph: first.graph, hashes: first.hashes });
      const full = await build(root);
      expect(incremental.mode).toBe("incremental");
      expect(incremental.reparsed).toBeGreaterThanOrEqual(1);
      expect(incremental.reparsed).toBeLessThan(first.reparsed);
      expect(JSON.stringify(incremental.graph)).toBe(JSON.stringify(full.graph));
    }
  });

  test("an unchanged repo reparses nothing and returns the same graph", async () => {
    const root = copyFixture(HIS);
    const first = await build(root);
    const again = await build(root, { graph: first.graph, hashes: first.hashes });
    expect(again.mode).toBe("incremental");
    expect(again.reparsed).toBe(0);
    expect(JSON.stringify(again.graph)).toBe(JSON.stringify(first.graph));
  });

  test("a TypeScript change also reparses the files that import it", async () => {
    const root = copyFixture(TS);
    const first = await build(root);
    writeFileSync(join(root, "src/services/order-service.ts"), readFileSync(join(root, "src/services/order-service.ts"), "utf8") + "\n// touch\n");
    const next = await build(root, { graph: first.graph, hashes: first.hashes });
    expect(next.reparsed).toBeGreaterThanOrEqual(2); // the service and its importers
  });

  test("a deleted file leaves no symbol or edge behind", async () => {
    const root = copyFixture(HIS);
    const first = await build(root);
    const gone = "HIS.Server/Service/M02/M02F00720Service.cs";
    expect(first.graph.symbols.some((s) => s.file === gone)).toBe(true);
    rmSync(join(root, gone));
    const next = await build(root, { graph: first.graph, hashes: first.hashes });
    const g = next.graph;
    expect(g.files.some((f) => f.path === gone)).toBe(false);
    expect(g.symbols.some((s) => s.file === gone)).toBe(false);
    const dead = (id: string) => id.startsWith(`${gone}#`);
    expect(g.edges.some((e) => dead(e.src) || dead(e.dst))).toBe(false);
    expect(g.flows.some((f) => f.steps.some(dead))).toBe(false);
    expect(g.unresolved.some((u) => dead(u.symbol))).toBe(false);
    expect(JSON.stringify(g)).toBe(JSON.stringify((await build(root)).graph));
  });

  test("more than half the files changed in a repo of 50 files triggers a full rebuild", async () => {
    const root = tempDir();
    mkdirSync(join(root, "src"));
    const write = (i: number, tag: string) =>
      writeFileSync(join(root, "src", `m${i}.ts`), `export function f${i}(): number {\n  return ${i}${tag};\n}\n`);
    for (let i = 0; i < 50; i++) write(i, "");
    const first = await build(root);
    expect(first.mode).toBe("full");
    for (let i = 0; i < 5; i++) write(i, " + 1");
    const few = await build(root, { graph: first.graph, hashes: first.hashes });
    expect(few.mode).toBe("incremental");
    expect(few.reparsed).toBe(5);
    for (let i = 0; i < 30; i++) write(i, " + 2");
    const many = await build(root, { graph: first.graph, hashes: first.hashes });
    expect(many.mode).toBe("full");
    expect(many.reparsed).toBe(50);
    expect(JSON.stringify(many.graph)).toBe(JSON.stringify((await build(root)).graph));
  });

  test("a repo under 50 files stays incremental even when every file changed", async () => {
    const root = tempDir();
    for (let i = 0; i < 4; i++) writeFileSync(join(root, `m${i}.ts`), `export function f${i}(): number { return ${i}; }\n`);
    const first = await build(root);
    for (let i = 0; i < 4; i++) writeFileSync(join(root, `m${i}.ts`), `export function f${i}(): number { return ${i + 1}; }\n`);
    expect((await build(root, { graph: first.graph, hashes: first.hashes })).mode).toBe("incremental");
  });
});

describe("robustness", () => {
  test("a secret in a route path or a contract path is redacted in the index", async () => {
    const root = tempDir();
    mkdirSync(join(root, "src"));
    writeFileSync(join(root, "src/server.ts"), 'import express from "express";\nconst app = express();\napp.post("/hooks/AKIAABCDEFGHIJKLMNOP/notify", (req, res) => {\n  res.send("ok");\n});\n');
    writeFileSync(join(root, "src/client.ts"), 'const HOOK = "/hooks/AKIAABCDEFGHIJKLMNOP/ping";\nexport async function ping() {\n  return fetch(HOOK, { method: "POST" });\n}\n');
    const raw = await build(root);
    expect(raw.graph.routes.length).toBeGreaterThan(0);
    expect(raw.graph.contracts.some((c) => c.role === "consumer")).toBe(true);
    expect(JSON.stringify(raw.graph)).toContain("AKIAABCDEFGHIJKLMNOP"); // the secret really reaches the graph
    const { index } = await buildIndex(root, {});
    expect(JSON.stringify(index.graph)).not.toContain("AKIAABCDEFGHIJKLMNOP");
    expect(JSON.stringify(index.graph)).toContain("redacted");
    expect(index.graph!.routes.length).toBeGreaterThan(0);
    // and not at rest in the work dir either
    const stateFile = join(process.env.CTXHUB_WORKDIR!, "graph", "state.json");
    expect(readFileSync(stateFile, "utf8")).not.toContain("AKIAABCDEFGHIJKLMNOP");
  });

  test("a config change with no source change re-resolves and equals a full rebuild", async () => {
    const root = copyFixture(HIS);
    const first = await build(root);
    writeFileSync(join(root, "ctxhub.json"), JSON.stringify({ feature_regex: "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])|ZZ" }));
    const next = await build(root, { graph: first.graph, hashes: first.hashes });
    expect(next.mode).toBe("incremental");
    expect(next.reparsed).toBe(0);
    expect(next.graph).not.toBe(first.graph); // recomputed, not the stale one
    expect(next.hashes.get("\0config")).not.toBe(first.hashes.get("\0config"));
    expect(JSON.stringify(next.graph)).toBe(JSON.stringify((await build(root)).graph));
  });

  test("a syntax error in one file becomes a warning and the rest is indexed", async () => {
    const root = tempDir();
    writeFileSync(join(root, "Good.cs"), "namespace A { public class Good { public int Run() { return 1; } } }\n");
    writeFileSync(join(root, "Bad.cs"), "namespace A { public class Bad { public int Run( { \n");
    const r = await build(root);
    expect(r.warnings).toContainEqual({ file: "Bad.cs", reason: "parse_error" });
    expect(r.graph.symbols.some((s) => s.name === "Good")).toBe(true);
    expect(r.graph.symbols.some((s) => s.file === "Bad.cs")).toBe(false);
  });

  test("an index without the graph field still loads in the old reader", async () => {
    const root = copyFixture(HIS);
    const { index } = await buildIndex(root, {});
    expect(isValidIndex(index)).toBe(true);
    const { graph: _graph, ...old } = index;
    expect("graph" in old).toBe(false);
    expect(isValidIndex(old)).toBe(true);

    const db = openDb(":memory:");
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    createUser(db, "hai", "dev");
    const user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
    const dataDir = tempDir();
    const gz = Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...old, engine_version: SERVER_VERSION })));
    expect(ingestCodeIndex(db, dataDir, { user, project: "his", indexGz: gz, summary: "no graph" }).status).toBe("replaced");
  });
});
