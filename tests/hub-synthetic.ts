/**
 * A hub filled with a hand-made index (through `ingestCodeIndex`) and a way to call its MCP tools,
 * for tests that need scale: many features, endpoints, repos and branches.
 */
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import type { Graph } from "../engine/graph/types";
import type { IndexJson } from "../engine/types";
import { createUser, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest";
import { ingestRecords } from "../src/sessions";
import { createApp } from "../src/server";

export type SessionOptions = { sessions: number; recordsPerSession: number; text?: (session: number, record: number) => string };
export type HubOptions = {
  features?: number; endpointsPerFeature?: number; repos?: number; branchesPerRepo?: number; index?: Partial<IndexJson>;
  /** Session records posted by the dev user for repo "synthetic", branch "main". */
  sessions?: SessionOptions;
};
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

/**
 * A code graph with one target (`Target.Run`) that `callers` symbols call, and `flows` flows through the first callers.
 * Every symbol mentions "kê đơn thuốc" so a keyword query finds flows and symbols.
 */
export function syntheticGraph(callers: number, flows: number): Graph {
  const sym = (id: string, qualified: string, i: number) => ({
    id, kind: "method" as const, name: qualified.split(".").at(-1)!, qualified, file: `G${i}.cs`, line: 3, end_line: 9,
    summary: `kê đơn thuốc bước ${i}`, module: "M01",
  });
  const symbols = [sym("g-target", "Target.Run", 0), ...Array.from({ length: callers }, (_, i) => sym(`g-c${i}`, `Svc${i}.Call`, i + 1))];
  return {
    files: [], symbols,
    edges: Array.from({ length: callers }, (_, i) => ({ src: `g-c${i}`, dst: "g-target", kind: "calls" as const, confidence: "high" as const, reason: "declared" as const })),
    routes: [], entities: [], unresolved: [], contracts: [],
    flows: Array.from({ length: flows }, (_, i) => ({
      id: `flow-${i}`, label: `Luồng kê đơn thuốc ${i}`, entry: `g-c${i}`, terminal: "g-target", kind: "http" as const, steps: [`g-c${i}`, "g-target"],
    })),
  };
}

const code = (i: number) => `M${String(Math.floor(i / 100) + 1).padStart(2, "0")}F${String(i + 1).padStart(5, "0")}`;

export function syntheticHub(opts: HubOptions = {}): { db: Database; app: ReturnType<typeof createApp>; token: string; dataDir: string; user: AuthUser; call: HubCall } {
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

  const sess = opts.sessions;
  if (sess) {
    const at = new Date().toISOString();
    for (let s = 0; s < sess.sessions; s++) {
      for (let from = 0; from < sess.recordsPerSession; from += 200) {
        const records = Array.from({ length: Math.min(200, sess.recordsPerSession - from) }, (_, k) => ({
          seq: from + k + 1, kind: "user", label: "human", at,
          text: sess.text ? sess.text(s, from + k) : `bản ghi ${s}.${from + k} ${"nội dung dài ".repeat(10)}`,
        }));
        ingestRecords(db, user, { agent: "claude-code", session: `syn-${s}`, project: "syn", repo: "synthetic", branch: "main", head: "c1", records } as any);
      }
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
  return { db, app, token, dataDir, user, call };
}
