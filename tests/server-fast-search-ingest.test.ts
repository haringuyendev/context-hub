import { afterAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { buildIndex } from "../engine/build.ts";
import { createUser, HttpError } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { enrollRepo } from "../src/repos.ts";
import { createApp } from "../src/server.ts";
import { deleteSubmission } from "../src/submissions.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const FAKE_AWS_KEY = "AKIA" + "1234567890ABCDEF";
const dirs: string[] = [];
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
const tempDir = (prefix: string) => { const d = mkdtempSync(join(tmpdir(), prefix)); dirs.push(d); return d; };

function setupHub() {
  const db = openDb(":memory:");
  const dataDir = tempDir("ctxhub-fs-ing-");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  const dev = createUser(db, "dev1", "dev");
  const ba = createUser(db, "ba1", "ba");
  const devUser = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as { id: number; name: string; role: "dev" };
  return { db, dataDir, devToken: dev.token, baToken: ba.token, devUser, app: createApp({ db, dataDir }) };
}

describe("discovery_graph ingestion in code-index & deleteSubmission", () => {
  test("stores fs_* rows, excludes external nodes from FTS, replaces cleanly, and cleans up on deleteSubmission", async () => {
    const { db, dataDir, devUser } = setupHub();
    const repo = tempDir("ctxhub-his-copy-");
    cpSync(FIXTURE, repo, { recursive: true });
    const { index } = await buildIndex(repo, { full: true });
    index.repo = "mini-his";
    index.branch = "main";
    index.commit = "c1";
    index.discovery_graph!.nodes.push({ id: "ext:lib", label: "SomeExternalLib", kind: "external", community: 0, degree: 1 });
    index.discovery_graph!.edges.push({ src: index.discovery_graph!.nodes[0]!.id, dst: "ext:lib", relation: "imports", confidence: "EXTRACTED" });

    const r1 = ingestCodeIndex(db, dataDir, {
      user: devUser,
      project: "his",
      indexGz: gzipSync(JSON.stringify(index)),
      summary: "initial",
    });
    expect(r1.status).toBe("replaced");
    expect((db.query("SELECT COUNT(*) n FROM fs_meta WHERE submission_id = ?").get(r1.id) as { n: number }).n).toBe(1);
    expect((db.query("SELECT COUNT(*) n FROM fs_node WHERE submission_id = ?").get(r1.id) as { n: number }).n).toBe(index.discovery_graph!.nodes.length);
    // External node must be in fs_node but NOT in fs_node_fts
    expect((db.query("SELECT COUNT(*) n FROM fs_node_fts WHERE fs_node_fts MATCH 'SomeExternalLib'").get() as { n: number }).n).toBe(0);

    // Replacing with commit c2 clears r1's fs_* rows
    index.commit = "c2";
    index.ancestors = ["c1"];
    const r2 = ingestCodeIndex(db, dataDir, {
      user: devUser,
      project: "his",
      indexGz: gzipSync(JSON.stringify(index)),
      summary: "second",
    });
    expect(r2.status).toBe("replaced");
    expect((db.query("SELECT COUNT(*) n FROM fs_node WHERE submission_id = ?").get(r1.id) as { n: number }).n).toBe(0);
    expect((db.query("SELECT COUNT(*) n FROM fs_node WHERE submission_id = ?").get(r2.id) as { n: number }).n).toBeGreaterThan(0);

    // deleteSubmission clears r2's fs_* rows completely
    deleteSubmission(db, dataDir, r2.id);
    expect((db.query("SELECT COUNT(*) n FROM fs_meta").get() as { n: number }).n).toBe(0);
    expect((db.query("SELECT COUNT(*) n FROM fs_node").get() as { n: number }).n).toBe(0);
    expect((db.query("SELECT COUNT(*) n FROM fs_node_fts").get() as { n: number }).n).toBe(0);
    expect((db.query("SELECT COUNT(*) n FROM fs_node_trigram").get() as { n: number }).n).toBe(0);
  });

  test("rejects secrets inside discovery_graph", async () => {
    const { db, dataDir, devUser } = setupHub();
    const repo = tempDir("ctxhub-his-sec-");
    cpSync(FIXTURE, repo, { recursive: true });
    const { index } = await buildIndex(repo, { full: true });
    index.repo = "mini-his";
    index.branch = "main";
    index.commit = "c1";
    index.discovery_graph!.nodes[0]!.label = FAKE_AWS_KEY;

    expect(() =>
      ingestCodeIndex(db, dataDir, {
        user: devUser,
        project: "his",
        indexGz: gzipSync(JSON.stringify(index)),
        summary: "bad",
      }),
    ).toThrow(HttpError);
  });
});

describe("standalone discovery-graph ingestion (HTTP + MCP)", () => {
  test("POST /api/submit-discovery refuses BA and ingests Graphify graph.json for polyglot repo", async () => {
    const { db, devToken, baToken, devUser, app } = setupHub();
    enrollRepo(db, devUser, {
      project: "his", repo: "py-ml", origin: "git@example.com:org/py-ml.git",
      conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
    });

    const graphJson = {
      directed: true,
      nodes: [
        { id: "py:train", label: "train_model", source_file: "ml/train.py", source_location: "L10", file_type: "code" },
        { id: "py:eval", label: "evaluate_auc", source_file: "ml/eval.py", source_location: "L25", file_type: "code" },
      ],
      links: [{ source: "py:train", target: "py:eval", relation: "calls", confidence: "EXTRACTED" }],
    };

    const denied = await app.fetch(new Request("http://hub/api/submit-discovery", {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${baToken}` },
      body: JSON.stringify({ project: "his", repo: "py-ml", graph: graphJson }),
    }));
    expect(denied.status).toBe(403);

    const ok = await app.fetch(new Request("http://hub/api/submit-discovery", {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${devToken}` },
      body: JSON.stringify({ project: "his", repo: "py-ml", commit: "py1", graph: graphJson }),
    }));
    expect(ok.status).toBe(200);
    const body = await ok.json() as { status: string; producer: string; nodes: number };
    expect(body).toMatchObject({ status: "created", producer: "graphify-v1", nodes: 2 });

    // Stale commit rejected from overwriting
    const replaced = await app.fetch(new Request("http://hub/api/submit-discovery", {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${devToken}` },
      body: JSON.stringify({ project: "his", repo: "py-ml", commit: "py2", ancestors: ["py1"], graph: graphJson }),
    }));
    expect((await replaced.json() as { status: string }).status).toBe("replaced");

    const stale = await app.fetch(new Request("http://hub/api/submit-discovery", {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${devToken}` },
      body: JSON.stringify({ project: "his", repo: "py-ml", commit: "py1", graph: graphJson }),
    }));
    expect((await stale.json() as { status: string }).status).toBe("stale");
  });

  test("hub_submit kind discovery-graph logs payload byte size only and rejects secrets", async () => {
    const { db, devToken, app } = setupHub();
    const mcpCall = async (args: Record<string, unknown>) => {
      const res = await app.fetch(new Request("http://hub/mcp", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${devToken}` },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "hub_submit", arguments: args } }),
      }));
      const rpc = await res.json() as { result: { isError?: boolean; content: { text: string }[] } };
      return { isError: !!rpc.result.isError, data: JSON.parse(rpc.result.content[0]!.text) };
    };

    const payloadStr = JSON.stringify({
      nodes: [{ id: "go:main", label: "StartServer", source_file: "cmd/main.go", source_location: "L12" }],
      links: [],
    });
    const r = await mcpCall({
      kind: "discovery-graph", project: "his", repo: "go-gw", commit: "g1", discovery_graph_json: payloadStr,
    });
    expect(r.isError).toBe(false);
    expect(r.data).toMatchObject({ status: "created", producer: "graphify-v1", nodes: 1 });

    const logRow = db.query("SELECT args_json FROM tool_log WHERE tool = 'hub_submit' ORDER BY id DESC LIMIT 1").get() as { args_json: string };
    expect(logRow.args_json).not.toContain("StartServer");
    expect(JSON.parse(logRow.args_json).discovery_graph_json).toEqual({ bytes: Buffer.byteLength(payloadStr) });

    const bad = await mcpCall({
      kind: "discovery-graph", project: "his", repo: "go-gw",
      discovery_graph_json: JSON.stringify({ nodes: [{ id: "x", label: FAKE_AWS_KEY }], links: [] }),
    });
    expect(bad.isError).toBe(true);
    expect(bad.data.error).toBe(422);
    expect(bad.data.reason).toBe("secret_found");
  });
});
