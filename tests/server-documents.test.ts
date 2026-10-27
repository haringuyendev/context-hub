import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { openDb } from "../src/db";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { ingestDocument, ingestSessionNote } from "../src/ingest";
import { extractText } from "../src/documents";

const fixture = async (name: string) => new Uint8Array(await Bun.file(join(import.meta.dir, "fixtures", "docs", name)).arrayBuffer());
const SENTENCE = "Chỉ định thuốc M02F00720 cần cảnh báo tương tác";

let db: Database;
let dataDir: string;
let user: AuthUser;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  createUser(db, "ba", "ba");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'ba'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "docs-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const count = (sql: string) => (db.query(sql).get() as { n: number }).n;
const doc = (filename: string, bytes: Uint8Array, extra: { note?: string; project?: string } = {}) =>
  ingestDocument(db, dataDir, { user, project: extra.project ?? "his", filename, bytes, note: extra.note });
const note = (text: string, project = "his") =>
  ingestSessionNote(db, dataDir, { user, project, repo: "his-server", branch: "main", commit: "abc123", text });

async function expectHttp(fn: () => unknown, status: number, message: string) {
  let err: unknown;
  try { await fn(); } catch (e) { err = e; }
  expect(err).toBeInstanceOf(HttpError);
  expect((err as HttpError).status).toBe(status);
  expect((err as HttpError).message).toBe(message);
}

function expectNothingStored() {
  expect(count("SELECT COUNT(*) n FROM submissions")).toBe(0);
  expect(count("SELECT COUNT(*) n FROM chunks")).toBe(0);
  expect(existsSync(join(dataDir, "submissions"))).toBe(false);
}

describe("extractText", () => {
  test("md and txt are utf8", async () => {
    expect((await extractText("spec.md", await fixture("spec.md"))).text).toContain(SENTENCE);
    expect((await extractText("a.txt", new TextEncoder().encode("xin chào"))).text).toBe("xin chào");
  });
  test("docx via mammoth", async () => {
    expect((await extractText("spec.docx", await fixture("spec.docx"))).text).toContain(SENTENCE);
  });
  test("pdf with text via unpdf", async () => {
    const r = await extractText("spec.pdf", await fixture("spec.pdf"));
    expect(r.reason).toBeUndefined();
    expect(r.text).toContain("M02F00720");
  });
  test("pdf without text is no_text", async () => {
    expect((await extractText("scan.pdf", await fixture("scan.pdf"))).reason).toBe("no_text");
  });
  test("extension is case-insensitive", async () => {
    expect((await extractText("SPEC.PDF", await fixture("spec.pdf"))).text).toContain("M02F00720");
    expect((await extractText("Spec.Docx", await fixture("spec.docx"))).text).toContain(SENTENCE);
  });
  test("other extensions are unsupported", async () => {
    expect((await extractText("a.xlsx", new Uint8Array([1, 2]))).reason).toBe("unsupported");
  });
  test("corrupt pdf and docx are invalid_document", async () => {
    const junk = new TextEncoder().encode("not a real file");
    await expectHttp(() => extractText("x.pdf", junk), 422, "invalid_document");
    await expectHttp(() => extractText("x.docx", junk), 422, "invalid_document");
  });
});

describe("ingestDocument", () => {
  test(".md becomes chunks with origin document and a stored payload", async () => {
    const bytes = await fixture("spec.md");
    const r = await doc("spec.md", bytes, { note: "bản nháp" });
    expect(r.chunks).toBeGreaterThanOrEqual(1);
    expect(r.reason).toBeUndefined();
    const s = db.query("SELECT * FROM submissions WHERE id = ?").get(r.id) as any;
    expect(s.kind).toBe("document");
    expect(s.submitter_id).toBe(user.id);
    expect(JSON.parse(s.meta_json)).toEqual({ filename: "spec.md", bytes: bytes.length, note: "bản nháp" });
    const chunks = db.query("SELECT origin, file, features_json FROM chunks WHERE submission_id = ?").all(r.id) as any[];
    expect(chunks.length).toBe(r.chunks);
    expect(chunks.every((c) => c.origin === "document" && c.file === "spec.md")).toBe(true);
    expect(chunks.some((c) => JSON.parse(c.features_json).includes("M02F00720"))).toBe(true);
    expect(readFileSync(join(dataDir, s.payload_path, "spec.md"))).toEqual(Buffer.from(bytes));
  });

  test("meta omits note when none given", async () => {
    const r = await doc("spec.md", await fixture("spec.md"));
    const s = db.query("SELECT meta_json FROM submissions WHERE id = ?").get(r.id) as any;
    expect(Object.keys(JSON.parse(s.meta_json))).toEqual(["filename", "bytes"]);
  });

  test("docx and pdf produce chunks", async () => {
    expect((await doc("spec.docx", await fixture("spec.docx"))).chunks).toBeGreaterThanOrEqual(1);
    expect((await doc("spec.pdf", await fixture("spec.pdf"))).chunks).toBeGreaterThanOrEqual(1);
  });

  test("Vietnamese text is searchable without diacritics", async () => {
    await doc("spec.md", await fixture("spec.md"));
    const hits = db.query("SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?").all("canh bao tuong tac");
    expect(hits.length).toBe(1);
  });

  test("scan.pdf stores the submission with 0 chunks and reason", async () => {
    const r = await doc("scan.pdf", await fixture("scan.pdf"));
    expect(r.chunks).toBe(0);
    expect(r.reason).toBe("no_text");
    expect(count("SELECT COUNT(*) n FROM submissions")).toBe(1);
    expect(count("SELECT COUNT(*) n FROM chunks")).toBe(0);
    expect(existsSync(join(dataDir, "submissions", String(r.id), "scan.pdf"))).toBe(true);
  });

  test("empty .md stores 0 chunks without failing", async () => {
    const r = await doc("empty.md", new Uint8Array());
    expect(r.chunks).toBe(0);
  });

  test("xlsx is unsupported and nothing is stored", async () => {
    await expectHttp(() => doc("a.xlsx", new Uint8Array([1])), 422, "unsupported");
    expectNothingStored();
  });

  test("corrupt pdf is invalid_document and nothing is stored", async () => {
    await expectHttp(() => doc("x.pdf", new TextEncoder().encode("junk")), 422, "invalid_document");
    expectNothingStored();
  });

  test("unknown project is 404", async () => {
    await expectHttp(() => doc("spec.md", new Uint8Array([65]), { project: "nope" }), 404, "project_not_found");
    expectNothingStored();
  });

  test("secret in document or note is rejected and never echoed", async () => {
    const secret = "AKIAABCDEFGHIJKLMNOP";
    await expectHttp(() => doc("s.md", new TextEncoder().encode(`key ${secret}`)), 422, "secret_found");
    await expectHttp(() => doc("ok.md", new TextEncoder().encode("fine"), { note: `key ${secret}` }), 422, "secret_found");
    expectNothingStored();
  });

  test("filename with path separators is stored by basename only", async () => {
    const r = await doc("../../etc/passwd.md", new TextEncoder().encode("# Tiêu đề\nnội dung"));
    const dir = join(dataDir, "submissions", String(r.id));
    expect(readdirSync(dir)).toEqual(["passwd.md"]);
    const s = db.query("SELECT meta_json FROM submissions WHERE id = ?").get(r.id) as any;
    expect(JSON.parse(s.meta_json).filename).toBe("passwd.md");
    expect((db.query("SELECT file FROM chunks WHERE submission_id = ?").get(r.id) as any).file).toBe("passwd.md");
    expect(readdirSync(join(dataDir, "submissions"))).toEqual([String(r.id)]);
  });

  test("windows-style separators are stripped too", async () => {
    const r = await doc("C:\\docs\\spec.md", new TextEncoder().encode("nội dung"));
    expect(readdirSync(join(dataDir, "submissions", String(r.id)))).toEqual(["spec.md"]);
  });
});

describe("ingestSessionNote", () => {
  test("stores one chunk with origin note, feature codes and note.md", () => {
    const r = note("Đã sửa M02F00720 cảnh báo tương tác");
    expect(r.id).toBeGreaterThan(0);
    const s = db.query("SELECT * FROM submissions WHERE id = ?").get(r.id) as any;
    expect(s.kind).toBe("session-note");
    expect(s.submitter_id).toBe(user.id);
    expect([s.repo, s.branch, s.commit]).toEqual(["his-server", "main", "abc123"]);
    const chunks = db.query("SELECT origin, features_json, text FROM chunks WHERE submission_id = ?").all(r.id) as any[];
    expect(chunks.length).toBe(1);
    expect(chunks[0].origin).toBe("note");
    expect(JSON.parse(chunks[0].features_json)).toEqual(["M02F00720"]);
    expect(readFileSync(join(dataDir, s.payload_path, "note.md"), "utf8")).toBe("Đã sửa M02F00720 cảnh báo tương tác");
    expect(db.query("SELECT rowid FROM chunks_fts WHERE chunks_fts MATCH ?").all("canh bao tuong tac").length).toBe(1);
  });

  test("secret is rejected and nothing is stored", async () => {
    await expectHttp(() => note("token AKIAABCDEFGHIJKLMNOP"), 422, "secret_found");
    expectNothingStored();
  });

  test("unknown project is 404", async () => {
    await expectHttp(() => note("x", "nope"), 404, "project_not_found");
    expectNothingStored();
  });
});
