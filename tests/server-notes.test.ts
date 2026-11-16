import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestWorkNote, SECTION_TITLES, type NoteSections, type WorkNoteInput } from "../src/notes";
import { getSource } from "../src/queries";
import { search } from "../src/queries/search";
import { deleteSubmission } from "../src/submissions";

let db: Database;
let dataDir: string;
let dev: AuthUser;
let ba: AuthUser;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "hai", "dev");
  createUser(db, "an", "ba");
  const user = (name: string) => db.query("SELECT id, name, role FROM users WHERE name = ?").get(name) as AuthUser;
  dev = user("hai");
  ba = user("an");
  dataDir = mkdtempSync(join(tmpdir(), "notes-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const sections = (over: Partial<NoteSections> = {}): NoteSections => ({
  doing: "Đang sửa Save", done: "Đã xong validate", decisions: "Dùng transaction", abandoned: "Thử cache, bỏ",
  pointers: "Xem KhamBenhService", next: "Viết test", ...over,
});
const input = (over: Partial<WorkNoteInput> = {}): WorkNoteInput => ({
  project: "his", repo: "his-server", branch: "main", commit: "abc123", session_id: "s1", auto: false, dirty: true,
  refs: { files: ["src/a.cs", "src/b.cs"], symbols: ["KhamBenhService.Save"], features: ["M02F00720"], tickets: ["HIS-12"] },
  sections: sections(), ...over,
});
const submit = (n: WorkNoteInput, user = dev) => ingestWorkNote(db, dataDir, user, n);
const count = (sql: string) => (db.query(sql).get() as { n: number }).n;
const noteText = (id: number) => {
  const sub = db.query("SELECT payload_path FROM submissions WHERE id = ?").get(id) as { payload_path: string };
  return readFileSync(join(dataDir, sub.payload_path, "note.md"), "utf8");
};

async function expectHttp(fn: () => unknown, status: number, message?: string) {
  let err: unknown;
  try { await fn(); } catch (e) { err = e; }
  expect(err).toBeInstanceOf(HttpError);
  expect((err as HttpError).status).toBe(status);
  if (message) expect((err as HttpError).message).toBe(message);
}

describe("ingestWorkNote", () => {
  test("stores refs and six sections", () => {
    const r = submit(input());
    const sub = db.query("SELECT kind, repo FROM submissions WHERE id = ?").get(r.id) as any;
    expect(sub.kind).toBe("work-note");
    expect(r.redacted).toBe(0);
    const hit = (search(db, "KhamBenhService", { project: "his", kinds: ["note"] }) as any[])[0];
    const text = (getSource(db, dataDir, hit.source) as any).text as string;
    for (const title of Object.values(SECTION_TITLES)) expect(text).toContain(`## ${title}`);
    expect(noteText(r.id)).toBe(text);
    const rows = db.query("SELECT repo, kind, value FROM note_refs WHERE submission_id = ? ORDER BY kind, value").all(r.id);
    expect(rows).toEqual([
      { repo: "his-server", kind: "feature", value: "M02F00720" },
      { repo: "his-server", kind: "file", value: "src/a.cs" },
      { repo: "his-server", kind: "file", value: "src/b.cs" },
      { repo: "his-server", kind: "symbol", value: "KhamBenhService.Save" },
      { repo: "his-server", kind: "ticket", value: "HIS-12" },
    ]);
    const wn = db.query("SELECT * FROM work_notes WHERE submission_id = ?").get(r.id) as any;
    expect([wn.session_id, wn.auto, wn.dirty]).toEqual(["s1", 0, 1]);
    const chunk = db.query("SELECT origin, features_json FROM chunks WHERE submission_id = ?").all(r.id) as any[];
    expect(chunk.map((c) => c.origin)).toEqual(["note"]);
    expect(JSON.parse(chunk[0].features_json)).toEqual(["M02F00720"]);
  });

  test("auto note needs no sections", async () => {
    const r = submit(input({ auto: true, sections: undefined }));
    const text = noteText(r.id);
    expect(text).toContain("## File đã sửa");
    expect(text).toContain("src/a.cs");
    await expectHttp(() => submit(input({ auto: false, sections: undefined })), 422, "missing_field:sections");
  });

  test("rejects malformed input with missing_field", async () => {
    await expectHttp(() => submit({ ...input(), repo: undefined } as any), 422, "missing_field:repo");
    await expectHttp(() => submit({ ...input(), auto: "yes" } as any), 422, "missing_field:auto");
    const r = submit({ ...input(), refs: undefined } as any);
    expect(count(`SELECT COUNT(*) n FROM note_refs WHERE submission_id = ${r.id}`)).toBe(0);
  });

  test("rejects prose over 2000 characters", async () => {
    const total = (s: NoteSections) => Object.values(s).reduce((n, v) => n + [...v].length, 0);
    const exact = sections({ doing: "đ".repeat(1995), done: "a", decisions: "a", abandoned: "a", pointers: "a", next: "a" });
    expect(total(exact)).toBe(2000);
    submit(input({ sections: exact }));
    const over = { ...exact, done: "aa" };
    expect(total(over)).toBe(2001);
    await expectHttp(() => submit(input({ sections: over })), 422, "note_too_long");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(1);
  });

  test("redacts a connection string", () => {
    const secret = "Server=db;User Id=sa;Password=Abc12345;";
    const r = submit(input({ sections: sections({ decisions: `Dùng cấu hình\n${secret}\nxong phần này` }) }));
    expect(r.redacted).toBe(1);
    const text = noteText(r.id);
    expect(text).not.toContain("Abc12345");
    expect(text).toMatch(/\[ctxhub: redacted \w+\]/);
    expect(text).toContain("Dùng cấu hình");
    expect(text).toContain("xong phần này");
    expect(JSON.stringify(search(db, "Abc12345", { project: "his" }))).not.toContain("Abc12345");
    expect(JSON.stringify(db.query("SELECT * FROM work_notes").all())).not.toContain("Abc12345");
  });

  test("drops a ref value that is itself a secret", () => {
    const r = submit(input({ refs: { files: ["src/a.cs", "token=AbcDef123456789"], symbols: [], features: [], tickets: [] } }));
    const rows = db.query("SELECT value FROM note_refs WHERE submission_id = ?").all(r.id) as any[];
    expect(rows.map((x) => x.value)).toEqual(["src/a.cs"]);
  });

  test("ba cannot submit a work-note", async () => {
    await expectHttp(() => submit(input(), ba), 403);
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
  });

  test("unknown project is 404", async () => {
    await expectHttp(() => submit(input({ project: "nope" })), 404, "project_not_found");
  });

  test("is found by hub_search as kind note", () => {
    submit(input());
    const hits = search(db, "KhamBenhService", { project: "his" }) as any[];
    expect(hits.some((h) => h.kind === "note")).toBe(true);
  });

  test("deleting the submission removes work_notes and note_refs rows", () => {
    const r = submit(input());
    const sub = db.query("SELECT payload_path FROM submissions WHERE id = ?").get(r.id) as any;
    deleteSubmission(db, dataDir, r.id);
    expect(count("SELECT COUNT(*) n FROM work_notes")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM note_refs")).toBe(0);
    expect(existsSync(join(dataDir, sub.payload_path))).toBe(false);
  });
});
