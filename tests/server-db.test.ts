import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openDb } from "../src/db";

const names = (db: ReturnType<typeof openDb>) =>
  (db.query("SELECT name FROM sqlite_master WHERE type='table'").all() as { name: string }[]).map((r) => r.name);

describe("db schema", () => {
  test("all tables exist", () => {
    const t = names(openDb(":memory:"));
    for (const n of ["users", "projects", "submissions", "repo_state", "features", "endpoints", "handlers", "services",
      "entities", "migrations", "reports", "tests", "symbols", "calls", "commits", "chunks", "tool_log",
      "chunks_fts", "features_fts", "symbols_fts", "commits_fts"]) expect(t).toContain(n);
  });

  test("foreign keys on, and index tables carry repo_state_key and sym_id/kind", () => {
    const db = openDb(":memory:");
    expect((db.query("PRAGMA foreign_keys").get() as any).foreign_keys).toBe(1);
    for (const tb of ["features", "endpoints", "handlers", "services", "entities", "migrations", "reports", "tests", "symbols", "calls", "commits"]) {
      const cols = (db.query(`PRAGMA table_info(${tb})`).all() as any[]).map((c) => c.name);
      expect(cols).toContain("repo_state_key");
    }
    const sym = (db.query("PRAGMA table_info(symbols)").all() as any[]).map((c) => c.name);
    expect(sym).toContain("sym_id");
    expect(sym).toContain("kind");
    expect(sym).toContain("attributes_json");
    expect(sym).toContain("attr_args_json");
  });

  test("FTS matches Vietnamese with and without diacritics", () => {
    const db = openDb(":memory:");
    db.run("INSERT INTO chunks_fts(rowid, text, heading) VALUES (1, 'chỉ định thuốc tương tác', 'h')");
    const q = (s: string) => db.query("SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?").all(s);
    expect(q("thuoc")).toHaveLength(1);
    expect(q("thuốc")).toHaveLength(1);
    expect(q("tuong")).toHaveLength(1);
    expect(q("xyz")).toHaveLength(0);
  });

  test("re-opening an existing file db is idempotent, keeps data, uses WAL, creates parent dir", () => {
    const dir = mkdtempSync(join(tmpdir(), "hubdb-"));
    try {
      const p = join(dir, "nested", "deeper", "hub.sqlite");
      const a = openDb(p);
      a.run("INSERT INTO projects(slug,name,default_branch) VALUES ('s','S','main')");
      expect((a.query("PRAGMA journal_mode").get() as any).journal_mode).toBe("wal");
      a.close();
      const b = openDb(p);
      expect((b.query("SELECT slug FROM projects").all() as any[]).length).toBe(1);
      b.close();
    } finally { rmSync(dir, { recursive: true, force: true }); }
  });
});
