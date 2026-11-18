import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Database } from "bun:sqlite";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ensureKnowledgeChunks, getKnowledge, KNOWLEDGE_GAP_SQL, putKnowledge, type KnowledgeInput } from "../src/knowledge";
import { decodeRef, encodeRef } from "../src/ref";
import { ingestWorkNote, type WorkNoteInput } from "../src/notes";
import { deleteSubmission } from "../src/submissions";
import { fileHistory, recall, repoState, search } from "../src/queries";
import { enrollRepo } from "../src/repos";
import { createApp } from "../src/server";

let db: Database;
let dataDir: string;
let dev: AuthUser;
let ba: AuthUser;
let tokens: { dev: string; ba: string };

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  tokens = { dev: createUser(db, "dev1", "dev").token, ba: createUser(db, "an", "ba").token };
  const user = (name: string) => db.query("SELECT id, name, role FROM users WHERE name = ?").get(name) as AuthUser;
  dev = user("dev1");
  ba = user("an");
  for (const name of ["his-server", "his-web"]) {
    enrollRepo(db, dev, {
      project: "his", repo: name, origin: `git@example.com:org/${name}.git`, conventions: "generic",
      default_branch: "main", exclude: [], feature_regex: "",
    });
  }
  dataDir = mkdtempSync(join(tmpdir(), "knowledge-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const input = (over: Partial<KnowledgeInput> = {}): KnowledgeInput => ({
  project: "his", repo: "his-server", kind: "decision", title: "Dùng PostgreSQL cho báo cáo", body: "Báo cáo đọc từ bản sao PostgreSQL.",
  refs: { files: ["src/Report.cs"], features: ["M02F00720"], tickets: ["HIS-12"] }, ...over,
});
const put = (over: Partial<KnowledgeInput> = {}, user = dev) => putKnowledge(db, dataDir, user, input(over));
const count = (sql: string) => (db.query(sql).get() as { n: number }).n;
const payloadDirs = () => (existsSync(join(dataDir, "submissions")) ? readdirSync(join(dataDir, "submissions")) : []);

async function expectHttp(fn: () => unknown, status: number, message?: string) {
  let err: unknown;
  try { await fn(); } catch (e) { err = e; }
  expect(err).toBeInstanceOf(HttpError);
  expect((err as HttpError).status).toBe(status);
  if (message) expect((err as HttpError).message).toBe(message);
}

describe("putKnowledge", () => {
  test("put stores a decision for a repo and get returns it with refs", () => {
    const r = put({ key: "dung-postgres", agent: "claude-code" });
    expect(r).toEqual({ key: "dung-postgres", version: 1, created: true });
    const item = getKnowledge(db, "his", "his-server", "dung-postgres")!;
    expect(item).toMatchObject({
      key: "dung-postgres", kind: "decision", title: "Dùng PostgreSQL cho báo cáo", body: "Báo cáo đọc từ bản sao PostgreSQL.",
      repo: "his-server", status: "active", version: 1, agent: "claude-code",
      refs: { files: ["src/Report.cs"], features: ["M02F00720"], tickets: ["HIS-12"] },
    });
    expect(item.superseded_by).toBeUndefined();
    expect(item.updated_at).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(item.source).toMatchObject({ repo: "his-server", file: "dung-postgres", kind: "knowledge" });
    const sub = db.query("SELECT kind, repo, branch, \"commit\" AS c FROM submissions WHERE id = ?").get(item.source.submission_id) as any;
    expect(sub).toEqual({ kind: "knowledge", repo: "his-server", branch: "", c: "" });
    const refs = db.query("SELECT repo, kind, value FROM note_refs WHERE submission_id = ? ORDER BY kind").all(item.source.submission_id);
    expect(refs).toEqual([
      { repo: "his-server", kind: "feature", value: "M02F00720" },
      { repo: "his-server", kind: "file", value: "src/Report.cs" },
      { repo: "his-server", kind: "ticket", value: "HIS-12" },
    ]);
    expect(getKnowledge(db, "his", "his-server", "khong-co")).toBeNull();
    expect(getKnowledge(db, "his", undefined, "dung-postgres")).toBeNull();
  });

  test("writing the same key again makes version 2 and keeps version 1 readable", () => {
    put({ key: "k1", title: "Bản một", body: "nội dung một", agent: "codex" });
    const r = put({ key: "k1", title: "Bản hai", body: "nội dung hai" });
    expect(r).toEqual({ key: "k1", version: 2, created: false });
    const item = getKnowledge(db, "his", "his-server", "k1")!;
    expect(item).toMatchObject({ version: 2, title: "Bản hai", body: "nội dung hai" });
    expect(item.agent).toBeUndefined();
    expect(item.versions.map((v) => [v.version, v.title, v.body, v.agent])).toEqual([
      [1, "Bản một", "nội dung một", "codex"],
      [2, "Bản hai", "nội dung hai", undefined],
    ]);
    expect(count("SELECT COUNT(*) n FROM submissions WHERE kind = 'knowledge'")).toBe(2);
  });

  test("a missing key is derived from a Vietnamese title", () => {
    expect(put({ title: "Dùng PostgreSQL cho báo cáo" }).key).toBe("dung-postgresql-cho-bao-cao");
    expect(put({ title: "Đường dẫn  &  Điều kiện!!", repo: "his-web" }).key).toBe("duong-dan-dieu-kien");
    expect(put({ title: "a".repeat(100), repo: "his-web" }).key).toBe("a".repeat(64));
    expect(put({ title: `${"a".repeat(63)} b`, repo: "his-web" }).key).toBe("a".repeat(63));
    expect(() => put({ title: "!!! 🎉" })).toThrow("invalid_field:key");
  });

  test("the same key may exist once per repo and once for the project", () => {
    expect(put({ key: "chung", repo: "his-server", title: "của server" }).created).toBe(true);
    expect(put({ key: "chung", repo: "his-web", title: "của web" }).created).toBe(true);
    expect(put({ key: "chung", repo: undefined, title: "của project" }).created).toBe(true);
    expect(getKnowledge(db, "his", "his-server", "chung")!.title).toBe("của server");
    expect(getKnowledge(db, "his", "his-web", "chung")!.title).toBe("của web");
    const p = getKnowledge(db, "his", undefined, "chung")!;
    expect(p.title).toBe("của project");
    expect(p.repo).toBeUndefined();
    expect(p.source.repo).toBeUndefined();
    expect(put({ key: "chung", repo: "his-server", title: "server lần 2" })).toMatchObject({ version: 2, created: false });
    expect(getKnowledge(db, "his", undefined, "chung")!.version).toBe(1);
  });

  test("supersedes marks the old item and must name an existing key in the same scope", async () => {
    put({ key: "cu", title: "Cũ" });
    put({ key: "khac-repo", repo: "his-web" });
    put({ key: "cua-project", repo: undefined });
    const r = put({ key: "moi", title: "Mới", supersedes: "cu" });
    expect(r).toEqual({ key: "moi", version: 1, created: true });
    const old = getKnowledge(db, "his", "his-server", "cu")!;
    expect(old).toMatchObject({ status: "superseded", superseded_by: "moi", version: 1 });
    expect(getKnowledge(db, "his", "his-server", "moi")!.status).toBe("active");

    const before = count("SELECT COUNT(*) n FROM submissions");
    await expectHttp(() => put({ key: "x1", supersedes: "khong-co" }), 422, "invalid_field:supersedes");
    await expectHttp(() => put({ key: "x2", supersedes: "khac-repo" }), 422, "invalid_field:supersedes");
    await expectHttp(() => put({ key: "x3", supersedes: "cua-project" }), 422, "invalid_field:supersedes");
    await expectHttp(() => put({ key: "x4", supersedes: "x4" }), 422, "invalid_field:supersedes");
    await expectHttp(() => put({ key: "moi", supersedes: "moi" }), 422, "invalid_field:supersedes");
    await expectHttp(() => put({ key: "x5", supersedes: "BAD KEY" }), 422, "invalid_field:supersedes");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(before);
    expect(getKnowledge(db, "his", "his-web", "khac-repo")!.status).toBe("active");

    // an item that is already superseded or retired keeps its own state
    put({ key: "nghi", status: "retired" });
    put({ key: "moi-hai", supersedes: "nghi" });
    put({ key: "moi-ba", supersedes: "cu" });
    expect(getKnowledge(db, "his", "his-server", "nghi")).toMatchObject({ status: "retired" });
    expect(getKnowledge(db, "his", "his-server", "cu")).toMatchObject({ status: "superseded", superseded_by: "moi" });
  });

  const activeKeys = () =>
    ((repoState(db, "his", "his-server", "main") as unknown as { knowledge: { key: string }[] }).knowledge).map((l) => l.key);

  test("an item that was superseded and is resubmitted with supersedes becomes active and its target superseded", () => {
    put({ key: "a", title: "Mục A" });
    put({ key: "b", title: "Mục B", supersedes: "a" });
    expect(getKnowledge(db, "his", "his-server", "a")).toMatchObject({ status: "superseded", superseded_by: "b" });
    put({ key: "a", title: "Mục A", supersedes: "b" });
    expect(getKnowledge(db, "his", "his-server", "a")).toMatchObject({ status: "active", version: 2 });
    expect(getKnowledge(db, "his", "his-server", "a")!.superseded_by).toBeUndefined();
    expect(getKnowledge(db, "his", "his-server", "b")).toMatchObject({ status: "superseded", superseded_by: "a" });
    expect(activeKeys()).toEqual(["a"]);
  });

  test("a retired item resubmitted with supersedes becomes active", () => {
    put({ key: "a", title: "Mục A", status: "retired" });
    put({ key: "b", title: "Mục B" });
    put({ key: "a", title: "Mục A", supersedes: "b" });
    expect(getKnowledge(db, "his", "his-server", "a")).toMatchObject({ status: "active", version: 2 });
    expect(getKnowledge(db, "his", "his-server", "b")).toMatchObject({ status: "superseded", superseded_by: "a" });
    expect(activeKeys()).toEqual(["a"]);
  });

  test("supersedes with an explicit non-active status is refused and neither item changes", async () => {
    put({ key: "a", title: "Mục A" });
    put({ key: "b", title: "Mục B" });
    const before = count("SELECT COUNT(*) n FROM submissions");
    await expectHttp(() => put({ key: "b", title: "Mục B", supersedes: "a", status: "retired" }), 422, "invalid_field:status");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(before);
    expect(getKnowledge(db, "his", "his-server", "a")).toMatchObject({ status: "active", version: 1 });
    expect(getKnowledge(db, "his", "his-server", "b")).toMatchObject({ status: "active", version: 1 });
  });

  test("retiring an item keeps its history", () => {
    put({ key: "k", title: "Một", body: "b1" });
    expect(put({ key: "k", title: "Hai", body: "b2", status: "retired" })).toEqual({ key: "k", version: 2, created: false });
    const item = getKnowledge(db, "his", "his-server", "k")!;
    expect(item.status).toBe("retired");
    expect(item.versions.map((v) => v.version)).toEqual([1, 2]);
    expect(item.versions[0]!.body).toBe("b1");
    put({ key: "k", title: "Ba", body: "b3" });
    expect(getKnowledge(db, "his", "his-server", "k")!.versions).toHaveLength(3);
  });

  test("rewriting a retired item without a status keeps it retired", () => {
    put({ key: "k", status: "retired" });
    expect(put({ key: "k", title: "Sửa lỗi chính tả" }).version).toBe(2);
    expect(getKnowledge(db, "his", "his-server", "k")).toMatchObject({ status: "retired", version: 2, title: "Sửa lỗi chính tả" });
    put({ key: "cu" });
    put({ key: "moi", supersedes: "cu" });
    put({ key: "cu", body: "sửa nhỏ" });
    expect(getKnowledge(db, "his", "his-server", "cu")).toMatchObject({ status: "superseded", superseded_by: "moi", version: 2 });
  });

  test("an explicit status active brings a retired item back", () => {
    put({ key: "k", status: "retired" });
    put({ key: "k", status: "active" });
    expect(getKnowledge(db, "his", "his-server", "k")).toMatchObject({ status: "active", version: 2 });
    put({ key: "cu" });
    put({ key: "moi", supersedes: "cu" });
    put({ key: "cu", status: "active" });
    const back = getKnowledge(db, "his", "his-server", "cu")!;
    expect(back.status).toBe("active");
    expect(back.superseded_by).toBeUndefined();
  });

  test("a derived key that collides with a different title is refused with key_exists and nothing is written", async () => {
    put({ title: "Dùng UTC", body: "bản đầu" });
    const before = count("SELECT COUNT(*) n FROM submissions");
    await expectHttp(() => put({ title: "dùng utc!", body: "bản khác" }), 409, "key_exists");
    const long = "x".repeat(70);
    put({ title: long + "1", repo: "his-web" });
    await expectHttp(() => put({ title: long + "2", repo: "his-web" }), 409, "key_exists");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(before + 1);
    expect(getKnowledge(db, "his", "his-server", "dung-utc")).toMatchObject({ version: 1, body: "bản đầu" });
    expect(payloadDirs()).toHaveLength(before + 1);
    // an explicit key still rewrites on purpose
    expect(put({ key: "dung-utc", title: "dùng utc!", body: "bản khác" })).toEqual({ key: "dung-utc", version: 2, created: false });
  });

  test("the same title without a key rewrites the item", () => {
    put({ title: "Dùng UTC", body: "bản đầu" });
    expect(put({ title: "Dùng UTC", body: "bản hai" })).toEqual({ key: "dung-utc", version: 2, created: false });
    expect(getKnowledge(db, "his", "his-server", "dung-utc")!.body).toBe("bản hai");
  });

  test("a title that is only a masked secret is refused", async () => {
    await expectHttp(() => put({ title: "password=Zz9Fake12345" }), 422, "invalid_field:title");
    await expectHttp(() => put({ key: "co-khoa", title: "password=Zz9Fake12345" }), 422, "invalid_field:title");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
    expect(payloadDirs()).toEqual([]);
  });

  test("a knowledge item with a file ref is not returned as a work note by the existing queries", () => {
    put({ key: "ref-file", title: "Chuyện Report", body: "về Report", refs: { files: ["src/Report.cs"], features: ["M02F00720"], tickets: [] } });
    ingestWorkNote(db, dataDir, dev, {
      project: "his", repo: "his-server", branch: "main", commit: "c1", session_id: "s1", auto: false, dirty: false,
      refs: { files: ["src/Report.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing: "sửa Report", done: "b", decisions: "c", abandoned: "d", pointers: "e", next: "f" },
    });
    const file = fileHistory(db, "his", "his-server", "src/Report.cs") as { notes: { source: { kind: string } }[] };
    expect(file.notes).toHaveLength(1);
    const state = repoState(db, "his", "his-server", "main") as { notes: unknown[]; unwritten: unknown[] };
    expect(state.notes).toHaveLength(1);
    expect(state.unwritten).toEqual([]);
    const items = recall(db, { project: "his", repo: "his-server", prompt: "Report src/Report.cs M02F00720 Chuyện", exclude: [] });
    // recall may return the item, as a knowledge item with its own key, never as a work note
    const asKnowledge = items.filter((i) => i.title === "Chuyện Report");
    expect(asKnowledge.map((i) => [i.kind, i.source.kind, i.key])).toEqual([["knowledge", "knowledge", "knowledge:his-server:ref-file"]]);
    for (const i of items.filter((x) => x.kind === "note")) expect(i.source.kind).toBe("note");
  });

  test("empty title, body over 2000 characters, bad key, bad kind and unknown repo are refused and nothing is written", async () => {
    const bad: [Partial<KnowledgeInput>, string][] = [
      [{ title: "" }, "invalid_field:title"],
      [{ title: "   " }, "invalid_field:title"],
      [{ title: "x".repeat(201) }, "invalid_field:title"],
      [{ body: "" }, "invalid_field:body"],
      [{ body: "x".repeat(2001) }, "invalid_field:body"],
      [{ key: "Có-Hoa" }, "invalid_field:key"],
      [{ key: "UPPER" }, "invalid_field:key"],
      [{ key: "-bat-dau" }, "invalid_field:key"],
      [{ key: "a".repeat(65) }, "invalid_field:key"],
      [{ key: "" }, "invalid_field:key"],
      [{ kind: "idea" as never }, "invalid_field:kind"],
      [{ repo: "khong-ghi-danh" }, "invalid_field:repo"],
      [{ agent: "Claude Code" }, "invalid_field:agent"],
      [{ status: "superseded" as never }, "invalid_field:status"],
      [{ refs: { files: "a" as never } }, "invalid_field:refs.files"],
      [{ refs: { files: Array.from({ length: 51 }, (_, i) => `f${i}.cs`) } }, "invalid_field:refs.files"],
      [{ title: undefined as never }, "missing_field:title"],
      [{ body: 5 as never }, "missing_field:body"],
      [{ kind: undefined as never }, "missing_field:kind"],
    ];
    for (const [over, reason] of bad) await expectHttp(() => put(over), 422, reason);
    await expectHttp(() => putKnowledge(db, dataDir, dev, input({ project: "nope" })), 404, "project_not_found");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM knowledge")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM note_refs")).toBe(0);
    expect(payloadDirs()).toEqual([]);
  });

  test("a title and a body at the limits are accepted, counted in code points", () => {
    expect(put({ key: "gioi-han", title: "😀".repeat(200), body: "ệ😀".repeat(1000) }).version).toBe(1);
    expect(getKnowledge(db, "his", "his-server", "gioi-han")!.body).toBe("ệ😀".repeat(1000));
    expect(() => put({ key: "qua-gioi-han", body: "😀".repeat(2001) })).toThrow("invalid_field:body");
  });

  test("refs are de-duplicated, empty entries dropped and secrets removed", () => {
    const r = put({ key: "refs", refs: { files: ["a.cs", "a.cs", "", "  ", "b.cs", "token=AbcDef123456789"], features: [], tickets: [] } });
    const refs = db.query("SELECT value FROM note_refs WHERE submission_id = ? ORDER BY value").all(
      getKnowledge(db, "his", "his-server", r.key)!.source.submission_id,
    ) as { value: string }[];
    expect(refs.map((x) => x.value)).toEqual(["a.cs", "b.cs"]);
    expect(getKnowledge(db, "his", "his-server", "refs")!.refs.files).toEqual(["a.cs", "b.cs"]);
    expect(put({ key: "no-refs", refs: undefined }).version).toBe(1);
    expect(getKnowledge(db, "his", "his-server", "no-refs")!.refs).toEqual({ files: [], features: [], tickets: [] });
  });

  test("a ba user cannot write knowledge", async () => {
    await expectHttp(() => put({}, ba), 403);
    expect(count("SELECT COUNT(*) n FROM knowledge")).toBe(0);
    const admin = { id: dev.id, name: "root", role: "admin" } as AuthUser;
    expect(put({ key: "boi-admin" }, admin).created).toBe(true);
  });

  test("a password line in the body is redacted before it is stored", () => {
    const secret = "Server=db;User Id=sa;Password=Abc12345;";
    const r = put({ key: "bi-mat", title: "Cấu hình", body: `Dùng cấu hình\n${secret}\nxong phần này` });
    const item = getKnowledge(db, "his", "his-server", r.key)!;
    expect(item.body).not.toContain("Abc12345");
    expect(item.body).toMatch(/\[ctxhub: redacted \w+\]/);
    expect(item.body).toContain("Dùng cấu hình");
    expect(item.body).toContain("xong phần này");
    const titled = put({ key: "tieu-de-bi-mat", title: "Cấu hình\npassword=Zz9Fake12345" });
    expect(getKnowledge(db, "his", "his-server", titled.key)!.title).toMatch(/^Cấu hình\n\[ctxhub: redacted \w+\]$/);
    const files = payloadDirs().map((d) => readFileSync(join(dataDir, "submissions", d, "knowledge.md"), "utf8")).join("\n");
    expect(files).not.toContain("Abc12345");
    expect(files).not.toContain("Zz9Fake12345");
    expect(JSON.stringify(db.query("SELECT * FROM knowledge").all())).not.toContain("Abc12345");
    expect(JSON.stringify(db.query("SELECT * FROM submissions").all())).not.toContain("Zz9Fake12345");
  });

  test("a work note and a knowledge item keep the agent that wrote them; old notes have none", () => {
    const note = (over: Partial<WorkNoteInput> = {}) => ingestWorkNote(db, dataDir, dev, {
      project: "his", repo: "his-server", branch: "main", commit: "c1", session_id: "s1", auto: false, dirty: false,
      refs: { files: [], symbols: [], features: [], tickets: [] },
      sections: { doing: "a", done: "b", decisions: "c", abandoned: "d", pointers: "e", next: "f" }, ...over,
    });
    const old = note();
    const named = note({ session_id: "s2", agent: "codex" });
    const agentOf = (id: number) => (db.query("SELECT agent FROM work_notes WHERE submission_id = ?").get(id) as { agent: string | null }).agent;
    expect(agentOf(old.id)).toBeNull();
    expect(agentOf(named.id)).toBe("codex");
    expect(() => note({ agent: "Có Hoa" })).toThrow("invalid_field:agent");
    expect(() => note({ agent: "-x" })).toThrow("invalid_field:agent");
    expect(put({ key: "a1", agent: "antigravity" }).version).toBe(1);
    expect(getKnowledge(db, "his", "his-server", "a1")!.agent).toBe("antigravity");
    expect(getKnowledge(db, "his", "his-server", "a1")!.versions[0]!.agent).toBe("antigravity");
    put({ key: "a2" });
    expect("agent" in getKnowledge(db, "his", "his-server", "a2")!).toBe(false);
  });
});

describe("schema", () => {
  test("an existing database gets the knowledge table without losing data", () => {
    const dir = mkdtempSync(join(tmpdir(), "knowledge-db-"));
    try {
      const path = join(dir, "hub.sqlite");
      const old = new Database(path, { create: true });
      old.exec(`
        CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, role TEXT NOT NULL CHECK (role IN ('ba','dev','admin')),
          token_hash TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), revoked_at TEXT);
        CREATE TABLE projects (id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE, name TEXT NOT NULL, default_branch TEXT NOT NULL);
        CREATE TABLE submissions (id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id), kind TEXT NOT NULL,
          submitter_id INTEGER REFERENCES users(id), created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
          repo TEXT NOT NULL, branch TEXT NOT NULL, "commit" TEXT NOT NULL, ancestors_json TEXT NOT NULL DEFAULT '[]',
          engine_version TEXT, summary TEXT, payload_path TEXT, payload_pruned INTEGER NOT NULL DEFAULT 0,
          divergent INTEGER NOT NULL DEFAULT 0, meta_json TEXT);
        CREATE TABLE work_notes (submission_id INTEGER PRIMARY KEY REFERENCES submissions(id),
          session_id TEXT NOT NULL, auto INTEGER NOT NULL, dirty INTEGER NOT NULL, refs_json TEXT NOT NULL, sections_json TEXT);
        INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main');
        INSERT INTO submissions(project_id, kind, repo, branch, "commit") VALUES (1, 'work-note', 'r', 'main', 'c1');
        INSERT INTO work_notes(submission_id, session_id, auto, dirty, refs_json) VALUES (1, 's1', 1, 0, '{}');
      `);
      old.close();

      const upgraded = openDb(path);
      const tables = (upgraded.query("SELECT name FROM sqlite_master WHERE type = 'table'").all() as { name: string }[]).map((t) => t.name);
      expect(tables).toContain("knowledge");
      const note = upgraded.query("SELECT session_id, agent FROM work_notes WHERE submission_id = 1").get();
      expect(note).toEqual({ session_id: "s1", agent: null });
      expect(upgraded.query("SELECT COUNT(*) n FROM submissions").get()).toEqual({ n: 1 });
      upgraded.close();
      openDb(path).close(); // a second open changes nothing and does not fail
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("hub_submit kind knowledge", () => {
  let app: ReturnType<typeof createApp>;
  beforeEach(() => {
    app = createApp({ db, dataDir });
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
  async function submit(token: string, args: Record<string, unknown>) {
    const body = await rpc(token, "tools/call", { name: "hub_submit", arguments: args });
    return { isError: body.result.isError as boolean | undefined, data: JSON.parse(body.result.content[0].text) };
  }

  test("hub_submit with kind knowledge stores an item and tools/list still has 13 tools", async () => {
    const r = await submit(tokens.dev, {
      kind: "knowledge", project: "his",
      knowledge: { repo: "his-server", kind: "convention", title: "Đặt tên service", body: "Service kết thúc bằng Service.", agent: "codex" },
    });
    expect(r.isError).toBeFalsy();
    expect(r.data).toEqual({ key: "dat-ten-service", version: 1, created: true });
    expect(getKnowledge(db, "his", "his-server", "dat-ten-service")).toMatchObject({ kind: "convention", agent: "codex" });
    const list = await rpc(tokens.dev, "tools/list");
    expect(list.result.tools).toHaveLength(13);

    const bad = await submit(tokens.dev, { kind: "knowledge", project: "his", knowledge: { kind: "fact", title: "", body: "x" } });
    expect(bad.isError).toBe(true);
    expect(bad.data).toEqual({ error: 422, reason: "invalid_field:title" });
    const none = await submit(tokens.dev, { kind: "knowledge", project: "his" });
    expect(none.data).toEqual({ error: 422, reason: "missing_field:knowledge" });
    const denied = await submit(tokens.ba, { kind: "knowledge", project: "his", knowledge: { kind: "fact", title: "t", body: "b" } });
    expect(denied.data.error).toBe(403);
    expect(count("SELECT COUNT(*) n FROM knowledge")).toBe(1);
  });

  test("hub_submit reports key_exists and logs the size of a knowledge payload, not its text", async () => {
    const item = { kind: "fact", title: "Dùng UTC", body: "nội dung bí mật thường" };
    await submit(tokens.dev, { kind: "knowledge", project: "his", knowledge: item });
    const r = await submit(tokens.dev, { kind: "knowledge", project: "his", knowledge: { ...item, title: "dùng utc!" } });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 409, reason: "key_exists" });
    const logged = (db.query("SELECT args_json FROM tool_log WHERE tool = 'hub_submit'").all() as { args_json: string }[]).map((x) => x.args_json).join("\n");
    expect(logged).not.toContain("nội dung bí mật thường");
    expect(logged).not.toContain("Dùng UTC");
    expect(logged).toContain('"knowledge":{"bytes":');
  });
});

describe("reading knowledge", () => {
  const age = (key: string, at: string) =>
    db.query("UPDATE submissions SET created_at = ? WHERE id IN (SELECT submission_id FROM knowledge WHERE key = ?)").run(at, key);
  const stateOf = (repo = "his-server") => repoState(db, "his", repo, "main") as unknown as { knowledge: any[] };
  const fileOf = (path: string, repo = "his-server") => fileHistory(db, "his", repo, path) as unknown as { knowledge: any[] };
  const ask = (prompt: string, exclude: string[] = [], repo = "his-server") => recall(db, { project: "his", repo, prompt, exclude });
  const workNote = (doing: string, over: Partial<WorkNoteInput> = {}) =>
    ingestWorkNote(db, dataDir, dev, {
      project: "his", repo: "his-server", branch: "main", commit: "c1", session_id: "s1", auto: false, dirty: false,
      refs: { files: [], symbols: [], features: [], tickets: [] },
      sections: { doing, done: "-", decisions: "-", abandoned: "-", pointers: "-", next: "-" }, ...over,
    });

  test("state lists at most five active items, repo items before project items, newest first", () => {
    for (const [i, key] of ["r1", "r2", "r3", "r4"].entries()) { put({ key, title: `Mục repo ${key}` }); age(key, `2026-10-0${i + 1}T00:00:00.000Z`); }
    for (const [i, key] of ["p1", "p2", "p3"].entries()) { put({ key, repo: undefined, title: `Mục project ${key}` }); age(key, `2026-10-1${i}T00:00:00.000Z`); }
    const lines = stateOf().knowledge;
    expect(lines.map((l) => l.key)).toEqual(["r4", "r3", "r2", "r1", "p3"]);
    expect(Object.keys(lines[0]).sort()).toEqual(["key", "kind", "repo", "source", "title", "updated_at"]);
    expect(lines[0]).toMatchObject({ kind: "decision", title: "Mục repo r4", repo: "his-server", source: { file: "r4", kind: "knowledge", repo: "his-server" } });
    expect(Object.keys(lines[4]).sort()).toEqual(["key", "kind", "source", "title", "updated_at"]);
    expect(lines[4].source).toMatchObject({ kind: "knowledge", file: "p3" });
    expect(lines[4].source.repo).toBeUndefined();
    expect(JSON.stringify(lines)).not.toContain("Báo cáo đọc từ bản sao");
  });

  test("an item rewritten five times is one line with its current title, and 200 items still give five lines", () => {
    for (let i = 1; i <= 5; i++) put({ key: "viet-lai", title: `Bản số ${i}` });
    expect(stateOf().knowledge).toMatchObject([{ key: "viet-lai", title: "Bản số 5" }]);
    for (let i = 0; i < 200; i++) put({ key: `pj-${i}`, repo: undefined, title: `Mục project số ${i}` });
    expect(stateOf().knowledge).toHaveLength(5);
  });

  test("items of another repo of the same project are not in this repo's state; project items are", () => {
    put({ key: "cua-server", title: "Mục của server" });
    put({ key: "cua-web", repo: "his-web", title: "Mục của web" });
    put({ key: "chung", repo: undefined, title: "Mục chung" });
    expect(stateOf("his-server").knowledge.map((l) => l.key).sort()).toEqual(["chung", "cua-server"]);
    expect(stateOf("his-web").knowledge.map((l) => l.key).sort()).toEqual(["chung", "cua-web"]);
    expect(ask("Mục của web").map((i) => i.key)).toEqual([]);
  });

  test("superseded and retired items are not in state, file or recall", () => {
    const refs = { files: ["src/Report.cs"], features: [], tickets: ["HIS-9"] };
    put({ key: "x", title: "Dùng ElasticSearch tìm kiếm", body: "ElasticSearch tìm kiếm toàn văn", refs });
    put({ key: "z", title: "Quy ước Redis bộ nhớ đệm", body: "Redis bộ nhớ đệm phiên", refs });
    put({ key: "y", title: "Dùng Lucene thay thế", body: "Lucene tìm kiếm thay thế", refs, supersedes: "x" });
    put({ key: "z", status: "retired", title: "Quy ước Redis bộ nhớ đệm", body: "Redis bộ nhớ đệm phiên", refs });
    expect(stateOf().knowledge.map((l) => l.key)).toEqual(["y"]);
    expect(fileOf("src/Report.cs").knowledge.map((l) => l.key)).toEqual(["y"]);
    expect(ask("HIS-9").map((i) => i.key)).toEqual(["knowledge:his-server:y"]);
    expect(ask("ElasticSearch tìm kiếm").map((i) => i.title)).not.toContain("Dùng ElasticSearch tìm kiếm");
    expect(ask("Redis bộ nhớ đệm")).toEqual([]);
  });

  test("file view lists the items that reference the file, with the first line of the body", () => {
    put({ key: "a", kind: "convention", title: "Quy ước báo cáo", body: "Dòng đầu tiên\n\nDòng hai", refs: { files: ["src/Report.cs", "src/Báo cáo/Tệp 1.cs"] } });
    put({ key: "b", repo: undefined, title: "Mục chung", body: "Chung cho mọi repo", refs: { files: ["src/Report.cs"] } });
    put({ key: "c", title: "Mục khác", body: "Về file khác", refs: { files: ["src/Other.cs"] } });
    put({ key: "d", repo: "his-web", title: "Mục của repo kia", body: "x", refs: { files: ["src/Report.cs"] } });
    const items = fileOf("src/Report.cs").knowledge;
    expect(items.map((i) => i.key).sort()).toEqual(["a", "b"]);
    const a = items.find((i) => i.key === "a");
    expect(a).toMatchObject({
      kind: "convention", title: "Quy ước báo cáo", first_line: "Dòng đầu tiên", repo: "his-server",
      source: { file: "a", kind: "knowledge", repo: "his-server" },
    });
    expect(a.updated_at).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(fileOf("src/Báo cáo/Tệp 1.cs").knowledge.map((i) => i.key)).toEqual(["a"]);
    // a file only an item names is still a file the hub knows something about
    expect(fileHistory(db, "his", "his-server", "src/Other.cs")).toMatchObject({ knowledge: [{ key: "c" }] });
    expect(fileHistory(db, "his", "his-server", "src/Nothing.cs")).toMatchObject({ reason: "no_match" });
  });

  test("recall puts a matching knowledge item before a matching note and honours exclude", () => {
    workNote("Đang xem báo cáo PostgreSQL bản sao đọc");
    put({ key: "dung-postgres" });
    const prompt = "báo cáo đọc từ bản sao PostgreSQL";
    const items = ask(prompt);
    expect(items.map((i) => i.kind)).toEqual(["knowledge", "note"]);
    expect(items[0]).toMatchObject({ key: "knowledge:his-server:dung-postgres", title: "Dùng PostgreSQL cho báo cáo", body: "Báo cáo đọc từ bản sao PostgreSQL." });
    expect(items[0].source).toMatchObject({ kind: "knowledge", file: "dung-postgres" });
    expect(items[0].key).not.toBe(items[1].key);
    expect(ask(prompt, [items[0].key]).map((i) => i.kind)).toEqual(["note"]);
    expect(ask(prompt, [items[0].key, items[1].key])).toEqual([]);
    // the same item matched by an identifier, a ticket here, keeps the same key
    expect(ask("HIS-12").map((i) => i.key)).toEqual([items[0].key]);
  });

  test("a recalled knowledge item carries its file refs and updated_at", () => {
    put({ key: "co-file", title: "Quy ước báo cáo PostgreSQL", body: "báo cáo PostgreSQL bản sao", refs: { files: ["src/Report.cs", "src/A.cs"] } });
    put({ key: "khong-file", repo: undefined, title: "Mục chung PostgreSQL báo cáo", body: "báo cáo PostgreSQL chung", refs: { files: [], features: [], tickets: [] } });
    const items = ask("báo cáo PostgreSQL bản sao");
    const withFiles = items.find((i) => i.key === "knowledge:his-server:co-file")!;
    expect(withFiles.refs).toEqual({ files: ["src/Report.cs", "src/A.cs"] });
    expect(withFiles.updated_at).toBe(fileOf("src/Report.cs").knowledge[0].updated_at);
    const noFiles = items.find((i) => i.key === "knowledge::khong-file")!;
    expect(noFiles.refs).toEqual({ files: [] });
    expect(noFiles.updated_at).toMatch(/^\d{4}-\d{2}-\d{2}T/);
  });

  test("recall keeps three items in total and the knowledge ones first", () => {
    for (const n of [1, 2]) put({ key: `k${n}`, title: `Cấu hình báo cáo ${n}`, body: "cấu hình báo cáo PostgreSQL" });
    for (const n of [1, 2, 3]) workNote(`cấu hình báo cáo PostgreSQL ${n}`, { session_id: `s${n}` });
    expect(ask("cấu hình báo cáo PostgreSQL").map((i) => i.kind)).toEqual(["knowledge", "knowledge", "note"]);
  });

  test("a prompt that matches nothing clearly returns no knowledge item", () => {
    put({ key: "dung-postgres" });
    expect(ask("chào anh giúp em sửa lỗi")).toEqual([]);
    expect(ask("PostgreSQL")).toEqual([]); // one meaningful word is not a clear match
    expect(ask("")).toEqual([]);
    for (const prompt of ['"báo cáo" * : ( PostgreSQL', `báo cáo ${"đọc ".repeat(5000)}`, "báo AND cáo OR NEAR(x)"]) {
      expect(() => ask(prompt)).not.toThrow();
    }
    expect(ask('"báo cáo" * : ( PostgreSQL').map((i) => i.kind)).toEqual(["knowledge"]);
  });

  test("a code named only by another repo's knowledge item does not relax the match rule", () => {
    put({ key: "web-only", repo: "his-web", title: "Mục của web", body: "nội dung riêng", refs: { tickets: ["HIS-77"], features: [], files: [] } });
    put({ key: "dung-postgres" });
    // HIS-77 is no identifier for his-server, so the word rule still applies and finds the PostgreSQL item
    expect(ask("HIS-77 báo cáo đọc từ bản sao PostgreSQL").map((i) => i.key)).toEqual(["knowledge:his-server:dung-postgres"]);
    expect(ask("HIS-77", [], "his-web").map((i) => i.key)).toEqual(["knowledge:his-web:web-only"]);
    expect(ask("HIS-77")).toEqual([]);
  });

  test("a retired, replaced or older version that names a code does not make the prompt name it", () => {
    put({ key: "dung-postgres" });
    put({ key: "da-nghi", title: "Mục đã nghỉ", body: "nội dung nghỉ", refs: { tickets: ["HIS-88"] } });
    put({ key: "da-nghi", status: "retired", title: "Mục đã nghỉ", body: "nội dung nghỉ", refs: { tickets: ["HIS-88"] } });
    put({ key: "ban-cu", title: "Bản cũ", body: "nội dung cũ", refs: { tickets: ["HIS-89"] } });
    put({ key: "ban-cu", title: "Bản cũ", body: "nội dung cũ", refs: { tickets: [] } });
    const words = "báo cáo đọc từ bản sao PostgreSQL";
    expect(ask(`HIS-88 ${words}`).map((i) => i.key)).toEqual(["knowledge:his-server:dung-postgres"]);
    expect(ask(`HIS-89 ${words}`).map((i) => i.key)).toEqual(["knowledge:his-server:dung-postgres"]);
    // the other direction: an active newest version that names the code makes it an identifier
    put({ key: "dang-dung", title: "Mục đang dùng", body: "nội dung đang dùng", refs: { tickets: ["HIS-90"] } });
    expect(ask(`HIS-90 ${words}`).map((i) => i.key)).toEqual(["knowledge:his-server:dang-dung"]);
  });

  test("an item stored before search chunks existed is backfilled when the database is opened, once", () => {
    const path = join(dataDir, "old.sqlite");
    const first = openDb(path);
    first.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    createUser(first, "dev1", "dev");
    const user = first.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
    enrollRepo(first, user, {
      project: "his", repo: "his-server", origin: "git@example.com:org/his-server.git", conventions: "generic",
      default_branch: "main", exclude: [], feature_regex: "",
    });
    putKnowledge(first, dataDir, user, input({ key: "dung-postgres" }));
    putKnowledge(first, dataDir, user, input({ key: "dung-postgres" })); // a second version: still one chunk
    first.run("DELETE FROM chunks_fts WHERE rowid IN (SELECT id FROM chunks WHERE origin = 'knowledge')");
    first.run("DELETE FROM chunks WHERE origin = 'knowledge'");
    first.close();

    const chunks = (d: Database) => (d.query("SELECT COUNT(*) n FROM chunks WHERE origin = 'knowledge'").get() as { n: number }).n;
    const again = openDb(path);
    expect(chunks(again)).toBe(1);
    expect((search(again, "PostgreSQL", { project: "his" }) as { kind: string }[]).map((h) => h.kind)).toEqual(["knowledge"]);
    expect(recall(again, { project: "his", repo: "his-server", prompt: "báo cáo đọc từ bản sao PostgreSQL", exclude: [] }).map((i) => i.kind)).toEqual(["knowledge"]);
    again.close();
    const third = openDb(path);
    expect(chunks(third)).toBe(1);
    expect((third.query("SELECT COUNT(*) n FROM chunks_fts").get() as { n: number }).n).toBe(1);
    third.close();
  });

  test("the backfill check looks chunks up through an index and adds nothing on a hub that is up to date", () => {
    const path = join(dataDir, "many.sqlite");
    const big = openDb(path);
    big.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    createUser(big, "dev1", "dev");
    const user = big.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
    big.transaction(() => {
      const add = big.prepare("INSERT INTO chunks(submission_id, project_id, file, heading, text, origin) VALUES (NULL, 1, 'f', 'h', 't', 'document')");
      for (let i = 0; i < 20000; i++) add.run();
    })();
    for (let i = 0; i < 300; i++) putKnowledge(big, dataDir, user, { project: "his", key: `k${i}`, kind: "fact", title: `Mục ${i}`, body: "nội dung" });
    big.close();

    const reopened = openDb(path);
    const plan = (reopened.query(`EXPLAIN QUERY PLAN ${KNOWLEDGE_GAP_SQL}`).all(null, null, null) as { detail: string }[]).map((r) => r.detail).join("\n");
    expect(plan).not.toMatch(/SCAN c\b|SCAN chunks/);
    expect(plan).toContain("idx_chunks_knowledge");
    expect(reopened.query(KNOWLEDGE_GAP_SQL).all(null, null, null)).toEqual([]);
    const before = (reopened.query("SELECT COUNT(*) n FROM chunks").get() as { n: number }).n;
    ensureKnowledgeChunks(reopened);
    expect((reopened.query("SELECT COUNT(*) n FROM chunks").get() as { n: number }).n).toBe(before);
    reopened.close();
  });

  test("deleting the newest version leaves the previous one current and searchable", () => {
    put({ key: "k", title: "Bản một", body: "nội dung zebra" });
    put({ key: "k", title: "Bản hai", body: "nội dung hươu" });
    const newest = getKnowledge(db, "his", "his-server", "k")!.source.submission_id;
    deleteSubmission(db, dataDir, newest);
    expect(getKnowledge(db, "his", "his-server", "k")).toMatchObject({ version: 1, title: "Bản một" });
    expect((search(db, "zebra", { project: "his" }) as { source: { file: string } }[]).map((h) => h.source.file)).toEqual(["k"]);
    expect(search(db, "hươu", { project: "his" })).toMatchObject({ reason: "no_match" });
    expect(count("SELECT COUNT(*) n FROM chunks WHERE origin = 'knowledge'")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM chunks_fts")).toBe(1);
    // deleting an older version changes nothing
    put({ key: "k", title: "Bản ba", body: "nội dung sói" });
    const older = getKnowledge(db, "his", "his-server", "k")!.versions;
    expect(older).toHaveLength(2);
    deleteSubmission(db, dataDir, db.query("SELECT submission_id AS id FROM knowledge WHERE key = 'k' AND version = 1").get()!["id" as never]);
    expect(count("SELECT COUNT(*) n FROM chunks WHERE origin = 'knowledge'")).toBe(1);
  });

  test("a prompt typed without diacritics, with d for đ, still finds an item", () => {
    put({ key: "dinh-dang", title: "Định dạng ngày", body: "Ngày hiển thị theo định dạng dd/MM/yyyy" });
    expect(ask("dinh dang ngay").map((i) => i.key)).toEqual(["knowledge:his-server:dinh-dang"]);
  });

  describe("through the MCP tools", () => {
    let app: ReturnType<typeof createApp>;
    beforeEach(() => { app = createApp({ db, dataDir }); });
    async function call(tool: string, args: Record<string, unknown>) {
      const res = await app.fetch(new Request("http://hub/mcp", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${tokens.dev}` },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: tool, arguments: args } }),
      }));
      const body = (await res.json()) as any;
      return { isError: body.result.isError as boolean | undefined, data: JSON.parse(body.result.content[0].text) };
    }

    test("hub_search finds a superseded item and labels it", async () => {
      put({ key: "cu", title: "Dùng ElasticSearch", body: "Tìm kiếm toàn văn bằng ElasticSearch" });
      put({ key: "moi", title: "Dùng Lucene", body: "Tìm kiếm bằng Lucene", supersedes: "cu" });
      put({ key: "nghi", title: "Dùng Solr", body: "Tìm kiếm bằng Solr", status: "retired" });
      const hits = (await call("hub_search", { query: "tìm kiếm", project: "his", kinds: ["knowledge"] })).data as any[];
      const byKey = Object.fromEntries(hits.map((h) => [decodeRef(h.ref).file, h]));
      expect(Object.keys(byKey).sort()).toEqual(["cu", "moi", "nghi"]);
      expect(byKey.cu).toMatchObject({ kind: "knowledge", title: "Dùng ElasticSearch", status: "superseded", at: "knowledge:cu" });
      expect(byKey.nghi.status).toBe("retired");
      expect(byKey.moi.status).toBe("active");
      const all = (await call("hub_search", { query: "ElasticSearch", project: "his" })).data as any[];
      expect(all.map((h) => h.kind)).toEqual(["knowledge"]);
    });

    test("hub_get returns the body and both versions", async () => {
      put({ key: "k", title: "Bản một", body: "nội dung một zebra" });
      put({ key: "k", title: "Bản hai", body: "nội dung hai", agent: "codex" });
      const hit = ((await call("hub_search", { query: "hai", project: "his", kinds: ["knowledge"] })).data as any[])[0];
      const got = await call("hub_get", { ref: hit.ref });
      expect(got.isError).toBeFalsy();
      expect(got.data.text).toContain("nội dung hai");
      expect(got.data.meta).toMatchObject({ kind: "knowledge", current: true });
      expect(got.data.versions).toEqual([
        { version: 1, updated_at: expect.any(String), title: "Bản một", body: "nội dung một zebra" },
        { version: 2, updated_at: expect.any(String), title: "Bản hai", body: "nội dung hai", agent: "codex" },
      ]);
      // the source of the older version still opens the item, and says it is no longer the newest
      const older = await call("hub_get", { ref: encodeRef({ ...decodeRef(hit.ref), submission_id: decodeRef(hit.ref).submission_id - 1 }) });
      expect(older.data.text).toContain("nội dung hai");
      expect(older.data.meta.current).toBe(false);
      expect((await call("hub_get", { ref: encodeRef({ ...decodeRef(hit.ref), file: "khong-co" }) })).data).toMatchObject({ items: [], reason: "no_match" });
    });

    test("a new version replaces the searchable text of the old one", async () => {
      put({ key: "k", title: "Bản một", body: "nội dung zebra" });
      expect(((await call("hub_search", { query: "zebra", project: "his" })).data as any[])).toHaveLength(1);
      put({ key: "k", title: "Bản hai", body: "nội dung hươu" });
      expect((await call("hub_search", { query: "zebra", project: "his" })).data).toMatchObject({ reason: "no_match" });
      expect(((await call("hub_search", { query: "hươu", project: "his" })).data as any[])).toHaveLength(1);
      expect(count("SELECT COUNT(*) n FROM chunks WHERE origin = 'knowledge'")).toBe(1);
      expect(count("SELECT COUNT(*) n FROM chunks_fts")).toBe(1);
    });

    test("the timeline lists a knowledge submission with a source hub_get opens", async () => {
      put({ key: "k", title: "Bản một", body: "nội dung một" });
      put({ key: "k", title: "Bản hai", body: "nội dung hai" });
      const subs = ((await call("hub_timeline", { project: "his" })).data as any).submissions as any[];
      const items = subs.filter((s) => s.kind === "knowledge");
      expect(items).toHaveLength(2);
      for (const s of items) expect(s.source).toMatchObject({ kind: "knowledge", file: "k", repo: "his-server" });
      expect(items.map((s) => s.summary)).toEqual(["Bản hai", "Bản một"]);
      const got = await call("hub_get", { source: items[0].source });
      expect(got.data.text).toContain("nội dung hai");
      expect(got.data.versions).toHaveLength(2);
    });

    test("hub_state and hub_file return knowledge", async () => {
      put({ key: "k", title: "Bản một", body: "dòng đầu\ndòng sau", refs: { files: ["src/A.cs"] } });
      const state = (await call("hub_state", { project: "his", repo: "his-server" })).data;
      expect(state.knowledge.map((l: any) => l.key)).toEqual(["k"]);
      const file = (await call("hub_file", { project: "his", repo: "his-server", path: "src/A.cs" })).data;
      expect(file.knowledge).toMatchObject([{ key: "k", first_line: "dòng đầu" }]);
    });

    test("the logged arguments of a hub_note call hold none of the section text", async () => {
      const r = await call("hub_note", {
        project: "his", repo: "his-server", branch: "main", commit: "c1", refs: { files: [], symbols: [], features: [], tickets: [] },
        sections: { doing: "việc bí mật một", done: "việc bí mật hai", decisions: "-", abandoned: "-", pointers: "-", next: "-" },
      });
      expect(r.isError).toBeFalsy();
      const row = db.query("SELECT args_json FROM tool_log WHERE tool = 'hub_note'").get() as { args_json: string };
      expect(row.args_json).not.toContain("bí mật");
      expect(JSON.parse(row.args_json).sections).toEqual({ bytes: expect.any(Number) });
      expect(JSON.parse(row.args_json).repo).toBe("his-server");
      const sub = await call("hub_submit", { kind: "code-index", project: "his", summary: "tóm tắt riêng tư", index_gz_base64: "AA==" });
      expect(sub.isError).toBe(true);
      const logged = (db.query("SELECT args_json FROM tool_log WHERE tool = 'hub_submit'").get() as { args_json: string }).args_json;
      expect(logged).not.toContain("tóm tắt riêng tư");
    });
  });
});
