import { afterAll, describe, expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildIndex } from "../engine/build.ts";
import { buildDiscoveryGraphFromGraph, clusterLouvain, normalizeGraphifyJson } from "../engine/graph/discovery.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const FAKE_AWS_KEY = "AKIA" + "1234567890ABCDEF";
const dirs: string[] = [];
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
const tempDir = (prefix: string) => { const d = mkdtempSync(join(tmpdir(), prefix)); dirs.push(d); return d; };

describe("clusterLouvain", () => {
  test("separates dense communities deterministically regardless of input order", () => {
    const nodesA = ["a1", "a2", "a3", "a4"];
    const nodesB = ["b1", "b2", "b3", "b4"];
    const edges = [
      // Clique A
      { src: "a1", dst: "a2" }, { src: "a1", dst: "a3" }, { src: "a1", dst: "a4" },
      { src: "a2", dst: "a3" }, { src: "a2", dst: "a4" }, { src: "a3", dst: "a4" },
      // Clique B
      { src: "b1", dst: "b2" }, { src: "b1", dst: "b3" }, { src: "b1", dst: "b4" },
      { src: "b2", dst: "b3" }, { src: "b2", dst: "b4" }, { src: "b3", dst: "b4" },
      // Weak single bridge
      { src: "a4", dst: "b1", weight: 0.5 },
    ];

    const c1 = clusterLouvain([...nodesA, ...nodesB], edges);
    const c2 = clusterLouvain([...nodesB.slice().reverse(), ...nodesA.slice().reverse()], edges.slice().reverse());

    expect(c1).toEqual(c2);
    const commA = new Set(nodesA.map((id) => c1.get(id)));
    const commB = new Set(nodesB.map((id) => c1.get(id)));
    expect(commA.size).toBe(1);
    expect(commB.size).toBe(1);
    expect([...commA][0]).not.toBe([...commB][0]);
  });
});

describe("buildDiscoveryGraphFromGraph & buildIndex", () => {
  test("produces ctxhub-louvain discovery_graph with code + markdown docs + links on mini-his", async () => {
    const repo = tempDir("ctxhub-disc-");
    cpSync(FIXTURE, repo, { recursive: true });
    mkdirSync(join(repo, "docs"), { recursive: true });
    writeFileSync(
      join(repo, "docs", "overview.md"),
      "# Overview\n\nSee [Prescription](prescription.md) and `CUPrescription`.\n\n## Flow\nCalls service.\n",
    );
    writeFileSync(
      join(repo, "docs", "prescription.md"),
      "# Prescription\n\nDetails of prescription module.\n",
    );

    const { index } = await buildIndex(repo, { full: true });
    expect(index.discovery_graph).toBeDefined();
    const dg = index.discovery_graph!;
    expect(dg.version).toBe(1);
    expect(dg.producer).toBe("ctxhub-louvain");
    expect(dg.hub_threshold).toBeGreaterThanOrEqual(50);
    expect(dg.nodes.some((n) => n.kind === "code")).toBe(true);
    expect(dg.nodes.some((n) => n.kind === "document" && n.file === "docs/overview.md")).toBe(true);
    expect(dg.nodes.some((n) => n.kind === "section" && n.label === "Flow")).toBe(true);
    expect(dg.edges.some((e) => e.relation === "links_to" && e.src === "doc:docs/overview.md" && e.dst === "doc:docs/prescription.md")).toBe(true);
    expect(dg.edges.some((e) => e.relation === "defines" && e.src === "doc:docs/overview.md")).toBe(true);
    expect(dg.communities.length).toBeGreaterThanOrEqual(1);
    for (const c of dg.communities) {
      expect(c.cohesion).toBeGreaterThanOrEqual(0);
      expect(c.cohesion).toBeLessThanOrEqual(1);
      expect(c.node_count).toBeGreaterThanOrEqual(1);
    }
  });

  test("accepts --graph-json path in buildIndex and redacts/blocks secrets inside discovery_graph", async () => {
    const repo = tempDir("ctxhub-disc-json-");
    cpSync(FIXTURE, repo, { recursive: true });
    const gPath = join(tempDir("ctxhub-g-"), "graph.json");
    writeFileSync(
      gPath,
      JSON.stringify({
        directed: true,
        nodes: [
          { id: "py:auth.verify", label: "verify_token", source_file: "auth/verify.py", source_location: "L42", file_type: "code", community: 0 },
          { id: "ext:jwt", label: "pyjwt", file_type: "external", community: 0 },
        ],
        links: [
          { source: "py:auth.verify", target: "ext:jwt", relation: "imports", confidence: "EXTRACTED" },
        ],
      }),
    );

    const { index } = await buildIndex(repo, { full: true, graphJsonPath: gPath });
    expect(index.discovery_graph?.producer).toBe("graphify-v1");
    expect(index.discovery_graph?.nodes.find((n) => n.id === "py:auth.verify")?.line).toBe(42);
    expect(index.discovery_graph?.nodes.find((n) => n.id === "ext:jwt")?.kind).toBe("external");

    // Secrets inside external graph.json are redacted by assemble and recorded in warnings
    const secretPath = join(tempDir("ctxhub-sec-"), "graph.json");
    writeFileSync(
      secretPath,
      JSON.stringify({
        nodes: [{ id: "n1", label: FAKE_AWS_KEY, source_file: "a.py" }],
        links: [],
      }),
    );
    const { index: redacted } = await buildIndex(repo, { full: true, graphJsonPath: secretPath });
    expect(JSON.stringify(redacted.discovery_graph)).not.toContain(FAKE_AWS_KEY);
    expect(redacted.warnings.some((w) => w.reason.startsWith("redacted:aws_key"))).toBe(true);
  });
});

describe("normalizeGraphifyJson", () => {
  test("parses NetworkX node-link JSON, source_location L-line, _src/_tgt, and assigns Louvain when community missing", () => {
    const dg = normalizeGraphifyJson({
      directed: true,
      nodes: [
        { id: "go:router.New", label: "NewRouter", source_file: "internal/router.go", source_location: "L15", file_type: "code" },
        { id: "go:auth.Login", label: "Login", source_file: "internal/auth.go", source_location: "L88", file_type: "code" },
        { id: "doc:arch", label: "Architecture", source_file: "docs/arch.md", file_type: "document" },
        { id: "ext:stdlib", label: "net/http", file_type: "external" },
      ],
      links: [
        { _src: "go:router.New", _tgt: "go:auth.Login", relation: "calls", confidence: "EXTRACTED" },
        { source: "doc:arch", target: "go:router.New", relation: "documents", confidence: "INFERRED" },
        { source: "go:router.New", target: "ext:stdlib", relation: "imports", confidence: "EXTRACTED" },
      ],
    });

    expect(dg.version).toBe(1);
    expect(dg.producer).toBe("graphify-v1");
    expect(dg.nodes.find((n) => n.id === "go:router.New")).toMatchObject({ file: "internal/router.go", line: 15, kind: "code", degree: 3 });
    expect(dg.nodes.find((n) => n.id === "doc:arch")?.kind).toBe("document");
    expect(dg.nodes.find((n) => n.id === "ext:stdlib")?.kind).toBe("external");
    expect(dg.edges).toHaveLength(3);
    expect(dg.communities.length).toBeGreaterThanOrEqual(1);
    expect(buildDiscoveryGraphFromGraph({ docs: [], files: [] })).toBeUndefined();
  });
});
