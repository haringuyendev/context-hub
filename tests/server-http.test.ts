import { afterAll, beforeAll, describe, expect, spyOn, test } from "bun:test";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser, revokeUser } from "../src/auth";
import { openDb } from "../src/db";
import { INSTRUCTIONS } from "../src/mcp";
import { createApp } from "../src/server";

type App = ReturnType<typeof createApp>;
const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const SERVICE = "HIS.Server/Service/M02/M02F00720Service.cs";
const TOOLS = [
  "hub_projects", "hub_features", "hub_search", "hub_feature", "hub_symbol",
  "hub_impact", "hub_timeline", "hub_get", "hub_submit_document", "hub_submit", "hub_state", "hub_file", "hub_note",
];
const dirs: string[] = [];

function tempDir(prefix: string): string {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}

async function git(cwd: string, ...args: string[]): Promise<void> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "ignore", stderr: "pipe" });
  const [err, code] = await Promise.all([new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
}

const gz = (index: IndexJson) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));

let v1: IndexJson; // fixture at its first commit
let v2: IndexJson; // next commit on the same branch

beforeAll(async () => {
  delete process.env.CTXHUB_WORKDIR;
  const repo = tempDir("ctxhub-http-repo-");
  cpSync(FIXTURE, repo, { recursive: true });
  await git(repo, "init", "-q", "-b", "main");
  await git(repo, "config", "user.name", "Tester");
  await git(repo, "config", "user.email", "t@example.com");
  await git(repo, "config", "commit.gpgsign", "false");
  await git(repo, "remote", "add", "origin", "https://example.com/his-server.git");
  await git(repo, "add", "-A");
  await git(repo, "commit", "-q", "-m", "feat(M02F00720): kê đơn");
  v1 = (await buildIndex(repo, {})).index;
  const service = join(repo, SERVICE);
  writeFileSync(service, readFileSync(service, "utf8").replace("_db.Add(entity);", "_db.Add(entity); // v2"));
  await git(repo, "commit", "-q", "-am", "fix(M02F00720): v2");
  v2 = (await buildIndex(repo, {})).index;
});

afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

function hub(): { db: Database; app: App; tokens: Record<"ba" | "dev" | "gone", string> } {
  const db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  const tokens = {
    ba: createUser(db, "ba1", "ba").token,
    dev: createUser(db, "dev1", "dev").token,
    gone: createUser(db, "gone", "dev").token,
  };
  revokeUser(db, "gone");
  return { db, app: createApp({ db, dataDir: tempDir("ctxhub-http-data-") }), tokens };
}

function submitIndex(app: App, token: string | null, fields: { project?: string; summary?: string; index?: Uint8Array }) {
  const form = new FormData();
  form.set("kind", "code-index");
  if (fields.project !== undefined) form.set("project", fields.project);
  if (fields.summary !== undefined) form.set("summary", fields.summary);
  if (fields.index) form.set("index", new Blob([new Uint8Array(fields.index)]), "index.json.gz");
  const headers: Record<string, string> = token ? { authorization: `Bearer ${token}` } : {};
  return app.fetch(new Request("http://hub/api/submit", { method: "POST", headers, body: form }));
}

function mcp(app: App, token: string | null, method: string, params: unknown = {}) {
  const headers: Record<string, string> = {
    "content-type": "application/json",
    accept: "application/json, text/event-stream",
  };
  if (token) headers.authorization = `Bearer ${token}`;
  return app.fetch(new Request("http://hub/mcp", {
    method: "POST", headers, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  }));
}

type ToolResult = { isError?: boolean; data: any };

async function call(app: App, token: string, name: string, args: Record<string, unknown>): Promise<ToolResult> {
  const res = await mcp(app, token, "tools/call", { name, arguments: args });
  expect(res.status).toBe(200);
  const body = (await res.json()) as { result: { isError?: boolean; content: { type: string; text: string }[] } };
  return { isError: body.result.isError, data: JSON.parse(body.result.content[0].text) };
}

describe("GET /health", () => {
  test("answers without a token", async () => {
    const res = await hub().app.fetch(new Request("http://hub/health"));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ ok: true });
  });
});

describe("authentication", () => {
  const { app, tokens } = hub();

  test("/mcp without a token → 401", async () => {
    const res = await mcp(app, null, "tools/list");
    expect(res.status).toBe(401);
    expect(await res.json()).toEqual({ error: 401, reason: "unauthorized" });
  });

  test("/mcp with an unknown or revoked token → 401", async () => {
    for (const token of ["ch_" + "x".repeat(32), tokens.gone]) {
      const res = await mcp(app, token, "tools/list");
      expect(res.status).toBe(401);
      expect(await res.json()).toEqual({ error: 401, reason: "unauthorized" });
    }
  });

  test("/api/submit without a token → 401", async () => {
    const res = await submitIndex(app, null, { project: "his", summary: "s", index: gz(v1) });
    expect(res.status).toBe(401);
    expect(await res.json()).toEqual({ error: 401, reason: "unauthorized" });
  });
});

describe("POST /api/submit", () => {
  const { app, tokens } = hub();

  test("ba → 403 role ba không được phép", async () => {
    const res = await submitIndex(app, tokens.ba, { project: "his", summary: "s", index: gz(v1) });
    expect(res.status).toBe(403);
    expect(await res.json()).toEqual({ error: 403, reason: "role ba không được phép" });
  });

  test("dev submits the fixture index → 200 replaced", async () => {
    const res = await submitIndex(app, tokens.dev, { project: "his", summary: "Kê đơn M02F00720", index: gz(v1) });
    expect(res.status).toBe(200);
    const body = (await res.json()) as { id: number; status: string };
    expect(body.status).toBe("replaced");
    expect(body.id).toBeGreaterThan(0);
  });

  test("newer commit → 200 replaced, then the older one again → 409 stale", async () => {
    const newer = await submitIndex(app, tokens.dev, { project: "his", summary: "v2", index: gz(v2) });
    expect(newer.status).toBe(200);
    expect(((await newer.json()) as { status: string }).status).toBe("replaced");
    const old = await submitIndex(app, tokens.dev, { project: "his", summary: "cũ", index: gz(v1) });
    expect(old.status).toBe(409);
    const body = (await old.json()) as { id: number; status: string };
    expect(body).toEqual({ id: expect.any(Number), status: "stale" });
  });

  test("a commit outside the known history → 200 divergent", async () => {
    const other = { ...v2, commit: "f".repeat(40), ancestors: [] };
    const res = await submitIndex(app, tokens.dev, { project: "his", summary: "nhánh lạ", index: gz(other) });
    expect(res.status).toBe(200);
    expect(((await res.json()) as { status: string }).status).toBe("divergent");
  });

  test("missing summary → 422 missing_field:summary", async () => {
    const res = await submitIndex(app, tokens.dev, { project: "his", index: gz(v1) });
    expect(res.status).toBe(422);
    expect(await res.json()).toEqual({ error: 422, reason: "missing_field:summary" });
  });

  test("unknown project → 404 project_not_found", async () => {
    const res = await submitIndex(app, tokens.dev, { project: "nope", summary: "s", index: gz(v1) });
    expect(res.status).toBe(404);
    expect(await res.json()).toEqual({ error: 404, reason: "project_not_found" });
  });
});

describe("request size limits", () => {
  const { app, tokens } = hub();
  const BA_MCP_LIMIT = Math.ceil((10 * 1024 * 1024 * 4) / 3) + 1024 * 1024;
  const sized = (path: string, token: string, length: number, body: string, type: string) =>
    app.fetch(new Request(`http://hub${path}`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${token}`, "content-type": type, "content-length": String(length),
        accept: "application/json, text/event-stream",
      },
      body,
    }));
  const list = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} });

  test("/mcp: a body over the ba limit → 413 for ba, accepted for dev", async () => {
    const ba = await sized("/mcp", tokens.ba, BA_MCP_LIMIT + 1, list, "application/json");
    expect(ba.status).toBe(413);
    expect(await ba.json()).toEqual({ error: 413, reason: "too_large" });
    const dev = await sized("/mcp", tokens.dev, BA_MCP_LIMIT + 1, list, "application/json");
    expect(dev.status).toBe(200);
  });

  test("/api/submit: a body over 50MB → 413 too_large", async () => {
    const res = await sized("/api/submit", tokens.dev, 50 * 1024 * 1024 + 1, "x", "multipart/form-data; boundary=b");
    expect(res.status).toBe(413);
    expect(await res.json()).toEqual({ error: 413, reason: "too_large" });
  });

  test("/api/submit: a malformed multipart body → 422 invalid_multipart", async () => {
    const res = await sized("/api/submit", tokens.dev, 7, "garbage", "multipart/form-data; boundary=b");
    expect(res.status).toBe(422);
    expect(await res.json()).toEqual({ error: 422, reason: "invalid_multipart" });
  });
});

describe("MCP over /mcp", () => {
  const { db, app, tokens } = hub();
  let calls = 0;
  const tool = (token: string, name: string, args: Record<string, unknown>) => {
    calls++;
    return call(app, token, name, args);
  };

  beforeAll(async () => {
    const res = await submitIndex(app, tokens.dev, { project: "his", summary: "Kê đơn M02F00720", index: gz(v1) });
    expect(res.status).toBe(200);
  });

  test("initialize: instructions carry the product rules and the caller's role", async () => {
    expect(INSTRUCTIONS.split("\n")).toHaveLength(11);
    for (const role of ["ba", "dev"] as const) {
      const res = await mcp(app, tokens[role], "initialize", {
        protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "test", version: "1" },
      });
      expect(res.status).toBe(200);
      const { instructions } = ((await res.json()) as { result: { instructions: string } }).result;
      expect(instructions).toBe(`${INSTRUCTIONS}\nNgười đang hỏi có vai: ${role}.`);
      for (const phrase of ["hub chưa có thông tin này", "Gợi ý task cho dev", "resolution: by-name", "có thể", "hub_features"]) {
        expect(instructions).toContain(phrase);
      }
    }
  });

  test("tools/list has the old hub tools plus hub and fast_search", async () => {
    const res = await mcp(app, tokens.ba, "tools/list");
    const body = (await res.json()) as { result: { tools: { name: string; description: string }[] } };
    expect(body.result.tools.map((t) => t.name).sort()).toEqual([...TOOLS, "hub", "fast_search"].sort());
    const symbol = body.result.tools.find((t) => t.name === "hub_symbol")!;
    expect(symbol.description).toContain("ambiguous");
    expect(symbol.description).toContain("candidates");
    const reads = body.result.tools.filter((t) => !t.name.startsWith("hub_submit") && t.name !== "hub_note" && t.name !== "hub");
    expect(reads).toHaveLength(11);
    for (const t of reads) expect(t.description).toContain("hub chưa có thông tin này");
  });

  test("hub_feature → JSON with endpoints; hub_get reads one of their sources", async () => {
    const r = await tool(tokens.ba, "hub_feature", { project: "his", code: "M02F00720" });
    expect(r.isError).toBeFalsy();
    expect(r.data.endpoints.length).toBeGreaterThanOrEqual(1);
    const rows = await tool(tokens.ba, "hub_feature", { project: "his", code: "M02F00720", section: "endpoints" });
    const src = await tool(tokens.ba, "hub_get", { ref: (rows.data.items ?? rows.data)[0].ref });
    expect(src.isError).toBeFalsy();
    expect(src.data.text).toContain("CUPrescription");
  });

  test("read tools answer with JSON; unknown project is an Empty, not an error", async () => {
    const projects = await tool(tokens.ba, "hub_projects", {});
    expect(projects.data.map((p: { slug: string }) => p.slug)).toEqual(["his"]);
    const features = await tool(tokens.ba, "hub_features", { project: "his" });
    expect(features.data.map((f: { code: string }) => f.code)).toContain("M02F00720");
    const hits = await tool(tokens.ba, "hub_search", { query: "m02f00720", project: "his" });
    expect((hits.data.items ?? hits.data).length).toBeGreaterThanOrEqual(1);
    const impact = await tool(tokens.dev, "hub_impact", { project: "his", target: "M02F00720Commands.CUPrescription" });
    expect(impact.data.resolution).toBe("by-name");
    const missing = await tool(tokens.ba, "hub_features", { project: "nope" });
    expect(missing.isError).toBeFalsy();
    expect(missing.data).toEqual({ items: [], reason: "project_not_found" });
  });

  test("hub_symbol with an ambiguous name → candidates", async () => {
    const r = await tool(tokens.ba, "hub_symbol", { project: "his", name: "CUPrescription" });
    expect(r.data.reason).toBe("ambiguous");
    expect(r.data.candidates.length).toBe(2);
  });

  test("hub_timeline with an unparseable since → isError 422 invalid_since", async () => {
    const r = await tool(tokens.ba, "hub_timeline", { project: "his", since: "hôm qua" });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 422, reason: "invalid_since" });
  });

  test("hub_submit with a ba token → isError 403", async () => {
    const r = await tool(tokens.ba, "hub_submit", {
      kind: "session-note", project: "his", repo: "r", branch: "main", commit: "abc", text: "ghi chú",
    });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 403, reason: "role ba không được phép" });
  });

  test("hub_submit code-index without summary → 422 missing_field:summary", async () => {
    const r = await tool(tokens.dev, "hub_submit", {
      kind: "code-index", project: "his", index_gz_base64: Buffer.from(gz(v2)).toString("base64"),
    });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 422, reason: "missing_field:summary" });
  });

  test("hub_submit code-index and session-note with a dev token", async () => {
    const index = await tool(tokens.dev, "hub_submit", {
      kind: "code-index", project: "his", summary: "v2", index_gz_base64: Buffer.from(gz(v2)).toString("base64"),
    });
    expect(index.data).toEqual({ id: expect.any(Number), status: "replaced", warnings: expect.any(Array) });
    const note = await tool(tokens.dev, "hub_submit", {
      kind: "session-note", project: "his", repo: v2.repo, branch: "main", commit: v2.commit, text: "Đã sửa Save",
    });
    expect(note.data).toEqual({ id: expect.any(Number) });
  });

  const SPEC = "# Kê đơn\n\nNội dung bí mật-không-log M02F00720: bác sĩ chỉ định thuốc.\n";

  test("hub_submit_document with a ba token, .md text → { id, chunks ≥ 1 }", async () => {
    const r = await tool(tokens.ba, "hub_submit_document", { project: "his", filename: "spec.md", content: SPEC });
    expect(r.isError).toBeFalsy();
    expect(r.data.id).toBeGreaterThan(0);
    expect(r.data.chunks).toBeGreaterThanOrEqual(1);
  });

  test("hub_submit_document over 10MB once decoded → isError 413 too_large", async () => {
    const big = Buffer.alloc(10 * 1024 * 1024 + 1, 0x61).toString("base64");
    const r = await tool(tokens.ba, "hub_submit_document", { project: "his", filename: "big.md", content: big, encoding: "base64" });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 413, reason: "too_large" });
  });

  test("tool_log has one row per tool call and never the raw payloads", () => {
    const rows = db.query("SELECT tool, args_json FROM tool_log").all() as { tool: string; args_json: string }[];
    expect(rows).toHaveLength(calls);
    const all = rows.map((r) => r.args_json).join("\n");
    expect(all).not.toContain("bí mật-không-log");
    expect(all).not.toContain("Đã sửa Save");
    const doc = rows.find((r) => r.tool === "hub_submit_document")!;
    expect(JSON.parse(doc.args_json).content).toEqual({ bytes: Buffer.byteLength(SPEC) });
  });
});

describe("internal errors", () => {
  test("HTTP route and MCP tool answer 500 internal without a stack", async () => {
    const { db, app, tokens } = hub();
    db.run("DROP TABLE features");
    db.run("DROP TABLE submissions");
    const stderr = spyOn(console, "error").mockImplementation(() => {});
    try {
      const res = await submitIndex(app, tokens.dev, { project: "his", summary: "s", index: gz(v1) });
      expect(res.status).toBe(500);
      expect(await res.text()).toBe(JSON.stringify({ error: 500, reason: "internal" }));
      const r = await call(app, tokens.dev, "hub_projects", {});
      expect(r.isError).toBe(true);
      expect(r.data).toEqual({ error: 500, reason: "internal" });
      expect(stderr).toHaveBeenCalled();
    } finally {
      stderr.mockRestore();
    }
  });
});
