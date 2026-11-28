/**
 * A hub (the `ctxhub serve` binary) filled with a hand-made index (through `POST /api/submit`) and a way to call its MCP tools,
 * for tests that need scale: many features, endpoints, repos and branches.
 */
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Database } from "bun:sqlite";
import { admin, freePort, onTeardown, spawnHub, tokenOf } from "./plugin-hook-harness";

// Shapes of the index the hub accepts (hub/crates/core/src/format.rs); the helper builds them by hand, so they stay loose here.
type Graph = Record<string, any>;
type IndexJson = Record<string, any>;

/** The `engine_version` of the hand-made indexes: the hub refuses an index whose major number differs from its own crate version (hub/Cargo.toml, 0.x). */
const SERVER_VERSION = "0.1.0";
export type AuthUser = { id: number; name: string; role: string };

export type SessionOptions = { sessions: number; recordsPerSession: number; text?: (session: number, record: number) => string };
export type HubOptions = {
  features?: number; endpointsPerFeature?: number; repos?: number; branchesPerRepo?: number; index?: Partial<IndexJson>;
  /** Session records posted by the dev user for repo "synthetic", branch "main". */
  sessions?: SessionOptions;
};
export type HubCall = (name: string, args?: object) => Promise<{ data: any; isError: boolean; text: string }>;

const dirs: string[] = [];
const dbs: Database[] = [];
// the harness kills the hubs after each test file; this closes their files and removes the temporary folders
onTeardown(() => {
  for (const db of dbs.splice(0)) try { db.close(); } catch { /* already closed */ }
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** Runs in a `bun` process, so `syntheticHub` can stay synchronous: waits for the hub, then posts every request of the plan file. */
const SEED = `
const { url, token, plan } = JSON.parse(await Bun.file(process.env.SEED_ARGS).text());
for (let i = 0; i < 400; i++) {
  if (await fetch(url + "/health").then((r) => r.ok, () => false)) break;
  await Bun.sleep(25);
}
for (const step of JSON.parse(await Bun.file(plan).text())) {
  const headers = { authorization: "Bearer " + token };
  let res;
  if (step.index) {
    const form = new FormData();
    form.set("kind", "code-index");
    form.set("project", "syn");
    form.set("summary", "s");
    form.set("index", new Blob([Buffer.from(step.index, "base64")]), "index.json.gz");
    res = await fetch(url + "/api/submit", { method: "POST", headers, body: form });
  } else {
    res = await fetch(url + "/api/session/records", { method: "POST", headers: { ...headers, "content-type": "application/json" }, body: JSON.stringify(step.records) });
  }
  if (res.status !== 200) throw new Error(res.status + " " + (await res.text()));
}
`;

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

export function syntheticHub(opts: HubOptions = {}): { db: Database; app: { fetch: (req: Request) => Promise<Response> }; token: string; dataDir: string; user: AuthUser; call: HubCall; stop: () => void } {
  const { features = 3, endpointsPerFeature = 2, repos = 1, branchesPerRepo = 1, index: extra = {} } = opts;
  const dataDir = tempDir("ctxhub-hub-syn-");
  admin(dataDir, "project", "add", "syn", "Synthetic", "--default-branch", "main");
  const token = tokenOf(admin(dataDir, "user", "add", "dev1", "--role", "dev"));
  const port = freePort();
  const url = `http://127.0.0.1:${port}`;
  const server = spawnHub(dataDir, port);

  // what the hub is filled with: code indexes (`POST /api/submit`) and session records (`POST /api/session/records`)
  const plan: ({ index: string } | { records: object })[] = [];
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
      plan.push({ index: Buffer.from(Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)))).toString("base64") });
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
        plan.push({ records: { agent: "claude-code", session: `syn-${s}`, project: "syn", repo: "synthetic", branch: "main", head: "c1", records } });
      }
    }
  }
  const planFile = join(tempDir("ctxhub-hub-plan-"), "plan.json");
  const argsFile = join(tempDir("ctxhub-hub-plan-"), "args.json");
  writeFileSync(planFile, JSON.stringify(plan));
  writeFileSync(argsFile, JSON.stringify({ url, token, plan: planFile }));
  const seeded = Bun.spawnSync([process.execPath, "-e", SEED], { env: { ...process.env, SEED_ARGS: argsFile } as Record<string, string>, stdout: "pipe", stderr: "pipe" });
  if (seeded.exitCode !== 0) throw new Error(`seeding the hub: ${seeded.stderr.toString()}`);

  // the hub's own file: tests that need a state the API cannot make change it directly
  const db = new Database(join(dataDir, "hub.sqlite"));
  db.run("PRAGMA busy_timeout = 5000");
  dbs.push(db);
  const user = db.query("SELECT id, name, role FROM users WHERE name = ?").get("dev1") as AuthUser;

  /** The `app.fetch` of the old in-process hub: the same request, sent to the server process. */
  const app = {
    fetch: async (req: Request) => {
      const u = new URL(req.url);
      return fetch(url + u.pathname + u.search, { method: req.method, headers: req.headers, body: req.method === "GET" ? undefined : await req.text() });
    },
  };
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
  /** Kills this hub and closes its file; the folders go when the test file ends. */
  const stop = () => {
    server.kill("SIGKILL");
    try { db.close(); } catch { /* already closed */ }
  };
  return { db, app, token, dataDir, user, call, stop };
}
