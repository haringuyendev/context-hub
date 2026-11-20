/**
 * docs/data-format.md against src/format.ts and the server's validators.
 *
 * Shape this test expects from the document (change the document, not the parser):
 *  - one `## ` heading per kind of data, ending with the kind key in backticks, e.g. "## Ghi chú công việc (`work-note`)";
 *  - under that heading, one table whose header row is
 *    `| Trường | Kiểu | Bắt buộc | Giới hạn và ghi chú |`;
 *  - each data row starts with the field name in backticks, and its "Bắt buộc" cell is exactly `có` or `không`.
 * Rows under any other `## ` heading are ignored. Only top-level fields have rows; nested keys are
 * described in the notes cell of their parent row.
 *
 * Returned shapes (the part "Dữ liệu hub trả về") use the same layout one level down: one `### ` heading per
 * shape ending with the shape key in backticks, then a table whose header row is
 * `| Trường | Kiểu | Có mặt | Ghi chú |` and whose "Có mặt" cell is exactly `luôn có` or `tùy chọn`.
 */
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { FIELDS, FORMAT_VERSION } from "../src/format";
import { INDEX_FIELD_NAMES, isValidIndex } from "../src/ingest-rows";
import { ingestCodeIndex } from "../src/ingest";
import {
  KNOWLEDGE_FIELD_NAMES, MAX_BODY_CHARS, MAX_KEY_CHARS, MAX_REF_CHARS, MAX_REFS, MAX_TITLE_CHARS, putKnowledge, type KnowledgeInput,
} from "../src/knowledge";
import { DOCUMENT_FIELD_NAMES, DOCUMENT_MAX_BYTES, SESSION_NOTE_FIELD_NAMES } from "../src/mcp";
import { AGENT_MAX_CHARS, ingestWorkNote, MAX_PROSE_CHARS, WORK_NOTE_FIELD_NAMES, type WorkNoteInput } from "../src/notes";
import { enrollRepo, REPO_FIELD_NAMES, REPO_OPTION_NAMES, type RepoConfig } from "../src/repos";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { cpSync, writeFileSync } from "node:fs";
import { createApp } from "../src/server";
import { contextOf, startHarness } from "./plugin-hook-harness";

const DOC = readFileSync(join(import.meta.dir, "..", "docs", "data-format.md"), "utf8");
const dirs: string[] = [];
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
const tempDir = () => { const d = mkdtempSync(join(tmpdir(), "ctxhub-format-")); dirs.push(d); return d; };

type Row = { name: string; required: boolean };

/** Tables under the headings of one level (2: received kinds, 3: returned shapes); "có" and "luôn có" mean always. */
function docTables(md: string, level: 2 | 3): Record<string, Row[]> {
  const tables: Record<string, Row[]> = {};
  let kind: string | null = null;
  for (const line of md.split("\n")) {
    const heading = /^(#{2,3}) /.exec(line);
    if (heading) {
      kind = heading[1].length === level ? /\(`([a-z-]+)`\)\s*$/.exec(line)?.[1] ?? null : null;
      if (kind) tables[kind] = [];
      continue;
    }
    const row = kind ? /^\|\s*`([^`]+)`\s*\|[^|]*\|\s*(có|không|luôn có|tùy chọn)\s*\|/.exec(line) : null;
    if (kind && row) tables[kind].push({ name: row[1], required: row[2] === "có" || row[2] === "luôn có" });
  }
  return tables;
}

const names = (rows: Row[]) => rows.map((r) => r.name).sort();

describe("docs/data-format.md", () => {
  test("every field in docs/data-format.md is in FIELDS and every field in FIELDS is in the doc", () => {
    const doc = docTables(DOC, 2);
    expect(Object.keys(doc).sort()).toEqual(Object.keys(FIELDS).sort());
    for (const kind of Object.keys(FIELDS)) {
      expect(names(doc[kind])).toEqual(names(FIELDS[kind]));
      for (const f of FIELDS[kind]) expect(doc[kind].find((r) => r.name === f.name)?.required).toBe(f.required);
    }
  });

  test("the document states the format version and the limits the code enforces", () => {
    expect(DOC).toContain(`phiên bản định dạng: ${FORMAT_VERSION}`);
    for (const limit of [MAX_PROSE_CHARS, MAX_TITLE_CHARS, MAX_BODY_CHARS, MAX_KEY_CHARS, MAX_REFS, MAX_REF_CHARS, AGENT_MAX_CHARS, DOCUMENT_MAX_BYTES / (1024 * 1024)]) {
      expect(DOC).toContain(String(limit));
    }
    expect(DOC).toContain("/api/format");
  });

  test("no field name contains an agent's event or tool name", () => {
    const banned = ["SessionStart", "UserPromptSubmit", "PostToolUse", "PreToolUse", "Stop", "SessionEnd", "hook_event_name", "tool_name"];
    const all = [...Object.values(FIELDS).flat().map((f) => f.name), ...Object.values({ ...docTables(DOC, 2), ...docTables(DOC, 3) }).flat().map((f) => f.name)];
    expect(all.length).toBeGreaterThan(0);
    for (const name of all) for (const b of banned) expect(name).not.toContain(b);
  });
});

// ---- FIELDS against the validators ----

const copy = <T>(x: T): T => structuredClone(x);
const without = <T extends Record<string, unknown>>(o: T, key: string): Partial<T> => { const c = { ...o }; delete c[key]; return c; };
/** A sample value, or a loud failure: a field without a sample would silently prove nothing. */
const val = (sample: Record<string, unknown>, name: string): unknown => {
  if (sample[name] === undefined) throw new Error(`no sample value for field "${name}"`);
  return copy(sample[name]);
};
const pick = (sample: Record<string, unknown>, rows: Row[], required: boolean) =>
  Object.fromEntries(rows.filter((r) => r.required === required).map((r) => [r.name, val(sample, r.name)]));

function hubDb(withRepo = true): { db: Database; dev: AuthUser; dataDir: string } {
  const db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "dev1", "dev");
  const dev = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
  if (withRepo) enrollRepo(db, dev, { project: "his", repo: "his-server", origin: "git@example.com:org/his-server.git", conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" });
  return { db, dev, dataDir: tempDir() };
}

function mcpHub() {
  const { db, dataDir } = hubDb();
  const token = createUser(db, "dev2", "dev").token;
  return { db, app: createApp({ db, dataDir }), token };
}

type App = ReturnType<typeof createApp>;
async function rpc(app: App, token: string, method: string, params: unknown = {}): Promise<any> {
  const res = await app.fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  }));
  return res.json();
}
/** True when the MCP tool call is not refused (neither a protocol error nor an error result). */
async function toolOk(app: App, token: string, name: string, args: Record<string, unknown>): Promise<boolean> {
  const body = await rpc(app, token, "tools/call", { name, arguments: args });
  return !body.error && !body.result?.isError;
}
async function toolData(app: App, token: string, name: string, args: Record<string, unknown>): Promise<any> {
  const body = await rpc(app, token, "tools/call", { name, arguments: args });
  return JSON.parse(body.result.content[0].text);
}

const reject = (fn: () => unknown) => { try { fn(); } catch (e) { expect(e).toBeInstanceOf(HttpError); return; } throw new Error("accepted, expected a refusal"); };

describe("FIELDS against the validators", () => {
  test("index: required fields accepted, each one removed is rejected, optional fields accepted", () => {
    const lists = ["files", "features", "endpoints", "handlers", "services", "entities", "migrations", "reports", "tests", "symbols", "calls", "commits", "docs", "warnings"];
    const sample: Record<string, unknown> = {
      engine_version: "1", repo: "his-server", branch: "main", commit: "abc123", ancestors: [],
      indexed_at: "2026-01-01T00:00:00Z", conventions: "generic", ...Object.fromEntries(lists.map((l) => [l, []])),
    };
    const rows = FIELDS.index;
    expect(isValidIndex(pick(sample, rows, true))).toBe(true);
    for (const r of rows.filter((x) => x.required)) expect(isValidIndex(without(pick(sample, rows, true), r.name))).toBe(false);
    for (const r of rows.filter((x) => !x.required)) expect(isValidIndex({ ...pick(sample, rows, true), [r.name]: val(sample, r.name) })).toBe(true);
  });

  test("work-note: required fields accepted, each one removed is rejected, optional fields accepted", () => {
    const { db, dev, dataDir } = hubDb();
    const sample: Record<string, unknown> = {
      project: "his", repo: "his-server", branch: "main", commit: "abc123", session_id: "s-1", auto: true, dirty: false,
      refs: { files: ["a.cs"], symbols: ["A.B"], features: ["M02F00720"], tickets: ["HIS-1"] },
      sections: { doing: "d", done: "d", decisions: "d", abandoned: "d", pointers: "d", next: "d" }, agent: "codex",
    };
    const rows = FIELDS["work-note"];
    const write = (o: Record<string, unknown>) => ingestWorkNote(db, dataDir, dev, o as unknown as WorkNoteInput);
    expect(write(pick(sample, rows, true)).id).toBeGreaterThan(0);
    for (const r of rows.filter((x) => x.required)) reject(() => write(without(pick(sample, rows, true), r.name)));
    for (const r of rows.filter((x) => !x.required)) expect(write({ ...pick(sample, rows, true), [r.name]: val(sample, r.name) }).id).toBeGreaterThan(0);
    reject(() => write({ ...pick(sample, rows, true), auto: false })); // sections are required when auto is false
  });

  test("knowledge: required fields accepted, each one removed is rejected, optional fields accepted", () => {
    const { db, dev, dataDir } = hubDb();
    // `supersedes` names the item the first write makes (its key is derived from the title).
    const sample: Record<string, unknown> = {
      project: "his", kind: "fact", title: "Một sự thật", body: "Nội dung.", repo: "his-server", key: "mot-su-that",
      refs: { files: ["a.cs"], features: ["M02F00720"], tickets: ["HIS-1"] }, supersedes: "mot-su-that", status: "active", agent: "codex",
    };
    const rows = FIELDS.knowledge;
    const write = (o: Record<string, unknown>) => putKnowledge(db, dataDir, dev, o as unknown as KnowledgeInput);
    expect(write(pick(sample, rows, true)).version).toBe(1);
    for (const r of rows.filter((x) => x.required)) reject(() => write(without(pick(sample, rows, true), r.name)));
    for (const r of rows.filter((x) => !x.required)) {
      expect(write({ ...pick(sample, rows, true), title: `T ${r.name}`, [r.name]: val(sample, r.name) }).version).toBeGreaterThanOrEqual(1);
    }
  });

  test("repo: required fields accepted, each one removed is rejected, optional fields accepted", () => {
    const { db, dev } = hubDb();
    const sample: Record<string, unknown> = {
      project: "his", repo: "his-web", conventions: "generic", default_branch: "main", exclude: ["bin/"],
      origin: "git@example.com:org/his-web.git", local_path: "/tmp/his-web", feature_regex: "[A-Z]{3}\\d+", move: true,
    };
    const rows = FIELDS.repo;
    // A repo needs exactly one identity (origin or local_path), so the base always carries the origin.
    const base = { ...pick(sample, rows, true), origin: sample.origin };
    const enroll = (o: Record<string, unknown>, move = false) => enrollRepo(db, dev, o as unknown as RepoConfig, { move });
    expect(enroll(base).created).toBe(true);
    for (const r of rows.filter((x) => x.required)) reject(() => enroll(without(base, r.name)));
    reject(() => enroll(without(base, "origin")));
    expect(enroll({ ...without(base, "origin"), local_path: sample.local_path, repo: "his-folder", conventions: "folder" }).created).toBe(true);
    expect(enroll({ ...base, feature_regex: sample.feature_regex }).created).toBe(false);
    expect(enroll(base, true).created).toBe(false);
    expect(rows.map((r) => r.name)).toContain("origin");
    expect(rows.map((r) => r.name)).toContain("local_path");
    expect(rows.map((r) => r.name)).toContain("move");
  });

  test("document: required fields accepted, each one removed is rejected, optional fields accepted", async () => {
    const { app, token } = mcpHub();
    const sample: Record<string, unknown> = { project: "his", filename: "spec.md", content: "# Đặc tả\n\nNội dung.", encoding: "text", note: "ghi chú" };
    const rows = FIELDS.document;
    const ok = (args: Record<string, unknown>) => toolOk(app, token, "hub_submit_document", args);
    expect(await ok(pick(sample, rows, true))).toBe(true);
    for (const r of rows.filter((x) => x.required)) expect(await ok(without(pick(sample, rows, true), r.name))).toBe(false);
    for (const r of rows.filter((x) => !x.required)) expect(await ok({ ...pick(sample, rows, true), [r.name]: val(sample, r.name) })).toBe(true);
  });

  test("session-note: required fields accepted, each one removed is rejected", async () => {
    const { app, token } = mcpHub();
    const sample: Record<string, unknown> = { project: "his", repo: "his-server", branch: "main", commit: "abc123", text: "Ghi chú cuối phiên." };
    const rows = FIELDS["session-note"];
    expect(rows.every((r) => r.required)).toBe(true);
    const ok = (args: Record<string, unknown>) => toolOk(app, token, "hub_submit", { kind: "session-note", ...args });
    expect(await ok(pick(sample, rows, true))).toBe(true);
    for (const r of rows) expect(await ok(without(pick(sample, rows, true), r.name))).toBe(false);
  });

  test("a work note and a knowledge item built from FIELDS' required fields are accepted, and one with an unknown extra field is still accepted but the field is not stored", () => {
    const MARKER = "zz-unknown-marker-4417";
    const everythingStored = (db: Database, dataDir: string): string => {
      const parts: string[] = [];
      const tables = db.query("SELECT name FROM sqlite_master WHERE type = 'table'").all() as { name: string }[];
      for (const t of tables) {
        try { parts.push(JSON.stringify(db.query(`SELECT * FROM "${t.name}"`).all())); } catch { /* a virtual table that cannot be scanned */ }
      }
      const walk = (dir: string) => {
        for (const e of readdirSync(dir)) {
          const p = join(dir, e);
          if (statSync(p).isDirectory()) walk(p); else parts.push(readFileSync(p, "utf8"));
        }
      };
      walk(dataDir);
      return parts.join("\n");
    };
    const note = { project: "his", repo: "his-server", branch: "main", commit: "abc", session_id: "s-2", auto: true, dirty: false };
    const item = { project: "his", kind: "fact", title: "Sự thật", body: "Nội dung." };
    for (const [kind, required, base, write] of [
      ["work-note", note, note, (h: ReturnType<typeof hubDb>, o: object) => ingestWorkNote(h.db, h.dataDir, h.dev, o as WorkNoteInput)],
      ["knowledge", item, item, (h: ReturnType<typeof hubDb>, o: object) => putKnowledge(h.db, h.dataDir, h.dev, o as KnowledgeInput)],
    ] as const) {
      expect(Object.keys(required).sort()).toEqual(FIELDS[kind].filter((f) => f.required).map((f) => f.name).sort());
      const h = hubDb();
      write(h, base);
      expect(everythingStored(h.db, h.dataDir)).not.toContain(MARKER);
      const g = hubDb();
      write(g, { ...base, extra_field: MARKER });
      expect(everythingStored(g.db, g.dataDir)).not.toContain(MARKER);
    }
  });
});

describe("GET /api/format", () => {
  const hub = () => {
    const db = openDb(":memory:");
    const token = createUser(db, "dev1", "dev").token;
    return { app: createApp({ db, dataDir: tempDir() }), token };
  };

  test("GET /api/format reports format_version 1", async () => {
    const { app, token } = hub();
    const res = await app.fetch(new Request("http://hub/api/format", { headers: { authorization: `Bearer ${token}` } }));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ format_version: "1", kinds: Object.keys(FIELDS) });
    expect(FORMAT_VERSION).toBe("1");
    const anon = await app.fetch(new Request("http://hub/api/format"));
    expect(anon.status).toBe(401);
    const health = await app.fetch(new Request("http://hub/health"));
    expect(await health.json()).toEqual({ ok: true });
  });
});

describe("one format for every agent", () => {
  test("a note written with agent codex is shown in a claude-code session's state block", async () => {
    const h = await startHarness({ installDir: "/nonexistent" });
    try {
      await h.postNote(h.noteInput(1, { agent: "codex" }));
      const run = await h.runHook(h.sessionStart(h.makeRepo()));
      expect(run.code).toBe(0);
      const text = contextOf(run.stdout)!;
      expect(text).toContain("Đang làm dở số 1");
      expect(text).toContain("Bước tiếp theo số 1");
    } finally {
      h.stop();
    }
  });
});

// ---- the validators' field lists, both ways ----

/** The top-level properties a validator reads from a payload, recorded by a proxy. */
function readKeys<T extends object>(sample: T, run: (probe: T) => unknown): string[] {
  const seen = new Set<string>();
  run(new Proxy(sample, { get: (t, k, r) => { if (typeof k === "string") seen.add(k); return Reflect.get(t, k, r); } }));
  return [...seen];
}
const sorted = (xs: readonly string[]) => [...xs].sort();

describe("field lists of the validators", () => {
  test("each validator's exported list and FIELDS name the same fields", () => {
    expect(sorted(WORK_NOTE_FIELD_NAMES)).toEqual(names(FIELDS["work-note"]));
    expect(sorted(KNOWLEDGE_FIELD_NAMES)).toEqual(names(FIELDS.knowledge));
    expect(sorted([...REPO_FIELD_NAMES, ...REPO_OPTION_NAMES])).toEqual(names(FIELDS.repo));
    expect(sorted(INDEX_FIELD_NAMES)).toEqual(names(FIELDS.index));
    expect(sorted(DOCUMENT_FIELD_NAMES)).toEqual(names(FIELDS.document));
    expect(sorted(SESSION_NOTE_FIELD_NAMES)).toEqual(names(FIELDS["session-note"]));
  });

  test("the exported lists are what the validators read", async () => {
    const { db, dev, dataDir } = hubDb();
    const note = {
      project: "his", repo: "his-server", branch: "main", commit: "c", session_id: "s", auto: false, dirty: false,
      refs: {}, sections: { doing: "", done: "", decisions: "", abandoned: "", pointers: "", next: "" }, agent: "codex",
    };
    expect(sorted(readKeys(note, (p) => ingestWorkNote(db, dataDir, dev, p as unknown as WorkNoteInput)))).toEqual(sorted(WORK_NOTE_FIELD_NAMES));

    const item = { project: "his", kind: "fact", title: "T", body: "B", repo: "his-server", key: "k", refs: {}, supersedes: "other", status: "active", agent: "codex" };
    putKnowledge(db, dataDir, dev, { project: "his", kind: "fact", title: "Other", body: "B", key: "other", repo: "his-server" });
    expect(sorted(readKeys(item, (p) => putKnowledge(db, dataDir, dev, p as unknown as KnowledgeInput)))).toEqual(sorted(KNOWLEDGE_FIELD_NAMES));

    const byOrigin = { project: "his", repo: "r1", origin: "git@example.com:org/r1.git", conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" };
    const byPath = { project: "his", repo: "r2", local_path: "/tmp/r2", conventions: "folder", default_branch: "main", exclude: [], origin: "" };
    const repoReads = new Set([byOrigin, byPath].flatMap((c) => readKeys(c, (p) => enrollRepo(db, dev, p as unknown as RepoConfig))));
    expect(sorted([...repoReads])).toEqual(sorted(REPO_FIELD_NAMES));

    // isValidIndex reads the shape; indexed_at and conventions are read later, by the ingest, into the submission's meta.
    const index: Record<string, unknown> = { engine_version: "1", repo: "r", branch: "main", commit: "c", ancestors: [] };
    expect(sorted(readKeys(index, (p) => isValidIndex(p)))).toEqual(sorted(INDEX_FIELD_NAMES.filter((n) => n !== "indexed_at" && n !== "conventions")));

    const { app, token } = mcpHub();
    const tools = (await rpc(app, token, "tools/list")).result.tools as { name: string; inputSchema: { properties: Record<string, unknown> } }[];
    const props = (name: string) => Object.keys(tools.find((t) => t.name === name)!.inputSchema.properties);
    expect(sorted(props("hub_submit_document"))).toEqual(sorted(DOCUMENT_FIELD_NAMES));
    for (const n of SESSION_NOTE_FIELD_NAMES) expect(props("hub_submit")).toContain(n);
  });
});

// ---- what the hub returns ----

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const SERVICE = "HIS.Server/Service/M02/M02F00720Service.cs";

async function git(cwd: string, ...args: string[]): Promise<void> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "ignore", stderr: "pipe" });
  const [err, code] = await Promise.all([new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
}

/** A temporary hub with an index, notes (one by codex, one automatic, one without agent) and knowledge items (one superseded). */
async function seededHub() {
  const repoDir = tempDir();
  cpSync(FIXTURE, repoDir, { recursive: true });
  await git(repoDir, "init", "-q", "-b", "main");
  await git(repoDir, "config", "user.name", "Tester");
  await git(repoDir, "config", "user.email", "t@example.com");
  await git(repoDir, "config", "commit.gpgsign", "false");
  await git(repoDir, "remote", "add", "origin", "https://example.com/his-server.git");
  await git(repoDir, "add", "-A");
  await git(repoDir, "commit", "-q", "-m", "feat(M02F00720): kê đơn");
  const index: IndexJson = (await buildIndex(repoDir, {})).index;
  writeFileSync(join(repoDir, SERVICE), readFileSync(join(repoDir, SERVICE), "utf8") + "\n// later\n");
  await git(repoDir, "commit", "-q", "-am", "fix(M02F00720): later");

  const { db, dev, dataDir } = hubDb(false);
  const token = createUser(db, "reader", "dev").token;
  const repo = index.repo;
  enrollRepo(db, dev, { project: "his", repo, origin: "https://example.com/his-server.git", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "" });
  ingestCodeIndex(db, dataDir, { user: dev, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index))), summary: "first" });
  const note = (session_id: string, over: Partial<WorkNoteInput>): WorkNoteInput => ({
    project: "his", repo, branch: "main", commit: index.commit, session_id, auto: false, dirty: false,
    refs: { files: [SERVICE], symbols: [], features: ["M02F00720"], tickets: [] },
    sections: { doing: "Đang làm kê đơn PostgreSQL", done: "xong", decisions: "dùng PostgreSQL", abandoned: "", pointers: "", next: "tiếp" }, ...over,
  });
  ingestWorkNote(db, dataDir, dev, note("s-codex", { agent: "codex" }));
  ingestWorkNote(db, dataDir, dev, note("s-plain", {}));
  ingestWorkNote(db, dataDir, dev, note("s-auto", { auto: true, sections: undefined }));
  const item = (over: Partial<KnowledgeInput>): KnowledgeInput => ({
    project: "his", repo, kind: "decision", title: "Dùng PostgreSQL cho báo cáo", body: "Báo cáo đọc từ bản sao PostgreSQL.",
    refs: { files: [SERVICE], features: ["M02F00720"], tickets: ["HIS-1"] }, ...over,
  });
  putKnowledge(db, dataDir, dev, item({ key: "pg-cu", agent: "codex" }));
  putKnowledge(db, dataDir, dev, item({ key: "pg-moi", title: "Dùng PostgreSQL bản mới", supersedes: "pg-cu" }));
  putKnowledge(db, dataDir, dev, { project: "his", kind: "convention", title: "Quy ước đặt tên PostgreSQL", body: "snake_case.", key: "ten" });
  return { app: createApp({ db, dataDir }), token, repo };
}

const objectsIn = (x: unknown): Record<string, any>[] => (Array.isArray(x) ? x : x == null ? [] : [x as Record<string, any>]);

describe("returned shapes", () => {
  const SHAPES = docTables(DOC, 3);

  /** Every key of every real object is listed for the shape, and every key marked "luôn có" is in every object. */
  const checked = new Set<string>();
  const matches = (shape: string, found: unknown) => {
    checked.add(shape);
    const rows = SHAPES[shape];
    expect(rows, `the document has a table for ${shape}`).toBeDefined();
    const objects = objectsIn(found);
    expect(objects.length, `a real response carries ${shape}`).toBeGreaterThan(0);
    for (const o of objects) {
      for (const key of Object.keys(o)) expect(names(rows), `${shape}.${key} is in the document`).toContain(key);
      for (const r of rows.filter((x) => x.required)) expect(o, `${shape}.${r.name} is always present`).toHaveProperty(r.name);
    }
  };

  test("the document's tables list every key the hub returns, and the keys it says are always present are", async () => {
    const { app, token, repo } = await seededHub();
    const api = async (method: string, path: string, body?: unknown) => {
      const res = await app.fetch(new Request("http://hub" + path, {
        method, headers: { authorization: `Bearer ${token}`, ...(body ? { "content-type": "application/json" } : {}) }, body: body ? JSON.stringify(body) : undefined,
      }));
      expect(res.status).toBe(200);
      return res.json() as Promise<any>;
    };
    const state = await api("GET", `/api/state?project=his&repo=${repo}&branch=main`);
    const file = await api("GET", `/api/file?project=his&repo=${repo}&path=${encodeURIComponent(SERVICE)}`);
    const recalled = await api("POST", "/api/recall", { project: "his", repo, prompt: "PostgreSQL M02F00720 kê đơn" });
    const viaMcp = await toolData(app, token, "hub_state", { project: "his", repo, branch: "main" });
    const fileViaMcp = await toolData(app, token, "hub_file", { project: "his", repo, path: SERVICE });
    // twenty hits are over 4096 bytes, so they come in pages: follow `more` to get them all
    const hits: any[] = [];
    for (let args: any = { project: "his", query: "PostgreSQL M02F00720" }; args;) {
      const page = await toolData(app, token, "hub_search", args);
      hits.push(...(Array.isArray(page) ? page : page.items));
      args = page.more?.args;
    }

    expect(state.notes.some((n: any) => n.agent === "codex")).toBe(true);
    expect(state.notes.some((n: any) => !("agent" in n))).toBe(true); // an entry without agent has no agent field
    expect(state.unwritten.length).toBeGreaterThan(0);
    expect(hits.some((h: any) => h.status === "superseded")).toBe(true);

    matches("state", [state, viaMcp]);
    matches("file", [file, fileViaMcp]);
    matches("note-view", [...state.notes, ...file.notes, ...recalled.items.flatMap((i: any) => objectsIn(i.note))]);
    matches("knowledge-line", state.knowledge);
    matches("file-knowledge-line", file.knowledge);
    matches("recall-item", recalled.items);
    matches("search-hit", hits);

    const sources = [...state.notes, ...state.knowledge, ...state.unwritten, ...file.commits, ...recalled.items].map((x: any) => x.source);
    matches("source", sources);
    const opened: any[] = [];
    for (const source of sources) {
      const got = await toolData(app, token, "hub_get", { source });
      if (!got.items) opened.push(got);
    }
    expect(opened.some((o) => o.versions)).toBe(true);
    matches("source-text", opened);
    matches("knowledge-version", opened.flatMap((o) => o.versions ?? []));
    expect([...checked].sort()).toEqual(Object.keys(SHAPES).sort()); // no table in the document goes unchecked
    for (const o of opened) for (const key of Object.keys(o.meta)) expect([...names(SHAPES.source), "current", "row"]).toContain(key);
  });
});
