/**
 * A hub filled with a hand-made index (through `ingestCodeIndex`) and a way to call its MCP tools,
 * for tests that need scale: many features, endpoints, repos and branches.
 */
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import type { IndexJson } from "../engine/types";
import { createUser, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest";
import { createApp } from "../src/server";

export type HubOptions = { features?: number; endpointsPerFeature?: number; repos?: number; branchesPerRepo?: number; index?: Partial<IndexJson> };
export type HubCall = (name: string, args?: object) => Promise<{ data: any; isError: boolean; text: string }>;

const dirs: string[] = [];
process.on("exit", () => {
  for (const d of dirs) rmSync(d, { recursive: true, force: true });
});

function tempDir(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}

function syntheticIndex(over: Partial<IndexJson>): IndexJson {
  return {
    engine_version: SERVER_VERSION, repo: "synthetic", branch: "main", commit: "c1", ancestors: [],
    indexed_at: "2026-10-27T00:00:00Z", conventions: "his-server", files: [],
    features: [], endpoints: [], handlers: [], services: [], entities: [], migrations: [], reports: [], tests: [],
    symbols: [], calls: [], commits: [], docs: [], warnings: [],
    ...over,
  };
}

const code = (i: number) => `M${String(Math.floor(i / 100) + 1).padStart(2, "0")}F${String(i + 1).padStart(5, "0")}`;

export function syntheticHub(opts: HubOptions = {}): { db: Database; app: ReturnType<typeof createApp>; token: string; dataDir: string; call: HubCall } {
  const { features = 3, endpointsPerFeature = 2, repos = 1, branchesPerRepo = 1, index: extra = {} } = opts;
  const db = openDb(":memory:");
  const dataDir = tempDir("ctxhub-hub-syn-");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('syn', 'Synthetic', 'main')");
  const { token } = createUser(db, "dev1", "dev");
  const user = db.query("SELECT id, name, role FROM users WHERE name = ?").get("dev1") as AuthUser;

  const loc = (file: string) => ({ file, line: 1 });
  for (let r = 0; r < repos; r++) {
    for (let b = 0; b < branchesPerRepo; b++) {
      const index = syntheticIndex({
        repo: r === 0 ? "synthetic" : `synthetic-${r + 1}`,
        branch: b === 0 ? "main" : `branch-${b + 1}`,
        features: Array.from({ length: features }, (_, i) => ({
          code: code(i), module: code(i).slice(0, 3), name: `Tính năng ${i + 1}`, files: [`F${i + 1}.cs`],
        })),
        endpoints: Array.from({ length: features }, (_, i) =>
          Array.from({ length: endpointsPerFeature }, (_, e) => ({
            verb: "GET", route: `api/${code(i)}/action${e + 1}`, controller: `${code(i)}Controller`,
            method: `Action${e + 1}`, feature: code(i), loc: loc(`F${i + 1}.cs`),
          }))).flat(),
        ...extra,
      });
      const indexGz = Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
      ingestCodeIndex(db, dataDir, { user, project: "syn", indexGz, summary: "s" });
    }
  }

  const app = createApp({ db, dataDir });
  const call: HubCall = async (name, args = {}) => {
    const res = await app.fetch(new Request("http://hub/mcp", {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
    }));
    const body = (await res.json()) as { result: { isError?: boolean; content: { text: string }[] } };
    const text = body.result.content[0].text;
    let data: any;
    try {
      data = JSON.parse(text);
    } catch {
      data = undefined;
    }
    return { data, isError: !!body.result.isError, text };
  };
  return { db, app, token, dataDir, call };
}
