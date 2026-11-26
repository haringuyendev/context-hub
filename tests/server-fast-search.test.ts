import { afterAll, describe, expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { buildIndex } from "../engine/build.ts";
import { createUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { ingestStandaloneDiscovery } from "../src/ingest-fast-search.ts";
import { putKnowledge } from "../src/knowledge.ts";
import { INSTRUCTIONS } from "../src/mcp.ts";
import { ingestWorkNote } from "../src/notes.ts";
import { FAST_SEARCH_BYTES } from "../src/queries/fast-search.ts";
import { enrollRepo } from "../src/repos.ts";
import { createApp } from "../src/server.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const dirs: string[] = [];
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
const tempDir = (prefix: string) => { const d = mkdtempSync(join(tmpdir(), prefix)); dirs.push(d); return d; };

async function createFastSearchHub(opts: { dropDiscovery?: boolean } = {}) {
  const db = openDb(":memory:");
  const dataDir = tempDir("ctxhub-fs-query-");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  const dev = createUser(db, "dev1", "dev");
  const devUser = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as { id: number; name: string; role: "dev" };
  enrollRepo(db, devUser, {
    project: "his", repo: "mini-his", origin: "git@example.com:org/mini-his.git",
    conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "M\\d{2}F\\d{5}",
  });

  const repo = tempDir("ctxhub-his-src-");
  cpSync(FIXTURE, repo, { recursive: true });
  mkdirSync(join(repo, "docs"), { recursive: true });
  writeFileSync(
    join(repo, "docs", "prescription-guide.md"),
    "# Prescription Architecture\n\n`CUPrescription` handles M02F00720 prescription verification.\n",
  );
  const { index } = await buildIndex(repo, { full: true });
  index.repo = "mini-his";
  index.branch = "main";
  index.commit = "abc1234";
  if (opts.dropDiscovery) delete index.discovery_graph;

  ingestCodeIndex(db, dataDir, {
    user: devUser, project: "his", indexGz: gzipSync(JSON.stringify(index)), summary: "seed index",
  });

  putKnowledge(db, dataDir, devUser, {
    project: "his", repo: "mini-his", kind: "decision",
    title: "Quy tac kiem tra CUPrescription",
    body: "Always verify patient insurance before saving CUPrescription.",
    refs: { features: ["M02F00720"] },
  });

  const app = createApp({ db, dataDir });
  const call = async (name: string, args: Record<string, unknown>) => {
    const res = await app.fetch(new Request("http://hub/mcp", {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${dev.token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
    }));
    const rpc = await res.json() as { result: { isError?: boolean; content: { text: string }[] } };
    return { isError: !!rpc.result.isError, text: rpc.result.content[0]!.text, data: JSON.parse(rpc.result.content[0]!.text) };
  };
  return { db, dataDir, devUser, token: dev.token, app, call };
}

describe("fast_search MCP surface, privacy, and telemetry", () => {
  test("fast_search is a readOnlyHint tool, redacts query in tool_log, and records usage mode", async () => {
    const { db, app, token, call } = await createFastSearchHub();
    expect(Buffer.byteLength(INSTRUCTIONS)).toBeLessThan(1280);
    expect(INSTRUCTIONS).toContain("fast_search");

    const listRes = await app.fetch(new Request("http://hub/mcp", {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
    }));
    const tools = ((await listRes.json()) as { result: { tools: Array<{ name: string; annotations?: Record<string, boolean> }> } }).result.tools;
    const fsTool = tools.find((t) => t.name === "fast_search");
    expect(fsTool?.annotations).toMatchObject({ readOnlyHint: true, destructiveHint: false, openWorldHint: false });

    const r = await call("fast_search", { query: "what calls CUPrescription" });
    expect(r.isError).toBe(false);
    expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(FAST_SEARCH_BYTES);
    expect(r.data.seeds.length).toBeGreaterThanOrEqual(1);
    expect(r.data.communities.length).toBeGreaterThanOrEqual(1);
    expect(r.data.hits.some((h: { kind: string }) => h.kind === "knowledge" || h.kind === "doc")).toBe(true);
    expect(r.data.repos[0]).toMatchObject({ repo: "mini-his", commit: "abc1234", staleness: "unknown" });

    // Privacy check: query string is redacted to { bytes } in tool_log
    const log = db.query("SELECT args_json FROM tool_log WHERE tool = 'fast_search' ORDER BY id DESC LIMIT 1").get() as { args_json: string };
    expect(log.args_json).not.toContain("CUPrescription");
    expect(JSON.parse(log.args_json).query).toEqual({ bytes: Buffer.byteLength("what calls CUPrescription") });

    // Telemetry check: usage table records mode = "fast_search"
    const usage = db.query("SELECT tool, mode, served_bytes FROM usage WHERE tool = 'fast_search' ORDER BY id DESC LIMIT 1").get() as {
      tool: string; mode: string; served_bytes: number;
    };
    expect(usage).toMatchObject({ tool: "fast_search", mode: "fast_search" });
    expect(usage.served_bytes).toBeGreaterThan(0);
  });
});

describe("fast_search traversal, hub guard, demote_tests, external nodes, and fallback", () => {
  test("respects depth 0/1/2, blocks transit through hub node above hub_threshold, and handles external/test nodes", async () => {
    const { db, devUser, call } = await createFastSearchHub();

    // Build synthetic multi-hop discovery graph with a god-node hub in the middle
    const hubThreshold = 50;
    const nodes = [
      { id: "n:entry", label: "OrderEntry", file: "src/OrderEntry.go", line: 10, kind: "code" as const, community: 0, degree: 1 },
      { id: "n:god", label: "LoggerHub", file: "src/LoggerHub.go", line: 5, kind: "code" as const, community: 0, degree: 60 },
      { id: "n:secret_far", label: "FarBehindHub", file: "src/Far.go", line: 1, kind: "code" as const, community: 0, degree: 1 },
      { id: "n:leaf", label: "InvoiceCalc", file: "src/InvoiceCalc.go", line: 22, kind: "code" as const, community: 0, degree: 2 },
      { id: "n:leaf2", label: "TaxRule", file: "src/TaxRule.go", line: 33, kind: "code" as const, community: 0, degree: 1 },
      { id: "n:test", label: "OrderEntryTest", file: "tests/OrderEntry.test.go", line: 1, kind: "code" as const, community: 0, degree: 1 },
      { id: "ext:pkg", label: "gorm", kind: "external" as const, community: 0, degree: 1 },
    ];
    const edges = [
      { src: "n:entry", dst: "n:god", relation: "calls", confidence: "EXTRACTED" as const },
      { src: "n:god", dst: "n:secret_far", relation: "calls", confidence: "EXTRACTED" as const },
      { src: "n:entry", dst: "n:leaf", relation: "calls", confidence: "EXTRACTED" as const },
      { src: "n:leaf", dst: "n:leaf2", relation: "calls", confidence: "EXTRACTED" as const },
      { src: "n:entry", dst: "ext:pkg", relation: "imports", confidence: "EXTRACTED" as const },
    ];
    ingestStandaloneDiscovery(db, devUser, {
      project: "his",
      repo: "go-billing",
      commit: "gb1",
      graph: {
        version: 1,
        producer: "graphify-v1",
        hub_threshold: hubThreshold,
        nodes,
        edges,
        communities: [{ id: 0, label: "Billing", cohesion: 0.75, node_count: nodes.length, top_nodes: ["n:entry", "n:leaf"] }],
      },
    });

    // Add work note referencing InvoiceCalc
    ingestWorkNote(db, tempDir("ctxhub-notes-"), devUser, {
      project: "his", repo: "go-billing", branch: "main", commit: "gb1",
      session_id: "sess-1", auto: false, dirty: false,
      refs: { files: ["src/InvoiceCalc.go"], symbols: ["InvoiceCalc"], features: [], tickets: [] },
      sections: { doing: "Refactoring TaxRule call", done: "", decisions: "Split VAT rate", abandoned: "", pointers: "", next: "" },
    });

    // Test file demotion: production node OrderEntry outranks OrderEntryTest
    const d0 = await call("fast_search", { repo: "go-billing", query: "OrderEntry", depth: 0 });
    expect(d0.data.seeds[0].id).toBe("n:entry");
    expect(d0.data.seeds.map((s: { id: string }) => s.id)).toContain("n:test");
    expect(d0.data.neighbors).toHaveLength(0);

    // Depth 1 reaches LoggerHub and InvoiceCalc, excludes ext:pkg by default
    const d1 = await call("fast_search", { repo: "go-billing", query: "OrderEntry", depth: 1 });
    const nIds1 = d1.data.neighbors.map((n: { id: string }) => n.id);
    expect(nIds1).toContain("n:god");
    expect(nIds1).toContain("n:leaf");
    expect(nIds1).not.toContain("ext:pkg");
    expect(nIds1).not.toContain("n:leaf2");
    expect(d1.data.note_refs.some((nr: { session_id: string }) => nr.session_id === "sess-1")).toBe(true);

    // include_external: true reveals ext:pkg
    const d1Ext = await call("fast_search", { repo: "go-billing", query: "OrderEntry", depth: 1, include_external: true });
    expect(d1Ext.data.neighbors.map((n: { id: string }) => n.id)).toContain("ext:pkg");

    // Depth 2 reaches n:leaf2 through n:leaf, but does NOT traverse through n:god to n:secret_far!
    const d2 = await call("fast_search", { repo: "go-billing", query: "OrderEntry", depth: 2 });
    const nIds2 = d2.data.neighbors.map((n: { id: string }) => n.id);
    expect(nIds2).toContain("n:leaf2");
    expect(nIds2).not.toContain("n:secret_far");
  });

  test("falls back cleanly when repo has only g_symbol_fts / no discovery_graph", async () => {
    const { call } = await createFastSearchHub({ dropDiscovery: true });
    const r = await call("fast_search", { query: "CUPrescription", depth: 1 });
    expect(r.isError).toBe(false);
    expect(r.data.seeds.some((s: { label: string }) => s.label.includes("CUPrescription"))).toBe(true);
    expect(r.data.communities).toEqual([]);
  });

  test("pages oversized responses strictly under 6144 bytes without duplicating items", async () => {
    const { db, devUser, call } = await createFastSearchHub();
    const nodes = Array.from({ length: 40 }, (_, i) => ({
      id: `py:mod${i}`,
      label: `PipelineStage${i}LongIdentifierForPagination`,
      file: `src/pipelines/stage_${i}_very_long_directory_name/processor.py`,
      line: i + 1,
      kind: "code" as const,
      community: i % 3,
      degree: 3,
    }));
    const edges = Array.from({ length: 39 }, (_, i) => ({
      src: `py:mod${i}`, dst: `py:mod${i + 1}`, relation: "calls", confidence: "EXTRACTED" as const,
    }));
    ingestStandaloneDiscovery(db, devUser, {
      project: "his",
      repo: "py-big",
      commit: "big1",
      graph: {
        version: 1,
        producer: "graphify-v1",
        hub_threshold: 50,
        nodes,
        edges,
        communities: [
          { id: 0, label: "Pipeline A", cohesion: 0.5, node_count: 14, top_nodes: ["py:mod0"] },
          { id: 1, label: "Pipeline B", cohesion: 0.5, node_count: 13, top_nodes: ["py:mod1"] },
          { id: 2, label: "Pipeline C", cohesion: 0.5, node_count: 13, top_nodes: ["py:mod2"] },
        ],
      },
    });

    const pages: Array<{ seeds: { id: string }[]; neighbors: { id: string }[]; more?: { tool: string; args: Record<string, unknown> } }> = [];
    let cursor: string | undefined;
    for (let step = 0; step < 15; step++) {
      const r = await call("fast_search", { repo: "py-big", query: "PipelineStage", depth: 2, limit: 30, ...(cursor ? { cursor } : {}) });
      expect(r.isError).toBe(false);
      expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(FAST_SEARCH_BYTES);
      pages.push(r.data);
      if (!r.data.more) break;
      expect(r.data.more.tool).toBe("fast_search");
      cursor = r.data.more.args.cursor as string;
    }

    expect(pages.length).toBeGreaterThan(1);
    expect(pages.at(-1)?.more).toBeUndefined();
    const seenSeedIds = pages.flatMap((p) => p.seeds.map((s) => s.id));
    expect(new Set(seenSeedIds).size).toBe(seenSeedIds.length);
  });

  test("rejects tampered cursor, empty query, multi-project omission, and answers no_match cleanly", async () => {
    const { db, call } = await createFastSearchHub();

    const emptyRes = await call("fast_search", { query: "totally_nonexistent_xyzzy_token" });
    expect(emptyRes.isError).toBe(false);
    expect(emptyRes.data).toEqual({ items: [], reason: "no_match" });

    const badCursor = await call("fast_search", { query: "CUPrescription", cursor: "not-a-valid-cursor" });
    expect(badCursor.isError).toBe(true);
    expect(badCursor.data.reason).toBe("invalid_field:cursor");

    const badQuery = await call("fast_search", { query: "   " });
    expect(badQuery.isError).toBe(true);
    expect(badQuery.data.reason).toBe("missing_field:query");

    // Multi-project hub without explicit project refuses
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p2', 'P2', 'main')");
    const noProj = await call("fast_search", { query: "CUPrescription" });
    expect(noProj.isError).toBe(true);
    expect(noProj.data.reason).toBe("missing_field:project");
  });
});
