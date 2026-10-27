import { beforeAll, describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

process.env.CTXHUB_ROOT = mkdtempSync(path.join(tmpdir(), "ctxhub-test-"));

const store = await import("./store.ts");
const { scaffoldProject } = await import("./templates.ts");

describe("store", () => {
  beforeAll(async () => {
    await scaffoldProject("demo", "Demo Project", "A demo");
  });

  test("scaffold creates the standard set", async () => {
    const docs = await store.listDocs({ project: "demo" });
    expect(docs.map((d) => d.kind).sort()).toEqual(["conventions", "glossary", "index", "state"]);
    const ps = await store.listProjects();
    expect(ps[0]).toMatchObject({ slug: "demo", title: "Demo Project", status: "active", summary: "A demo" });
  });

  test("frontmatter round-trips and merges", async () => {
    await store.writeDoc("projects/demo/notes.md", "# Notes\n\nhello", { title: "Notes", tags: ["a"] });
    await store.writeDoc("projects/demo/notes.md", "# Notes\n\nhello again", { tags: ["b"] });
    const d = await store.readDoc("projects/demo/notes.md");
    expect(d?.meta.title).toBe("Notes");
    expect(d?.meta.tags).toEqual(["b"]);
    expect(d?.body).toContain("hello again");
    expect(d?.kind).toBe("note");
  });

  test("log appends per day with author", async () => {
    await store.logEntry("demo", "did a thing", "tester");
    const d2 = await store.logEntry("demo", "did another", "tester");
    expect(d2.kind).toBe("log");
    expect(d2.body).toContain("did a thing");
    expect(d2.body).toContain("did another");
    expect(d2.body.match(/— tester/g)?.length).toBe(2);
  });

  test("decisions are numbered", async () => {
    const a = await store.addDecision("demo", "Use Postgres", { context: "need db", decision: "Postgres 16" });
    const b = await store.addDecision("demo", "Use Hono", { context: "need http", decision: "Hono on Bun" });
    expect(a.path).toBe("projects/demo/decisions/0001-use-postgres.md");
    expect(b.path).toBe("projects/demo/decisions/0002-use-hono.md");
    expect(store.extractSection(a.body, "Decision")).toBe("Postgres 16");
  });

  test("search ranks title/decision hits above logs", async () => {
    const hits = await store.search("postgres");
    expect(hits[0].path).toContain("0001-use-postgres");
    const none = await store.search("zzzzqqq");
    expect(none).toEqual([]);
  });

  test("brief contains all sections and respects budget", async () => {
    const full = await store.brief("demo");
    for (const s of ["PROJECT: Demo Project", "CURRENT STATE", "DECISIONS (2", "CONVENTIONS", "GLOSSARY", "RECENT LOG", "OTHER DOCS"])
      expect(full).toContain(s);
    expect(full).toContain("Use Hono: Hono on Bun");
    const small = await store.brief("demo", { maxChars: 1500 });
    expect(small.length).toBeLessThan(1700);
    expect(small).toContain("PROJECT: Demo Project");
  });

  test("rejects path traversal and non-md", async () => {
    await expect(store.writeDoc("../evil.md", "x")).rejects.toThrow();
    await expect(store.writeDoc("projects/demo/x.txt", "x")).rejects.toThrow();
    expect(await store.readDoc("projects/demo/missing.md")).toBeNull();
  });
});
