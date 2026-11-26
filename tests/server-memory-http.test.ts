import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import type { IndexJson } from "../engine/types";
import { createUser, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest";
import { ingestWorkNote } from "../src/notes";
import { createApp } from "../src/server";

type App = ReturnType<typeof createApp>;
let db: Database;
let dataDir: string;
let app: App;
let dev: AuthUser;
let tokens: Record<"dev" | "ba", string>;

const REPO = { project: "p", repo: "r1", origin: "git@example.com:org/r1.git", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "" };
const NOTES = { files: [], symbols: [], features: [], tickets: [] };
const SECTIONS = { doing: "đang sửa KhamBenhService", done: "-", decisions: "-", abandoned: "-", pointers: "-", next: "-" };

const codeIndex = (): IndexJson => ({
  engine_version: SERVER_VERSION, repo: "r1", branch: "main", commit: "c2", ancestors: ["c1"],
  indexed_at: "2026-11-02T00:00:00Z", conventions: "his-server", files: ["a.cs", "Service/M02F00720Service.cs"],
  features: [{ code: "M02F00720", module: "M02", name: "Kê đơn", files: ["a.cs"] }],
  endpoints: [], handlers: [], services: [], entities: [], migrations: [], reports: [], tests: [],
  symbols: [{
    id: "a.cs#M02F00720Service.Run", kind: "method", name: "Run", container: "M02F00720Service", signature: "void Run()",
    attributes: [], feature: "M02F00720", loc: { file: "a.cs", line: 3 },
  }, {
    id: "Service/M02F00720Service.cs#M02F00720Service", kind: "class", name: "M02F00720Service", container: "", signature: "class M02F00720Service",
    attributes: [], feature: "M02F00720", loc: { file: "Service/M02F00720Service.cs", line: 1 },
  }],
  calls: [],
  commits: [
    { hash: "c2", date: "2026-11-01T00:00:00Z", author: "Tester", message: "change c2", features: [], jira: [], files: ["a.cs"] },
    { hash: "c1", date: "2026-10-30T00:00:00Z", author: "Tester", message: "change c1", features: [], jira: [], files: ["a.cs"] },
  ],
  docs: [], warnings: [],
} as unknown as IndexJson);

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')");
  tokens = { dev: createUser(db, "hai", "dev").token, ba: createUser(db, "an", "ba").token };
  dev = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "ctxhub-memhttp-"));
  app = createApp({ db, dataDir });
  ingestCodeIndex(db, dataDir, { user: dev, project: "p", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify(codeIndex()))), summary: "s" });
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

function api(method: string, path: string, token: string | null, body?: unknown, raw?: string) {
  const headers: Record<string, string> = token ? { authorization: `Bearer ${token}` } : {};
  if (body !== undefined || raw !== undefined) headers["content-type"] = "application/json";
  return app.fetch(new Request(`http://hub${path}`, { method, headers, body: raw ?? (body === undefined ? undefined : JSON.stringify(body)) }));
}
const noteBody = (over: Record<string, unknown> = {}) => ({
  project: "p", repo: "r1", branch: "main", commit: "c2", session_id: "s1", auto: false, dirty: false, refs: NOTES, sections: SECTIONS, ...over,
});

async function rpc(token: string, method: string, params: unknown = {}) {
  const res = await app.fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  }));
  expect(res.status).toBe(200);
  return (await res.json()) as any;
}
async function tool(token: string, name: string, args: Record<string, unknown>) {
  const body = await rpc(token, "tools/call", { name, arguments: args });
  return { isError: body.result.isError as boolean | undefined, data: JSON.parse(body.result.content[0].text) };
}

describe("memory routes", () => {
  test("every new route returns 401 without a token", async () => {
    const calls: [string, string][] = [
      ["GET", "/api/repo?origin=x"], ["POST", "/api/repos"], ["GET", "/api/state?project=p&repo=r1"],
      ["POST", "/api/recall"], ["GET", "/api/file?project=p&repo=r1&path=a.cs"], ["POST", "/api/note"],
    ];
    for (const [m, path] of calls) {
      const res = await api(m, path, null, m === "POST" ? {} : undefined);
      expect(res.status).toBe(401);
      expect(await res.json()).toEqual({ error: 401, reason: "unauthorized" });
    }
  });

  test("enrol, then look up by origin; unknown origin is 404", async () => {
    const enrol = await api("POST", "/api/repos", tokens.dev, REPO);
    expect(enrol.status).toBe(200);
    expect(await enrol.json()).toMatchObject({ created: true });
    const found = await api("GET", "/api/repo?origin=" + encodeURIComponent("https://example.com/org/r1"), tokens.dev);
    expect(found.status).toBe(200);
    expect(await found.json()).toMatchObject({ project: "p", repo: "r1", default_branch: "main" });
    const miss = await api("GET", "/api/repo?origin=" + encodeURIComponent("https://example.com/other"), tokens.dev);
    expect(miss.status).toBe(404);
    expect(await miss.json()).toEqual({ error: 404, reason: "repo_not_found" });
  });

  test("POST /api/repos: ba gets 403, bad JSON 422, missing origin 422, oversize 413", async () => {
    expect((await api("POST", "/api/repos", tokens.ba, REPO)).status).toBe(403);
    const bad = await api("POST", "/api/repos", tokens.dev, undefined, "{nope");
    expect(bad.status).toBe(422);
    expect(await bad.json()).toEqual({ error: 422, reason: "invalid_json" });
    const missing = await api("POST", "/api/repos", tokens.dev, { ...REPO, origin: undefined });
    expect(await missing.json()).toEqual({ error: 422, reason: "missing_field:origin" });
    const big = await api("POST", "/api/repos", tokens.dev, undefined, JSON.stringify({ x: "a".repeat(300 * 1024) }));
    expect(big.status).toBe(413);
    expect(await big.json()).toEqual({ error: 413, reason: "too_large" });
  });

  test("POST /api/repos refuses unknown conventions and bad exclude, enrolling nothing", async () => {
    const bad = await api("POST", "/api/repos", tokens.dev, { ...REPO, conventions: "rails" });
    expect([bad.status, await bad.json()]).toEqual([422, { error: 422, reason: "invalid_field:conventions" }]);
    const ex = await api("POST", "/api/repos", tokens.dev, { ...REPO, exclude: ["bin", 7] });
    expect([ex.status, await ex.json()]).toEqual([422, { error: 422, reason: "invalid_field:exclude" }]);
    const miss = await api("GET", "/api/repo?origin=" + encodeURIComponent(REPO.origin), tokens.dev);
    expect(miss.status).toBe(404);
  });

  test("state, file and recall return the query results as JSON", async () => {
    await api("POST", "/api/note", tokens.dev, noteBody({ refs: { ...NOTES, files: ["a.cs"], symbols: ["KhamBenhService.Save"] } }));
    const state = await api("GET", "/api/state?project=p&repo=r1", tokens.dev); // no branch: project default
    expect(state.status).toBe(200);
    const stateBody = (await state.json()) as any;
    expect(stateBody.notes.length).toBe(1);

    const file = await api("GET", "/api/file?project=p&repo=r1&path=a.cs", tokens.dev);
    expect(file.status).toBe(200);
    expect(((await file.json()) as any).notes.length).toBe(1);

    const recall = await api("POST", "/api/recall", tokens.dev, { project: "p", repo: "r1", prompt: "tiếp tục làm M02F00720", exclude: [] });
    expect(recall.status).toBe(200);
    const items = ((await recall.json()) as any).items;
    expect(items.length).toBeGreaterThan(0);
    const none = await api("POST", "/api/recall", tokens.dev, { project: "p", repo: "r1", prompt: "zzzz qqqq", exclude: [] });
    expect(none.status).toBe(200);
    expect(await none.json()).toEqual({ items: [] });
  });

  test("empty results map to 404 with the reason; missing fields to 422", async () => {
    const r = await api("GET", "/api/state?project=p&repo=nope", tokens.dev);
    expect([r.status, await r.json()]).toEqual([404, { error: 404, reason: "repo_not_found" }]);
    const p = await api("GET", "/api/state?project=zz&repo=r1", tokens.dev);
    expect([p.status, await p.json()]).toEqual([404, { error: 404, reason: "project_not_found" }]);
    const f = await api("GET", "/api/file?project=p&repo=r1&path=missing.cs", tokens.dev);
    expect([f.status, await f.json()]).toEqual([404, { error: 404, reason: "no_match" }]);
    const m = await api("GET", "/api/state?project=p", tokens.dev);
    expect([m.status, await m.json()]).toEqual([422, { error: 422, reason: "missing_field:repo" }]);
    const rm = await api("POST", "/api/recall", tokens.dev, { project: "p", repo: "r1" });
    expect(await rm.json()).toEqual({ error: 422, reason: "missing_field:prompt" });
  });

  test("POST /api/note stores a note; ba gets 403", async () => {
    const ok = await api("POST", "/api/note", tokens.dev, noteBody());
    expect(ok.status).toBe(200);
    const body = (await ok.json()) as any;
    expect(body.id).toBeGreaterThan(0);
    expect(body.redacted).toBe(0);
    expect((await api("POST", "/api/note", tokens.ba, noteBody())).status).toBe(403);
    const bad = await api("POST", "/api/note", tokens.dev, undefined, "[");
    expect(await bad.json()).toEqual({ error: 422, reason: "invalid_json" });
    const big = await api("POST", "/api/note", tokens.dev, undefined, JSON.stringify({ x: "a".repeat(300 * 1024) }));
    expect(big.status).toBe(413);
  });
});

describe("memory MCP tools", () => {
  test("tools/list has 15 tools, including hub_state, hub_file, hub_note, hub, fast_search", async () => {
    const body = await rpc(tokens.dev, "tools/list");
    const names: string[] = body.result.tools.map((t: { name: string }) => t.name);
    expect(names).toHaveLength(15);
    for (const n of ["hub_state", "hub_file", "hub_note", "hub", "fast_search"]) expect(names).toContain(n);
    const symbol = body.result.tools.find((t: { name: string }) => t.name === "hub_symbol");
    expect(symbol.description).toContain("notes");
  });

  test("hub_note without session_id stores a non-auto note; ba is refused", async () => {
    const r = await tool(tokens.dev, "hub_note", { project: "p", repo: "r1", branch: "main", commit: "c2", refs: NOTES, sections: SECTIONS });
    expect(r.isError).toBeFalsy();
    const row = db.query("SELECT session_id, auto FROM work_notes WHERE submission_id = ?").get(r.data.id) as { session_id: string; auto: number };
    expect(row.session_id).toMatch(/^mcp-/);
    expect(row.auto).toBe(0);
    const denied = await tool(tokens.ba, "hub_note", { project: "p", repo: "r1", branch: "main", commit: "c2", refs: NOTES, sections: SECTIONS });
    expect(denied.isError).toBe(true);
    expect(denied.data.error).toBe(403);
  });

  test("hub_state equals GET /api/state", async () => {
    ingestWorkNote(db, dataDir, dev, noteBody() as any);
    const viaHttp = await (await api("GET", "/api/state?project=p&repo=r1&branch=main", tokens.dev)).json();
    const viaMcp = await tool(tokens.dev, "hub_state", { project: "p", repo: "r1", branch: "main" });
    expect(viaMcp.data).toEqual(viaHttp);
    const viaMcpDefault = await tool(tokens.dev, "hub_state", { project: "p", repo: "r1" });
    expect(viaMcpDefault.data).toEqual(viaHttp);
  });

  test("hub_file equals GET /api/file", async () => {
    const viaHttp = await (await api("GET", "/api/file?project=p&repo=r1&path=a.cs", tokens.dev)).json();
    const viaMcp = await tool(tokens.dev, "hub_file", { project: "p", repo: "r1", path: "a.cs" });
    expect(viaMcp.data).toEqual(viaHttp);
  });

  test("instructions mention hub_state, hub_file and hub_note", async () => {
    const body = await rpc(tokens.dev, "initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "t", version: "1" } });
    for (const n of ["hub_state", "hub_file", "hub_note"]) expect(body.result.instructions).toContain(n);
  });

  test("hub_search finds M02F00720Service from F00720Serv", async () => {
    const r = await tool(tokens.dev, "hub_search", { query: "F00720Serv", project: "p" });
    expect(JSON.stringify(r.data)).toContain("M02F00720Service");
  });
});
