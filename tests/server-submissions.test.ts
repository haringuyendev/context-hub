import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { openDb } from "../src/db";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { ingestCodeIndex, ingestDocument, ingestSessionNote, SERVER_VERSION } from "../src/ingest";
import { deleteSubmission } from "../src/submissions";
import type { IndexJson } from "../engine/types";

const ROOT = join(import.meta.dir, "..");

function makeIndex(over: Partial<IndexJson> = {}): IndexJson {
  const commit = over.commit ?? "a1";
  return {
    engine_version: SERVER_VERSION, repo: "his-server", branch: "main", commit, ancestors: [],
    indexed_at: "2026-10-27T00:00:00Z", conventions: "x",
    features: [{ code: "KB01", module: "KB", name: "Khám bệnh", files: ["a.cs"] }],
    endpoints: [{ verb: "GET", route: `/api/${commit}`, controller: "K", method: "Get", feature: "KB01", loc: { file: "a.cs", line: 3 } }],
    handlers: [], services: [], entities: [], migrations: [], reports: [], tests: [],
    symbols: [{ id: `a.cs#K.Get_${commit}`, kind: "method", name: `Get_${commit}`, container: "K", signature: "int Get()", body: "{ }", attributes: [], loc: { file: "a.cs", line: 3, end_line: 5 } }],
    calls: [], commits: [{ hash: commit, date: "2026-10-27", author: "dev", message: `commit ${commit}`, features: [], jira: [], files: [] }],
    docs: [], warnings: [], ...over,
  } as IndexJson;
}

const gz = (index: unknown) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
let db: Database;
let dataDir: string;
let user: AuthUser;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "subs-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const count = (sql: string) => (db.query(sql).get() as { n: number }).n;
const index = (i: IndexJson) => ingestCodeIndex(db, dataDir, { user, project: "his", indexGz: gz(i), summary: "Tóm tắt" });
const payloadOf = (id: number) => join(dataDir, (db.query("SELECT payload_path p FROM submissions WHERE id = ?").get(id) as any).p);
const chunksOf = (id: number) => count(`SELECT COUNT(*) n FROM chunks WHERE submission_id = ${id}`);
const ftsHits = (word: string) => count(`SELECT COUNT(*) n FROM chunks_fts WHERE chunks_fts MATCH '${word}'`);
const symHits = (word: string) => count(`SELECT COUNT(*) n FROM symbols_fts WHERE symbols_fts MATCH '${word}'`);

describe("deleteSubmission", () => {
  test("document: chunks, fts and payload are gone; tool_log stays", async () => {
    const d = await ingestDocument(db, dataDir, {
      user, project: "his", filename: "spec.md", bytes: new TextEncoder().encode("# Tiêu đề\n\nxylophonezeta nội dung"),
    });
    const dir = payloadOf(d.id);
    expect(existsSync(dir)).toBe(true);
    expect(ftsHits("xylophonezeta")).toBe(1);
    db.run("INSERT INTO tool_log(user_id, tool) VALUES (1, 'x')");
    const r = deleteSubmission(db, dataDir, d.id);
    expect(r).toEqual({ kind: "document", project: "his", clearedRepoState: false });
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
    expect(chunksOf(d.id)).toBe(0);
    expect(ftsHits("xylophonezeta")).toBe(0);
    expect(existsSync(dir)).toBe(false);
    expect(count("SELECT COUNT(*) n FROM tool_log")).toBe(1);
  });

  test("session note: same checks", () => {
    const n = ingestSessionNote(db, dataDir, { user, project: "his", repo: "r", branch: "main", commit: "c1", text: "ghi chú quuxplugh" });
    const dir = payloadOf(n.id);
    expect(ftsHits("quuxplugh")).toBe(1);
    expect(deleteSubmission(db, dataDir, n.id).kind).toBe("session-note");
    expect(chunksOf(n.id)).toBe(0);
    expect(ftsHits("quuxplugh")).toBe(0);
    expect(existsSync(dir)).toBe(false);
  });

  test("current code index: clears its repo-branch index, keeps others, next older commit is replaced", async () => {
    await index(makeIndex());
    const b = await index(makeIndex({ commit: "b1", ancestors: ["a1"] }));
    const other = await index(makeIndex({ branch: "dev", commit: "z1" }));
    const dir = payloadOf(b.id);
    const r = deleteSubmission(db, dataDir, b.id);
    expect(r).toEqual({ kind: "code-index", project: "his", clearedRepoState: true });
    expect(count("SELECT COUNT(*) n FROM endpoints WHERE repo_state_key = '1|his-server|main'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM symbols WHERE repo_state_key = '1|his-server|main'")).toBe(0);
    expect(symHits("Get_b1")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM repo_state WHERE branch = 'main'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM submissions WHERE id = " + b.id)).toBe(0);
    expect(chunksOf(b.id)).toBe(0);
    expect(existsSync(dir)).toBe(false);
    expect(count("SELECT COUNT(*) n FROM endpoints WHERE repo_state_key = '1|his-server|dev'")).toBe(1);
    expect(symHits("Get_z1")).toBe(1);
    expect((db.query("SELECT submission_id s FROM repo_state WHERE branch = 'dev'").get() as any).s).toBe(other.id);
    const again = await index(makeIndex());
    expect(again.status).toBe("replaced");
  });

  test("non-current code index removes only its own rows", async () => {
    const a = await index(makeIndex());
    const b = await index(makeIndex({ commit: "b1", ancestors: ["a1"] }));
    const stale = await index(makeIndex());
    expect(stale.status).toBe("stale");
    expect(deleteSubmission(db, dataDir, stale.id).clearedRepoState).toBe(false);
    expect(deleteSubmission(db, dataDir, a.id).clearedRepoState).toBe(false);
    expect(count("SELECT COUNT(*) n FROM endpoints WHERE repo_state_key = '1|his-server|main'")).toBe(1);
    expect(symHits("Get_b1")).toBe(1);
    expect((db.query("SELECT submission_id s FROM repo_state").get() as any).s).toBe(b.id);
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(1);
  });

  test("unknown id gives 404 submission_not_found", () => {
    let err: unknown;
    try { deleteSubmission(db, dataDir, 99); } catch (e) { err = e; }
    expect(err).toBeInstanceOf(HttpError);
    expect((err as HttpError).status).toBe(404);
    expect((err as HttpError).message).toBe("submission_not_found");
  });
});

describe("hub-admin submission CLI", () => {
  test("list and delete through a subprocess", async () => {
    const run = (...args: string[]) => {
      const p = Bun.spawnSync(["bun", join(ROOT, "src/admin.ts"), ...args], { env: { ...process.env, CTXHUB_DATA: dataDir }, cwd: dataDir });
      return { code: p.exitCode, out: p.stdout.toString(), err: p.stderr.toString() };
    };
    db.close();
    const real = openDb(join(dataDir, "hub.sqlite"));
    real.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    createUser(real, "hai", "dev");
    const u = real.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
    const idx = await ingestCodeIndex(real, dataDir, { user: u, project: "his", indexGz: gz(makeIndex()), summary: "s" });
    const note = ingestSessionNote(real, dataDir, { user: u, project: "his", repo: "r", branch: "main", commit: "c1", text: "hi" });
    real.close();

    const list = run("submission", "list", "his");
    expect(list.code).toBe(0);
    const lines = list.out.trimEnd().split("\n");
    expect(lines).toHaveLength(2);
    expect(lines[0]).toStartWith(`${note.id}  session-note  `);
    expect(lines[1]).toStartWith(`${idx.id}  code-index  `);
    expect(lines[1]).toContain("  hai  his-server@main  a1");
    expect(run("submission", "list", "ghost").code).toBe(1);

    const del = run("submission", "delete", String(idx.id));
    expect(del.code).toBe(0);
    expect(del.out).toContain(`deleted submission ${idx.id} (code-index, project his)`);
    expect(del.out).toContain("repo state cleared for his-server@main; the next submission is treated as first");
    const del2 = run("submission", "delete", String(note.id));
    expect(del2.code).toBe(0);
    expect(del2.out).not.toContain("repo state cleared");
    const bad = run("submission", "delete", "999");
    expect(bad.code).toBe(1);
    expect(bad.err).toContain("submission_not_found");
    expect(run("submission", "delete", "abc").code).toBe(1);
  });
});
