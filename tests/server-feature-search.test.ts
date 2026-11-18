import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { ensureFeatureSearch, featureNames, searchFeatureCodes } from "../src/feature-search";
import { ingestCodeIndex, ingestDocument } from "../src/ingest";
import { putKnowledge, type KnowledgeInput } from "../src/knowledge";
import { deleteSubmission } from "../src/submissions";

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

describe("feature names from knowledge items", () => {
  const NAME = "Kê đơn thuốc";
  const find = (h: ReturnType<typeof hub>, q: string, project = "his") => searchFeatureCodes(h.db, pid(h.db, project), q).map((r) => r.code);
  const put = (h: ReturnType<typeof hub>, dataDir: string, input: Partial<KnowledgeInput> & { title: string }) =>
    putKnowledge(h.db, dataDir, h.user as any, { project: "his", kind: "fact", body: "Tên gọi của tính năng.", refs: { features: [CODE] }, ...input });
  const seeded = () => {
    const h = hub();
    const dataDir = tempDir("ctxhub-fs-data-");
    submit(h, dataDir);
    return { h, dataDir };
  };

  test("a knowledge item that references a feature makes its title find the feature", () => {
    const { h, dataDir } = seeded();
    expect(find(h, "ke don thuoc")).not.toContain(CODE);
    put(h, dataDir, { title: NAME });
    expect(find(h, "ke don thuoc")).toContain(CODE);
  });

  test("two items by two agents with two titles both find it", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-a", agent: "claude-code" });
    put(h, dataDir, { title: "Đơn ngoại trú", key: "ten-b", agent: "codex" });
    expect(find(h, "ke don thuoc")).toContain(CODE);
    expect(find(h, "ngoai tru")).toContain(CODE);
  });

  test("featureNames returns each title with its agent and time", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-a", agent: "claude-code" });
    put(h, dataDir, { title: "Đơn ngoại trú", key: "ten-b" });
    const names = featureNames(h.db, pid(h.db, "his"), CODE);
    expect(names.map((n) => n.title).sort()).toEqual([NAME, "Đơn ngoại trú"].sort());
    expect(names.find((n) => n.title === NAME)?.agent).toBe("claude-code");
    expect(names.find((n) => n.title === "Đơn ngoại trú")).not.toHaveProperty("agent");
    for (const n of names) expect(n.updated_at).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(featureNames(h.db, pid(h.db, "his"), "M99F99999")).toEqual([]);
  });

  test("a superseded item stops matching and its successor matches", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-cu" });
    put(h, dataDir, { title: "Chỉ định đơn", key: "ten-moi", supersedes: "ten-cu" });
    expect(find(h, "thuoc")).not.toContain(CODE);
    expect(find(h, "chi dinh don")).toContain(CODE);
    expect(featureNames(h.db, pid(h.db, "his"), CODE).map((n) => n.title)).toEqual(["Chỉ định đơn"]);
  });

  test("a retired item stops matching", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-a" });
    expect(find(h, "ke don thuoc")).toContain(CODE);
    put(h, dataDir, { title: NAME, key: "ten-a", status: "retired" });
    expect(find(h, "ke don thuoc")).not.toContain(CODE);
  });

  test("a new version that drops the reference stops matching", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-a" });
    put(h, dataDir, { title: NAME, key: "ten-a", refs: { features: [] } });
    expect(find(h, "ke don thuoc")).not.toContain(CODE);
  });

  test("a lower-case code in refs still attaches", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, refs: { features: [CODE.toLowerCase()] } });
    expect(find(h, "ke don thuoc")).toContain(CODE);
    expect(featureNames(h.db, pid(h.db, "his"), CODE).map((n) => n.title)).toEqual([NAME]);
  });

  test("a newly submitted document that carries the code adds its heading", async () => {
    const { h, dataDir } = seeded();
    const md = `# Quy trình kê đơn\n\nBước đầu của ${CODE}.\n`;
    await ingestDocument(h.db, dataDir, { user: h.user as any, project: "his", filename: "quy-trinh.md", bytes: new TextEncoder().encode(md) });
    expect(find(h, "quy trinh")).toContain(CODE);
  });

  test("deleting the submission removes its name", async () => {
    const { h, dataDir } = seeded();
    const item = put(h, dataDir, { title: NAME, key: "ten-a" });
    const submissionId = (h.db.query("SELECT submission_id AS id FROM knowledge WHERE key = ?").get(item.key) as { id: number }).id;
    expect(find(h, "ke don thuoc")).toContain(CODE);
    deleteSubmission(h.db, dataDir, submissionId);
    expect(find(h, "ke don thuoc")).not.toContain(CODE);

    const md = `# Quy trình kê đơn\n\nBước đầu của ${CODE}.\n`;
    const doc = await ingestDocument(h.db, dataDir, { user: h.user as any, project: "his", filename: "quy-trinh.md", bytes: new TextEncoder().encode(md) });
    expect(find(h, "quy trinh")).toContain(CODE);
    deleteSubmission(h.db, dataDir, doc.id);
    expect(find(h, "quy trinh")).not.toContain(CODE);
    expect(textOf(h.db, "his", CODE)).toContain("prescription");
  });

  test("deleting the newest version brings the older title back", () => {
    const { h, dataDir } = seeded();
    put(h, dataDir, { title: NAME, key: "ten-a" });
    put(h, dataDir, { title: "Đơn ngoại trú", key: "ten-a" });
    expect(find(h, "thuoc")).not.toContain(CODE);
    const newest = (h.db.query("SELECT submission_id AS id FROM knowledge WHERE key = 'ten-a' AND version = 2").get() as { id: number }).id;
    deleteSubmission(h.db, dataDir, newest);
    expect(find(h, "thuoc")).toContain(CODE);
    expect(find(h, "ngoai tru")).not.toContain(CODE);
  });

  test("a name set on one project does not find a feature of another", () => {
    const h = hub(":memory:", ["his", "other"]);
    const dataDir = tempDir("ctxhub-fs-data-");
    submit(h, dataDir);
    submit(h, dataDir, "other");
    putKnowledge(h.db, dataDir, h.user as any, { project: "other", kind: "fact", title: NAME, body: "x", refs: { features: [CODE] } });
    expect(find(h, "ke don thuoc", "other")).toContain(CODE);
    expect(find(h, "ke don thuoc", "his")).not.toContain(CODE);
  });
});
