import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { ensureFeatureSearch, searchFeatureCodes } from "../src/feature-search";
import { ingestCodeIndex, ingestDocument } from "../src/ingest";

const CODE = "M02F00720";
const dirs: string[] = [];
const tempDir = (prefix: string) => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};
const gz = (index: IndexJson) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));

let index: IndexJson;
beforeAll(async () => {
  delete process.env.CTXHUB_WORKDIR;
  const dir = tempDir("ctxhub-fs-src-");
  cpSync(join(import.meta.dir, "fixtures", "mini-his"), dir, { recursive: true });
  index = (await buildIndex(dir, {})).index;
});
afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

function hub(path = ":memory:", slugs = ["his"]): { db: Database; user: { id: number; name: string; role: "dev" } } {
  const db = openDb(path);
  for (const slug of slugs) db.query("INSERT OR IGNORE INTO projects(slug, name, default_branch) VALUES (?, ?, 'main')").run(slug, slug);
  if (!db.query("SELECT 1 FROM users WHERE name = 'dev'").get()) createUser(db, "dev", "dev");
  return { db, user: db.query("SELECT id, name, role FROM users WHERE name = 'dev'").get() as any };
}
const submit = (h: ReturnType<typeof hub>, dataDir: string, project = "his") =>
  ingestCodeIndex(h.db, dataDir, { user: h.user, project, indexGz: gz(index), summary: "s" });
const textOf = (db: Database, project: string, code: string) =>
  (db.query("SELECT s.text FROM feature_search s JOIN projects p ON p.id = s.project_id WHERE p.slug = ? AND s.code = ?").get(project, code) as { text: string } | null)?.text;
const pid = (db: Database, slug: string) => (db.query("SELECT id FROM projects WHERE slug = ?").get(slug) as { id: number }).id;

describe("feature search", () => {
  test("ingesting an index builds search text for each of its features", () => {
    const h = hub();
    submit(h, tempDir("ctxhub-fs-data-"));
    for (const f of index.features) expect(textOf(h.db, "his", f.code)).toBeString();
    expect(textOf(h.db, "his", CODE)).toContain("m02f00720");
  });

  test('"prescription" finds M02F00720 on mini-his through its endpoint and handler names', () => {
    const h = hub();
    submit(h, tempDir("ctxhub-fs-data-"));
    const text = textOf(h.db, "his", CODE)!.split(" ");
    expect(text).toContain("prescription");
    expect(searchFeatureCodes(h.db, pid(h.db, "his"), "prescription").map((r) => r.code)).toContain(CODE);
  });

  test('"chi dinh" finds M02F00720 through its document title', async () => {
    // No fixture document titles M02F00720 "Chỉ định" (spec.md's title is "Đặc tả kê đơn"), so the document is written here.
    const h = hub();
    const dataDir = tempDir("ctxhub-fs-data-");
    submit(h, dataDir);
    expect(searchFeatureCodes(h.db, pid(h.db, "his"), "chi dinh").map((r) => r.code)).not.toContain(CODE);
    const md = `# Chỉ định thuốc\n\nQuy tắc của ${CODE} khi bác sĩ kê đơn.\n`;
    await ingestDocument(h.db, dataDir, { user: h.user as any, project: "his", filename: "chi-dinh.md", bytes: new TextEncoder().encode(md) });
    expect(searchFeatureCodes(h.db, pid(h.db, "his"), "chi dinh").map((r) => r.code)).toContain(CODE);
  });

  test("quotes, stars, colons and brackets in a query do not break the search", () => {
    const h = hub();
    submit(h, tempDir("ctxhub-fs-data-"));
    const p = pid(h.db, "his");
    for (const q of ['"prescription', "prescri*", "code:M02F00720", "[a] (b) {c} AND OR NOT", "'; DROP TABLE x;--"]) {
      expect(() => searchFeatureCodes(h.db, p, q)).not.toThrow();
    }
    expect(searchFeatureCodes(h.db, p, "code:M02F00720").map((r) => r.code)).toContain(CODE);
    expect(searchFeatureCodes(h.db, p, '"*:()')).toEqual([]);
  });

  test("a database from before the table gets it on open, without re-indexing", () => {
    const path = join(tempDir("ctxhub-fs-db-"), "hub.db");
    const h = hub(path);
    submit(h, tempDir("ctxhub-fs-data-"));
    h.db.run("DROP TABLE feature_search_fts");
    h.db.run("DROP TABLE feature_search");
    h.db.close();
    const again = openDb(path);
    expect(textOf(again, "his", CODE)).toContain("prescription");
    expect(searchFeatureCodes(again, pid(again, "his"), "prescription").map((r) => r.code)).toContain(CODE);
    again.close();
  });

  test("opening twice rebuilds nothing", () => {
    const path = join(tempDir("ctxhub-fs-db-"), "hub.db");
    const h = hub(path);
    submit(h, tempDir("ctxhub-fs-data-"));
    h.db.query("UPDATE feature_search SET text = 'sentinel' WHERE code = ?").run(CODE);
    h.db.close();
    const again = openDb(path);
    ensureFeatureSearch(again);
    expect(textOf(again, "his", CODE)).toBe("sentinel");
    again.close();
  });

  test("a project's features do not appear in another project's search", () => {
    const h = hub(":memory:", ["his", "other"]);
    submit(h, tempDir("ctxhub-fs-data-"));
    expect(searchFeatureCodes(h.db, pid(h.db, "his"), "prescription").length).toBeGreaterThan(0);
    expect(searchFeatureCodes(h.db, pid(h.db, "other"), "prescription")).toEqual([]);
    expect(textOf(h.db, "other", CODE)).toBeUndefined();
  });
});
