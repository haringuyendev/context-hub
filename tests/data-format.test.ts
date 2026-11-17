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
 */
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { FIELDS, FORMAT_VERSION } from "../src/format";
import { isValidIndex } from "../src/ingest-rows";
import { MAX_BODY_CHARS, MAX_KEY_CHARS, MAX_REF_CHARS, MAX_REFS, MAX_TITLE_CHARS, putKnowledge, type KnowledgeInput } from "../src/knowledge";
import { DOCUMENT_MAX_BYTES } from "../src/mcp";
import { AGENT_MAX_CHARS, ingestWorkNote, MAX_PROSE_CHARS, type WorkNoteInput } from "../src/notes";
import { enrollRepo, type RepoConfig } from "../src/repos";
import { createApp } from "../src/server";
import { contextOf, startHarness } from "./plugin-hook-harness";

const DOC = readFileSync(join(import.meta.dir, "..", "docs", "data-format.md"), "utf8");
const dirs: string[] = [];
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
const tempDir = () => { const d = mkdtempSync(join(tmpdir(), "ctxhub-format-")); dirs.push(d); return d; };

type Row = { name: string; required: boolean };

function docTables(md: string): Record<string, Row[]> {
  const tables: Record<string, Row[]> = {};
  let kind: string | null = null;
  for (const line of md.split("\n")) {
    if (line.startsWith("## ")) {
      kind = /\(`([a-z-]+)`\)\s*$/.exec(line)?.[1] ?? null;
      if (kind) tables[kind] = [];
      continue;
    }
    const row = kind ? /^\|\s*`([^`]+)`\s*\|[^|]*\|\s*(có|không)\s*\|/.exec(line) : null;
    if (kind && row) tables[kind].push({ name: row[1], required: row[2] === "có" });
  }
  return tables;
}

const names = (rows: Row[]) => rows.map((r) => r.name).sort();

describe("docs/data-format.md", () => {
  test("every field in docs/data-format.md is in FIELDS and every field in FIELDS is in the doc", () => {
    const doc = docTables(DOC);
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
    const all = [...Object.values(FIELDS).flat().map((f) => f.name), ...Object.values(docTables(DOC)).flat().map((f) => f.name)];
    expect(all.length).toBeGreaterThan(0);
    for (const name of all) for (const b of banned) expect(name).not.toContain(b);
  });
});

// ---- FIELDS against the validators ----

const copy = <T>(x: T): T => structuredClone(x);
const without = <T extends Record<string, unknown>>(o: T, key: string): Partial<T> => { const c = { ...o }; delete c[key]; return c; };
const pick = (sample: Record<string, unknown>, rows: Row[], required: boolean) =>
  Object.fromEntries(rows.filter((r) => r.required === required).map((r) => [r.name, copy(sample[r.name])]));

function hubDb(): { db: Database; dev: AuthUser; dataDir: string } {
  const db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "dev1", "dev");
  const dev = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
  enrollRepo(db, dev, { project: "his", repo: "his-server", origin: "git@example.com:org/his-server.git", conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" });
  return { db, dev, dataDir: tempDir() };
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
    for (const r of rows.filter((x) => !x.required)) expect(isValidIndex({ ...pick(sample, rows, true), [r.name]: copy(sample[r.name]) })).toBe(true);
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
    for (const r of rows.filter((x) => !x.required)) expect(write({ ...pick(sample, rows, true), [r.name]: copy(sample[r.name]) }).id).toBeGreaterThan(0);
    reject(() => write({ ...pick(sample, rows, true), auto: false })); // sections are required when auto is false
  });

  test("knowledge: required fields accepted, each one removed is rejected, optional fields accepted", () => {
    const { db, dev, dataDir } = hubDb();
    const sample: Record<string, unknown> = {
      project: "his", kind: "fact", title: "Một sự thật", body: "Nội dung.", repo: "his-server", key: "mot-su-that",
      refs: { files: ["a.cs"], features: ["M02F00720"], tickets: ["HIS-1"] }, supersedes: "mot-su-that", // the item the first write makes (key derived from its title) status: "active", agent: "codex",
    };
    const rows = FIELDS.knowledge;
    const write = (o: Record<string, unknown>) => putKnowledge(db, dataDir, dev, o as unknown as KnowledgeInput);
    expect(write(pick(sample, rows, true)).version).toBe(1);
    for (const r of rows.filter((x) => x.required)) reject(() => write(without(pick(sample, rows, true), r.name)));
    for (const r of rows.filter((x) => !x.required)) {
      expect(write({ ...pick(sample, rows, true), title: `T ${r.name}`, [r.name]: copy(sample[r.name]) }).version).toBeGreaterThanOrEqual(1);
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
    const { db, dataDir } = hubDb();
    const token = (createUser(db, "ba1", "ba")).token;
    const app = createApp({ db, dataDir });
    const sample: Record<string, unknown> = { project: "his", filename: "spec.md", content: "# Đặc tả\n\nNội dung.", encoding: "text", note: "ghi chú" };
    const rows = FIELDS.document;
    const call = async (args: Record<string, unknown>): Promise<boolean> => {
      const res = await app.fetch(new Request("http://hub/mcp", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "hub_submit_document", arguments: args } }),
      }));
      const body = (await res.json()) as { error?: unknown; result?: { isError?: boolean } };
      return !body.error && !body.result?.isError;
    };
    expect(await call(pick(sample, rows, true))).toBe(true);
    for (const r of rows.filter((x) => x.required)) expect(await call(without(pick(sample, rows, true), r.name))).toBe(false);
    for (const r of rows.filter((x) => !x.required)) expect(await call({ ...pick(sample, rows, true), [r.name]: sample[r.name] })).toBe(true);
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
