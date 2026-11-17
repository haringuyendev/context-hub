import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Database } from "bun:sqlite";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { getKnowledge, putKnowledge, type KnowledgeInput } from "../src/knowledge";
import { ingestWorkNote, type WorkNoteInput } from "../src/notes";
import { fileHistory, recall, repoState } from "../src/queries";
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
  tokens = { dev: createUser(db, "hai", "dev").token, ba: createUser(db, "an", "ba").token };
  const user = (name: string) => db.query("SELECT id, name, role FROM users WHERE name = ?").get(name) as AuthUser;
  dev = user("hai");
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
    expect(JSON.stringify(items)).not.toContain("Chuyện Report");
    for (const i of items) expect(i.source.kind).not.toBe("knowledge");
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
