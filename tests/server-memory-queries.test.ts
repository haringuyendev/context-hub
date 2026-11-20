import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import type { IndexJson } from "../engine/types";
import { createUser, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex, SERVER_VERSION } from "../src/ingest";
import { putKnowledge } from "../src/knowledge";
import { enrollRepo } from "../src/repos";
import { ingestWorkNote, type NoteRefs, type NoteSections, type WorkNoteInput } from "../src/notes";
import {
  fileHistory, getSource, getSymbol, recall, repoState,
  type Empty, type FileView, type RepoStateView,
} from "../src/queries";

let db: Database;
let dataDir: string;
let dev: AuthUser;

const refs = (over: Partial<NoteRefs> = {}): NoteRefs => ({ files: [], symbols: [], features: [], tickets: [], ...over });
const sections = (doing: string): NoteSections => ({
  doing, done: "-", decisions: "-", abandoned: "-", pointers: "-", next: "-",
});
const commit = (hash: string, files: string[]) => ({
  hash, date: "2026-11-01T00:00:00Z", author: "Tester", message: `change ${hash}`, features: [], jira: [], files,
});
/** Newest first, like `git log`: c3, c2, c1. */
function codeIndex(repo: string): IndexJson {
  return {
    engine_version: SERVER_VERSION, repo, branch: "main", commit: "c3", ancestors: ["c2", "c1"],
    indexed_at: "2026-11-02T00:00:00Z", conventions: "his-server", files: ["a.cs", "b.ts", "src/cart/total.ts", "src/x/index.ts", "src/y/index.ts"],
    features: [{ code: "M02F00720", module: "M02", name: "Kê đơn", files: ["a.cs"] }],
    endpoints: [], handlers: [], services: [], entities: [], migrations: [], reports: [], tests: [],
    symbols: [{
      id: "a.cs#Svc.Run", kind: "method", name: "Run", container: "Svc", signature: "void Run()", attributes: [],
      feature: "M02F00720", loc: { file: "a.cs", line: 3 },
    }],
    calls: [],
    commits: [commit("c3", ["a.cs"]), commit("c2", ["a.cs", "b.ts"]), commit("c1", ["a.cs"])],
    docs: [], warnings: [],
  } as unknown as IndexJson;
}
const gz = (index: IndexJson) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
const indexRepo = (repo: string) =>
  ingestCodeIndex(db, dataDir, { user: dev, project: "p", indexGz: gz(codeIndex(repo)), summary: "s" });

const note = (over: Partial<WorkNoteInput> = {}): number =>
  ingestWorkNote(db, dataDir, dev, {
    project: "p", repo: "r1", branch: "main", commit: "c3", session_id: "s", auto: false, dirty: false,
    refs: refs(), sections: sections("việc đang làm"), ...over,
  }).id;
const autoNote = (over: Partial<WorkNoteInput> = {}): number => note({ auto: true, sections: undefined, ...over });

const isEmpty = (r: unknown): r is Empty => !!r && typeof r === "object" && Array.isArray((r as Empty).items) && "reason" in r;
const state = (repo = "r1", branch = "main"): RepoStateView => {
  const r = repoState(db, "p", repo, branch);
  if (isEmpty(r)) throw new Error(`expected a state, got ${r.reason}`);
  return r;
};

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')");
  createUser(db, "hai", "dev");
  dev = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "ctxhub-mq-"));
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

describe("repoState", () => {
  test("state keeps the newest prose note per session, three at most, same branch first", () => {
    indexRepo("r1");
    note({ session_id: "s1", branch: "main" });
    note({ session_id: "s2", branch: "main" });
    note({ session_id: "s3", branch: "main" });
    const newestS3 = note({ session_id: "s3", branch: "main", sections: sections("bản mới của s3") });
    note({ session_id: "s4", branch: "other" });
    note({ session_id: "s5", branch: "other" });
    const { notes } = state();
    expect(notes).toHaveLength(3);
    expect(notes.every((n) => n.branch === "main")).toBe(true);
    expect(notes.map((n) => n.session_id)).toEqual(["s3", "s2", "s1"]);
    expect(notes[0].id).toBe(newestS3);
    expect(notes[0].sections?.doing).toBe("bản mới của s3");
  });

  test("later auto note becomes later_files", () => {
    indexRepo("r1");
    note({ session_id: "s", refs: refs({ files: ["a.cs"] }) });
    autoNote({ session_id: "s", refs: refs({ files: ["a.cs", "b.ts"] }) });
    const { notes, unwritten } = state();
    expect(notes).toHaveLength(1);
    expect(notes[0].later_files).toEqual(["b.ts"]);
    expect(unwritten).toEqual([]);
  });

  test("auto notes older than the prose note do not count as later", () => {
    indexRepo("r1");
    autoNote({ session_id: "s", refs: refs({ files: ["old.ts"] }) });
    note({ session_id: "s" });
    expect(state().notes[0].later_files).toEqual([]);
  });

  test("session with only an auto note is listed as unwritten", () => {
    indexRepo("r1");
    autoNote({ session_id: "u1", refs: refs({ files: ["a.cs"] }) });
    const newest = autoNote({ session_id: "u1", refs: refs({ files: ["b.ts", "a.cs"] }) });
    const { notes, unwritten } = state();
    expect(notes).toEqual([]);
    expect(unwritten).toHaveLength(1);
    expect(unwritten[0].session_id).toBe("u1");
    expect([...unwritten[0].files].sort()).toEqual(["a.cs", "b.ts"]);
    expect(unwritten[0].source).toMatchObject({ submission_id: newest, kind: "note", file: "note.md", line: 1 });
  });

  test("unwritten sessions: newest first, five at most", () => {
    for (let i = 1; i <= 7; i++) autoNote({ session_id: `u${i}` });
    expect(state().unwritten.map((u) => u.session_id)).toEqual(["u7", "u6", "u5", "u4", "u3"]);
  });

  test("two checkouts on different branches in one session keep a note each; the other's auto note stays unwritten", () => {
    indexRepo("r1");
    const onMain = note({ session_id: "S", branch: "main", sections: sections("việc trên main") });
    const onB = note({ session_id: "S", branch: "feat-b", sections: sections("việc trên feat-b") });
    const forB = state("r1", "feat-b").notes;
    expect(forB.map((n) => n.id)).toEqual([onB, onMain]); // asked branch first
    expect(forB[0].sections?.doing).toBe("việc trên feat-b");
    expect(state("r1", "main").notes.map((n) => n.id)).toEqual([onMain, onB]);

    autoNote({ session_id: "T", branch: "main", refs: refs({ files: ["a.cs"] }) });
    autoNote({ session_id: "T", branch: "feat-b", refs: refs({ files: ["b.ts"] }) });
    note({ session_id: "T", branch: "main", sections: sections("chỉ main ghi") });
    const { unwritten, notes } = state("r1", "feat-b");
    expect(unwritten.map((u) => [u.session_id, u.files])).toEqual([["T", ["b.ts"]]]);
    expect(notes.find((n) => n.session_id === "T")?.later_files).toEqual([]); // feat-b's files are not main's later files
  });

  test("notes are shared across checkouts and branches", () => {
    indexRepo("r1");
    const id = note({ branch: "fix/PROJ-2646", session_id: "other" });
    expect(state("r1", "main").notes.map((n) => n.id)).toEqual([id]);
  });

  test("index is null when the repo has no code index, set when it has", () => {
    note({});
    expect(state().index).toBeNull();
    indexRepo("r1");
    const { index } = state();
    expect(index?.commit).toBe("c3");
    expect(typeof index?.submitted_at).toBe("string");
  });

  test("an index on another branch is used when the asked one has none", () => {
    indexRepo("r1");
    expect(state("r1", "feature/x").index?.commit).toBe("c3");
  });

  test("stale counts indexed commits touching the note files", () => {
    indexRepo("r1");
    note({ session_id: "a", commit: "c1", refs: refs({ files: ["a.cs"] }) });
    note({ session_id: "b", commit: "c1", refs: refs({ files: ["unrelated.ts"] }) });
    note({ session_id: "c", commit: "zzz", refs: refs({ files: ["a.cs"] }) });
    const bySession = Object.fromEntries(state().notes.map((n) => [n.session_id, n.stale]));
    expect(bySession.a).toEqual({ commits: 2, index_commit: "c3" });
    expect(bySession.b).toEqual({ commits: 0, index_commit: "c3" });
    expect(bySession.c).toEqual({ unknown: true });
  });

  test("a note without files at an indexed commit is not stale", () => {
    indexRepo("r1");
    note({ commit: "c3", refs: refs() });
    expect(state().notes[0].stale).toEqual({ commits: 0, index_commit: "c3" });
  });

  test("stale is unknown without an index", () => {
    note({ refs: refs({ files: ["a.cs"] }) });
    expect(state().notes[0].stale).toEqual({ unknown: true });
  });

  test("the note source can be read back with getSource", () => {
    const id = note({ session_id: "s", sections: sections("đọc lại được") });
    const view = state().notes[0];
    expect(view.source).toMatchObject({ submission_id: id, kind: "note", file: "note.md", line: 1, repo: "r1" });
    const text = getSource(db, dataDir, view.source);
    if (isEmpty(text)) throw new Error("source not found");
    expect(text.text).toContain("đọc lại được");
  });

  test("state of an unknown repo is Empty with reason repo_not_found", () => {
    indexRepo("r1");
    const r = repoState(db, "p", "nope", "main");
    expect(isEmpty(r) && r.reason).toBe("repo_not_found");
    expect((r as Empty).items).toEqual([]);
  });

  test("unknown project is Empty with reason project_not_found; an enrolled repo without data is known", () => {
    const r = repoState(db, "zzz", "r1", "main");
    expect(isEmpty(r) && r.reason).toBe("project_not_found");
    db.run(
      `INSERT INTO repos(project_id, name, origin, conventions, default_branch, feature_regex)
       VALUES (1, 'fresh', 'example.com/fresh', 'generic', 'main', 'x')`,
    );
    expect(state("fresh")).toMatchObject({ index: null, notes: [], unwritten: [] });
  });
});

describe("fileHistory", () => {
  test("fileHistory returns notes, commits, feature and symbols of a file", () => {
    indexRepo("r1");
    const id = note({ refs: refs({ files: ["a.cs"] }) });
    note({ session_id: "z", refs: refs({ files: ["b.ts"] }) });
    const r = fileHistory(db, "p", "r1", "a.cs");
    if (isEmpty(r)) throw new Error("expected a view");
    const view: FileView = r;
    expect(view.path).toBe("a.cs");
    expect(view.notes.map((n) => n.id)).toEqual([id]);
    expect(view.commits.map((c) => c.hash)).toEqual(["c3", "c2", "c1"]);
    expect(view.commits[0].source).toMatchObject({ kind: "commit", file: "c3", repo: "r1" });
    expect(view.features).toEqual(["M02F00720"]);
    expect(view.symbols).toEqual([{ name: "Run", kind: "method", line: 3 }]);
  });

  test("a file nobody mentions is Empty with reason no_match", () => {
    indexRepo("r1");
    const r = fileHistory(db, "p", "r1", "nothing.cs");
    expect(isEmpty(r) && r.reason).toBe("no_match");
  });

  test("unknown repo and unknown project", () => {
    indexRepo("r1");
    expect((fileHistory(db, "p", "nope", "a.cs") as Empty).reason).toBe("repo_not_found");
    expect((fileHistory(db, "zzz", "r1", "a.cs") as Empty).reason).toBe("project_not_found");
  });
});

describe("recall", () => {
  const ask = (prompt: string, over: { repo?: string; exclude?: string[] } = {}) =>
    recall(db, { project: "p", repo: over.repo ?? "r1", prompt, exclude: over.exclude ?? [] });

  test("a feature code in the prompt finds notes about it, then the feature itself", () => {
    indexRepo("r1");
    const id = note({ refs: refs({ features: ["M02F00720"] }) });
    const items = ask("sửa M02F00720 giúp anh");
    expect(items.map((i) => i.kind)).toEqual(["note", "feature"]);
    expect(items[0].note?.id).toBe(id);
    expect(items[0].key).toBe(`note:${id}:note.md:1`);
    expect(items[1].source.kind).toBe("code");
  });

  test("a ticket key finds the notes that name it", () => {
    const id = note({ refs: refs({ tickets: ["PROJ-2646"] }) });
    expect(ask("làm tiếp PROJ-2646 nhé").map((i) => i.note?.id)).toEqual([id]);
  });

  test("a greeting finds nothing", () => {
    indexRepo("r1");
    note({ refs: refs({ features: ["M02F00720"] }) });
    expect(ask("chào em")).toEqual([]);
  });

  test("a file name in the prompt finds the file and the notes about it", () => {
    indexRepo("r1");
    const id = note({ refs: refs({ files: ["src/cart/total.ts"] }) });
    const items = ask("sao total.ts tính sai");
    expect(items.map((i) => i.kind)).toEqual(["note", "file"]);
    expect(items[0].note?.id).toBe(id);
    expect(items[1].source.file).toBe("src/cart/total.ts");
    expect(ask("xem src/cart/total.ts đi").some((i) => i.kind === "file")).toBe(true);
  });

  test("a bare file name shared by two files of a repo is not a clear match", () => {
    indexRepo("r1");
    expect(ask("mở index.ts giúp")).toEqual([]);
    expect(ask("mở src/x/index.ts giúp").map((i) => i.source.file)).toEqual(["src/x/index.ts"]);
  });

  test("a symbol name finds notes that reference it and the symbol", () => {
    indexRepo("r1");
    const id = note({ refs: refs({ symbols: ["Svc.Run"] }) });
    const items = ask("hàm Run bị lỗi gì vậy");
    expect(items.map((i) => i.kind)).toEqual(["note", "symbol"]);
    expect(items[0].note?.id).toBe(id);
    expect(items[1].title).toBe("Svc.Run");
  });

  test("symbol names are case-sensitive", () => {
    indexRepo("r1");
    expect(ask("please run it")).toEqual([]);
  });

  test("two meaningful words in one note match it", () => {
    note({ sections: sections("Tính voucher cho giỏ hàng khi thanh toán") });
    const items = ask("tính voucher cho giỏ hàng");
    expect(items).toHaveLength(1);
    expect(items[0].kind).toBe("note");
    expect(items[0].note?.session_id).toBe("s");
  });

  test("a single shared word is not enough", () => {
    note({ sections: sections("Tính voucher cho giỏ hàng") });
    expect(ask("voucher xyzabc")).toEqual([]);
  });

  test("an unknown ticket does not suppress the word rule", () => {
    const id = note({ sections: sections("Tính tổng hoá đơn bị lệch") });
    expect(ask("PROJ-9999 lỗi tính tổng hoá đơn").map((i) => i.note?.id)).toEqual([id]);
  });

  test("an unknown ticket with fewer than two matching words finds nothing", () => {
    note({ sections: sections("Tính tổng hoá đơn bị lệch") });
    expect(ask("PROJ-9999 lỗi tổng quát")).toEqual([]);
  });

  test("an unknown feature code does not suppress the word rule", () => {
    const id = note({ sections: sections("Tính tổng hoá đơn bị lệch") });
    expect(ask("M99F99999 tính tổng hoá đơn").map((i) => i.note?.id)).toEqual([id]);
  });

  test("words typed without diacritics find text with đ", () => {
    const id = note({ sections: sections("đăng nhập hoá đơn") });
    expect(ask("dang nhap hoa don").map((i) => i.note?.id)).toEqual([id]);
  });

  test("words typed with đ find text without diacritics", () => {
    const id = note({ sections: sections("dang nhap hoa don") });
    expect(ask("đăng nhập hoá đơn").map((i) => i.note?.id)).toEqual([id]);
  });

  test("every word of the match may need the đ swap", () => {
    const id = note({ sections: sections("đơn đăng đồng") });
    expect(ask("don dang dong").map((i) => i.note?.id)).toEqual([id]);
    const id2 = note({ session_id: "t", sections: sections("dieu duong") });
    expect(ask("điều dưỡng").map((i) => i.note?.id)).toEqual([id2]);
  });

  test("stop words do not make a match", () => {
    note({ sections: sections("giúp anh sửa the and with") });
    expect(ask("giúp anh sửa the and with")).toEqual([]);
  });

  test("exclude lists keys that are not returned again", () => {
    note({ refs: refs({ features: ["M02F00720"] }) });
    const first = ask("M02F00720");
    expect(first).toHaveLength(1);
    expect(ask("M02F00720", { exclude: [first[0].key] })).toEqual([]);
  });

  test("never more than three items", () => {
    for (let i = 0; i < 6; i++) note({ session_id: `s${i}`, refs: refs({ features: ["M02F00720"] }) });
    expect(ask("M02F00720")).toHaveLength(3);
  });

  test("items of the same repo come first, then newest first", () => {
    const other = note({ repo: "r2", session_id: "x", refs: refs({ features: ["M02F00720"] }) });
    const mine = note({ repo: "r1", session_id: "y", refs: refs({ features: ["M02F00720"] }) });
    const newerOther = note({ repo: "r2", session_id: "z", refs: refs({ features: ["M02F00720"] }) });
    expect(ask("M02F00720", { repo: "r1" }).map((i) => i.note?.id)).toEqual([mine, newerOther, other]);
    expect(ask("M02F00720", { repo: "r2" }).map((i) => i.note?.id)).toEqual([newerOther, other, mine]);
  });

  test("odd and huge prompts do not throw", () => {
    indexRepo("r1");
    note({ refs: refs({ features: ["M02F00720"] }) });
    expect(ask('"a*b:(c')).toEqual([]);
    expect(ask("NEAR( OR AND \"' -- ; DROP TABLE x")).toEqual([]);
    expect(ask("x".repeat(20000))).toEqual([]);
    expect(ask("tên đúng đắn đầy đủ ".repeat(500))).toEqual([]);
  });

  test("only the first 2000 characters are examined", () => {
    note({ refs: refs({ features: ["M02F00720"] }) });
    expect(ask(`${"x ".repeat(1500)}M02F00720`)).toEqual([]);
    expect(ask(`M02F00720 ${"x ".repeat(1500)}`)).toHaveLength(1);
  });

  test("an unknown project gives nothing", () => {
    expect(recall(db, { project: "zzz", repo: "r1", prompt: "M02F00720", exclude: [] })).toEqual([]);
  });
});

describe("getSymbol notes", () => {
  test("getSymbol returns notes that reference the symbol", () => {
    indexRepo("r1");
    const byQualified = note({ session_id: "a", refs: refs({ symbols: ["Svc.Run"] }) });
    const byName = note({ session_id: "b", refs: refs({ symbols: ["Run"] }) });
    note({ session_id: "c", refs: refs({ symbols: ["Svc.Other"] }) });
    const r = getSymbol(db, "p", "Run");
    if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
    expect(r.notes.map((n) => n.id).sort()).toEqual([byQualified, byName].sort());
    expect(r.notes[0].source.kind).toBe("note");
  });

  test("a symbol nobody mentions has an empty notes list", () => {
    indexRepo("r1");
    const r = getSymbol(db, "p", "Run");
    if (isEmpty(r) || "candidates" in r) throw new Error("expected one symbol");
    expect(r.notes).toEqual([]);
  });
});

describe("knowledge staleness", () => {
  const enroll = (repo: string) =>
    enrollRepo(db, dev, {
      project: "p", repo, origin: `git@example.com:org/${repo}.git`, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "",
    });
  const age = (key: string, at: string) =>
    db.query("UPDATE submissions SET created_at = ? WHERE id IN (SELECT submission_id FROM knowledge WHERE key = ?)").run(at, key);
  const item = (key: string, files: string[], repo = "r1") =>
    putKnowledge(db, dataDir, dev, { project: "p", repo, key, kind: "fact", title: `Mục ${key}`, body: `nội dung ${key}`, refs: { files } });
  const fileItems = (path: string, repo = "r1") => (fileHistory(db, "p", repo, path) as FileView).knowledge!;

  test("an item with file refs reports the commits that touched those files since it was written", () => {
    enroll("r1");
    enroll("r2");
    indexRepo("r1"); // commits c3 (a.cs), c2 (a.cs, b.ts), c1 (a.cs), all dated 2026-11-01
    item("old-a", ["a.cs"]);
    item("old-b", ["b.ts", "src/none.cs"]);
    item("fresh", ["a.cs"]);
    putKnowledge(db, dataDir, dev, { project: "p", repo: "r1", key: "no-refs", kind: "convention", title: "Quy ước đặt tên bảng", body: "Tên bảng viết thường." });
    age("old-a", "2026-10-01T00:00:00.000Z");
    age("old-b", "2026-10-01T00:00:00.000Z");
    age("fresh", "2026-11-15T00:00:00.000Z");
    const byKey = (path: string) => Object.fromEntries(fileItems(path).map((i) => [i.key, i.stale]));
    expect(byKey("a.cs")).toEqual({
      "old-a": { commits: 3, index_commit: "c3" },
      fresh: { commits: 0, index_commit: "c3" },
    });
    expect(byKey("b.ts")).toEqual({ "old-b": { commits: 1, index_commit: "c3" } });
    const asked = recall(db, { project: "p", repo: "r1", prompt: "đặt tên bảng viết thường", exclude: [] });
    expect(asked.map((i) => i.title)).toEqual(["Quy ước đặt tên bảng"]);
    expect("stale" in asked[0]).toBe(false);

    item("elsewhere", ["a.cs"], "r2"); // repo without an index
    expect(asked[0].stale).toBeUndefined();
    expect(fileItems("a.cs", "r2").map((i) => i.stale)).toEqual([{ unknown: true }]);
  });

  test("staleness is computed only for the items that are returned", () => {
    enroll("r1");
    indexRepo("r1");
    for (let i = 0; i < 40; i++) {
      putKnowledge(db, dataDir, dev, {
        project: "p", repo: "r1", key: `m${i}`, kind: "fact", title: `Mục số ${i}`, body: "nội dung", refs: { files: ["a.cs"], features: ["M02F00720"] },
      });
    }
    let scans = 0;
    const query = db.query.bind(db);
    (db as any).query = (sql: string) => {
      if (sql.includes("julianday")) scans++;
      return query(sql);
    };
    const items = recall(db, { project: "p", repo: "r1", prompt: "M02F00720", exclude: [] });
    expect(items).toHaveLength(3);
    expect(items.every((i) => i.kind === "knowledge" && i.stale !== undefined)).toBe(true);
    expect(scans).toBe(3);
    scans = 0;
    const file = fileItems("a.cs");
    expect(file).toHaveLength(5);
    expect(scans).toBe(5);
  });
});
