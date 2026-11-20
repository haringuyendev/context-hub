import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HttpError, type AuthUser } from "../src/auth";
import { putKnowledge } from "../src/knowledge";
import { ingestDocument, ingestSessionNote } from "../src/ingest";
import { atOf, decodeRef, encodeRef } from "../src/ref";
import { enrollRepo } from "../src/repos";
import { deleteSubmission } from "../src/submissions";
import type { Source } from "../src/queries";
import { getSource } from "../src/queries/source";
import { syntheticHub } from "./hub-synthetic";

/** A synthetic hub plus one knowledge item, so a ref has a real submission behind it. */
function hubWithKnowledge() {
  const hub = syntheticHub({ features: 1, endpointsPerFeature: 1 });
  const dataDir = mkdtempSync(join(tmpdir(), "ctxhub-ref-"));
  process.on("exit", () => rmSync(dataDir, { recursive: true, force: true }));
  const dev = hub.db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
  enrollRepo(hub.db, dev, {
    project: "syn", repo: "synthetic", origin: "git@example.com:org/synthetic.git", conventions: "generic",
    default_branch: "main", exclude: [], feature_regex: "",
  });
  putKnowledge(hub.db, dataDir, dev, {
    project: "syn", repo: "synthetic", kind: "decision", title: "Dùng PostgreSQL", body: "Báo cáo đọc từ bản sao.",
    key: "dung-postgres", refs: {},
  });
  const sub = hub.db.query("SELECT id FROM submissions WHERE kind = 'knowledge'").get() as { id: number };
  const source: Source = { submission_id: sub.id, file: "dung-postgres", kind: "knowledge" };
  return { ...hub, dataDir, source, dev };
}

const errorOf = (fn: () => unknown): HttpError => {
  try { fn(); } catch (e) { return e as HttpError; }
  throw new Error("did not throw");
};

describe("ref", () => {
  test("a ref round-trips for code, doc, note, commit and knowledge sources", () => {
    const sources: Source[] = [
      { submission_id: 7, repo: "r", branch: "main", file: "src/Ünï/A b.cs", line: 12, commit: "abcdef0123", kind: "code" },
      { submission_id: 8, file: "docs/spec.md", line: 3, kind: "doc" },
      { submission_id: 9, file: "note.md", kind: "note" },
      { submission_id: 10, file: "abcdef0123456789", kind: "commit" },
      { submission_id: 11, file: "dung-postgres/với.dấu", kind: "knowledge" },
    ];
    for (const s of sources) {
      const ref = encodeRef(s);
      expect(ref).toMatch(/^[cdnmk]\.\d+\.\d+\.[A-Za-z0-9_-]+$/);
      expect(decodeRef(ref)).toEqual({ submission_id: s.submission_id, file: s.file, kind: s.kind, ...(s.line ? { line: s.line } : {}) });
    }
  });

  test("at reads as repo@commit:file:line for code and has a short form for each other kind", () => {
    expect(atOf({ submission_id: 1, repo: "his", file: "A.cs", line: 4, commit: "abcdef0123", kind: "code" })).toBe("his@abcdef0:A.cs:4");
    expect(atOf({ submission_id: 1, file: "spec.md", line: 9, kind: "doc" })).toBe("spec.md#9");
    expect(atOf({ submission_id: 1, repo: "his", file: "n.md", kind: "note" })).toBe("note:his");
    expect(atOf({ submission_id: 1, repo: "his", file: "abcdef0123456", kind: "commit" })).toBe("his@abcdef0");
    expect(atOf({ submission_id: 1, file: "dung-postgres", kind: "knowledge" })).toBe("knowledge:dung-postgres");
  });

  test("hub_get with a ref returns the same text as with the source object", async () => {
    const { call, source } = hubWithKnowledge();
    const bySource = await call("hub_get", { source });
    const byRef = await call("hub_get", { ref: encodeRef(source) });
    expect(byRef.isError).toBe(false);
    expect(byRef.data.text).toBe("# Dùng PostgreSQL\n\nBáo cáo đọc từ bản sao.");
    expect(byRef.data.text).toBe(bySource.data.text);
  });

  test("hub_get still accepts the old source object", async () => {
    const { call, source } = hubWithKnowledge();
    const r = await call("hub_get", { source });
    expect(r.isError).toBe(false);
    expect(r.data.text).toContain("Dùng PostgreSQL");
  });

  test("hub_get with both or neither is refused naming the field", async () => {
    const { call, source } = hubWithKnowledge();
    const both = await call("hub_get", { ref: encodeRef(source), source });
    const neither = await call("hub_get", {});
    for (const r of [both, neither]) {
      expect(r.isError).toBe(true);
      expect(r.text).toContain("ref");
    }
  });

  test("a ref to a deleted submission gives an empty answer with a reason", async () => {
    const { call, db, dataDir, source } = hubWithKnowledge();
    deleteSubmission(db, dataDir, source.submission_id);
    const r = await call("hub_get", { ref: encodeRef(source) });
    expect(r.isError).toBe(false);
    expect(r.data).toEqual({ items: [], reason: "no_match" });
  });

  test("a malformed ref is refused naming the field", async () => {
    for (const bad of ["", "x.1.0.a", "k.1.0", "k.-1.0.YQ", "k.1.x.YQ", "k.1.0.***", "k.1.0.YQ.extra"]) {
      const e = errorOf(() => decodeRef(bad));
      expect(e).toBeInstanceOf(HttpError);
      expect([e.status, e.message]).toEqual([422, "invalid_field:ref"]);
    }
    const { call } = hubWithKnowledge();
    const r = await call("hub_get", { ref: "nonsense" });
    expect(r.isError).toBe(true);
    expect(r.text).toContain("invalid_field:ref");
  });

  test("meta of a ref lookup carries repo, branch and commit", () => {
    const { db, dataDir, source } = hubWithKnowledge();
    const got = getSource(db, dataDir, decodeRef(encodeRef(source))) as { meta: Source };
    const sub = db.query(`SELECT repo, branch, "commit" AS c FROM submissions WHERE id = ?`).get(source.submission_id) as Record<string, string>;
    expect(got.meta).toMatchObject({ repo: "synthetic", branch: sub.branch, commit: sub.c });
    expect(got.meta.repo).toBe(sub.repo);
  });
});

/** A hub with one hit of every kind a search can return, each found by its own word. */
function hubWithEveryKind() {
  const hub = syntheticHub({
    features: 2, endpointsPerFeature: 1,
    index: {
      files: ["Svc/Billing.cs"],
      symbols: [{
        id: "F1.cs#Mau.Chay", kind: "method", name: "Chay", container: "Mau", signature: "void Chay()", attributes: [], loc: { file: "F1.cs", line: 3 },
      }, {
        id: "Svc/Billing.cs#PhieuService.TinhTienVienPhi", kind: "method", name: "TinhTienVienPhi", container: "PhieuService",
        signature: "decimal TinhTienVienPhi()", attributes: [], loc: { file: "Svc/Billing.cs", line: 7 },
      }],
      commits: [{
        hash: "abc1234def5678", date: "2026-10-01T00:00:00Z", author: "An", message: "Sửa kỳ thanh toán quyetoan", features: [], jira: [], files: ["Svc/Billing.cs"],
      }],
    },
  });
  const dev = hub.db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
  enrollRepo(hub.db, dev, {
    project: "syn", repo: "synthetic", origin: "git@example.com:org/synthetic.git", conventions: "generic",
    default_branch: "main", exclude: [], feature_regex: "",
  });
  return { ...hub, dev };
}

describe("hub_search hits", () => {
  test("a search hit carries ref and at and no source object", async () => {
    const { call } = hubWithEveryKind();
    const r = await call("hub_search", { query: "Tính năng" });
    expect(r.isError).toBe(false);
    expect(r.data.length).toBeGreaterThan(0);
    for (const hit of r.data) {
      expect(Object.keys(hit)).not.toContain("source");
      expect(hit.ref).toMatch(/^[cdnmk]\.\d+\.\d+\.[A-Za-z0-9_-]+$/);
      expect(typeof hit.at).toBe("string");
      expect(hit.at.length).toBeGreaterThan(0);
      expect(Object.keys(hit).slice(0, 6)).toEqual(["kind", "title", "snippet", "score", "ref", "at"]);
    }
    expect(r.data[0].at).toBe("synthetic@c1:F1.cs:0");
  });

  test("hub_get with the ref of a hit returns its text, for each kind of hit", async () => {
    const hub = hubWithEveryKind();
    const { call, db, dataDir, dev } = hub;
    await ingestDocument(db, dataDir, { project: "syn", filename: "dac-ta.md", bytes: new TextEncoder().encode("# Đặc tả\n\nQuy trình hoanung ra viện."), user: dev });
    ingestSessionNote(db, dataDir, { project: "syn", repo: "synthetic", branch: "main", commit: "c1", user: dev, text: "Đang làm ghinhotamthoi cho phiếu." });
    putKnowledge(db, dataDir, dev, {
      project: "syn", repo: "synthetic", kind: "decision", title: "Dùng PostgreSQL", body: "Báo cáo quyetdinhpg đọc từ bản sao.", key: "dung-postgres", refs: {},
    });
    const queries: [string, string][] = [
      ["feature", "Tính năng"], ["symbol", "TinhTienVienPhi"], ["commit", "quyetoan"], ["file", "Billing"],
      ["doc", "hoanung"], ["note", "ghinhotamthoi"], ["knowledge", "quyetdinhpg"],
    ];
    const seen: string[] = [];
    for (const [kind, query] of queries) {
      const hits = (await call("hub_search", { query, kinds: [kind] })).data;
      expect(Array.isArray(hits)).toBe(true);
      const hit = hits.find((h: any) => h.kind === kind);
      expect(hit).toBeDefined();
      const got = await call("hub_get", { ref: hit.ref });
      expect(got.isError).toBe(false);
      expect([kind, got.data.reason, hit.at]).toEqual([kind, undefined, hit.at]);
      expect(typeof got.data.text).toBe("string");
      expect(got.data.text.length).toBeGreaterThan(0);
      seen.push(kind);
    }
    expect(seen).toEqual(queries.map(([k]) => k));
  });

  test("twenty hits come in pages of at most 4096 bytes that follow the ranking", async () => {
    const { call, db, dataDir, dev } = hubWithEveryKind();
    for (let i = 0; i < 25; i++) {
      putKnowledge(db, dataDir, dev, {
        project: "syn", repo: "synthetic", kind: "fact", title: `Quy ước số ${i} về trang${"x".repeat(40)}`,
        body: `trangchung ${"nội dung dài ".repeat(40)} ${i}`, key: `quy-uoc-${i}`, refs: {},
      });
    }
    const whole = await call("hub_search", { query: "trangchung", kinds: ["knowledge"], limit: 20 });
    const refs: string[] = [];
    let args: Record<string, unknown> = { query: "trangchung", kinds: ["knowledge"] };
    let pages = 0;
    for (let guard = 0; guard < 30; guard++) {
      const r = await call("hub_search", args);
      expect(r.isError).toBe(false);
      expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
      const items = Array.isArray(r.data) ? r.data : r.data.items;
      refs.push(...items.map((h: any) => h.ref));
      pages++;
      if (Array.isArray(r.data) || !r.data.more) break;
      args = r.data.more.args;
    }
    expect(pages).toBeGreaterThan(1);
    expect(refs.length).toBe(20);
    expect(new Set(refs).size).toBe(20);
    const ranked = (whole.data.items ?? whole.data).map((h: any) => h.ref);
    expect(refs.slice(0, ranked.length)).toEqual(ranked);
  });

  test("a limit above 20 is still capped at 20", async () => {
    const { call, db, dataDir, dev } = hubWithEveryKind();
    for (let i = 0; i < 25; i++) {
      putKnowledge(db, dataDir, dev, {
        project: "syn", repo: "synthetic", kind: "fact", title: `Mục ${i}`, body: `topgioihan ${i}`, key: `muc-${i}`, refs: {},
      });
    }
    const refs: string[] = [];
    let args: Record<string, unknown> = { query: "topgioihan", limit: 500 };
    for (let guard = 0; guard < 30; guard++) {
      const r = await call("hub_search", args);
      const items = Array.isArray(r.data) ? r.data : r.data.items;
      refs.push(...items.map((h: any) => h.ref));
      if (Array.isArray(r.data) || !r.data.more) break;
      args = r.data.more.args;
    }
    expect(refs.length).toBe(20);
  });

  test("a knowledge hit keeps its status", async () => {
    const { call, db, dataDir, dev } = hubWithEveryKind();
    putKnowledge(db, dataDir, dev, {
      project: "syn", repo: "synthetic", kind: "decision", title: "Cũ", body: "trangthaiphu cũ", key: "cu", refs: {},
    });
    putKnowledge(db, dataDir, dev, {
      project: "syn", repo: "synthetic", kind: "decision", title: "Mới", body: "trangthaiphu mới", key: "moi", refs: {}, supersedes: "cu",
    });
    const hits = (await call("hub_search", { query: "trangthaiphu", kinds: ["knowledge"] })).data;
    const byTitle = Object.fromEntries(hits.map((h: any) => [h.title, h]));
    expect(byTitle["Cũ"].status).toBe("superseded");
    expect(byTitle["Mới"].status).toBe("active");
    expect(Object.keys(byTitle["Mới"]).slice(-1)).toEqual(["status"]);
  });
});

describe("hub_get by line range", () => {
  /** A hub with one document whose only chunk reads `body`; the source is that chunk. */
  async function hubWithBody(body: string) {
    const h = hubWithKnowledge();
    await ingestDocument(h.db, h.dataDir, { project: "syn", filename: "dai.md", bytes: new TextEncoder().encode("# Dài\n\nx"), user: h.dev });
    const row = h.db.query("SELECT submission_id AS id FROM chunks WHERE file = 'dai.md' LIMIT 1").get() as { id: number };
    h.db.query("UPDATE chunks SET text = ? WHERE submission_id = ?").run(body, row.id);
    const source: Source = { submission_id: row.id, file: "dai.md", kind: "doc" };
    return { ...h, source, ref: encodeRef(source) };
  }
  const longBody = Array.from({ length: 300 }, (_, i) => `dòng ${i + 1} ${"x".repeat(40)}`).join("\n");
  const size = (data: unknown) => Buffer.byteLength(JSON.stringify(data));

  /** Every page of the item, following `more` until it ends. */
  async function allPages(h: Awaited<ReturnType<typeof hubWithBody>>) {
    const pages: any[] = [];
    let args: Record<string, unknown> = { ref: h.ref };
    for (;;) {
      const r = await h.call("hub_get", args);
      expect(r.isError).toBe(false);
      pages.push(r.data);
      if (!r.data.more) return pages;
      expect(r.data.more.tool).toBe("hub_get");
      args = r.data.more.args;
      expect(pages.length).toBeLessThan(100);
    }
  }

  test("a source that fits is returned whole with no more key", async () => {
    const h = await hubWithBody("một\nhai\nba");
    const r = await h.call("hub_get", { ref: h.ref });
    expect(r.data.text).toBe("một\nhai\nba");
    expect("more" in r.data).toBe(false);
    expect("truncated" in r.data).toBe(false);
  });

  test("a long source comes in line ranges that join back to the original text", async () => {
    const h = await hubWithBody(longBody);
    const pages = await allPages(h);
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) expect(size(p)).toBeLessThanOrEqual(4096);
    expect(pages.map((p) => p.text).join("\n")).toBe(longBody);
    expect(pages.some((p) => p.truncated)).toBe(false);
  });

  test("from_line starts the answer at that line", async () => {
    const h = await hubWithBody(longBody);
    const r = await h.call("hub_get", { ref: h.ref, from_line: 53 });
    expect(r.data.text.startsWith("dòng 53 ")).toBe(true);
    expect(r.data.range.from_line).toBe(53);
  });

  test("range carries the lines shown and the total", async () => {
    const h = await hubWithBody(longBody);
    const first = await h.call("hub_get", { ref: h.ref });
    const total = longBody.split("\n").length;
    expect(first.data.range.from_line).toBe(1);
    expect(first.data.range.total_lines).toBe(total);
    const shown = first.data.text.split("\n").length;
    expect(first.data.range.to_line).toBe(shown);
    const next = await h.call("hub_get", first.data.more.args);
    expect(next.data.range.from_line).toBe(shown + 1);
  });

  test("a from_line past the end gives an empty answer with a reason", async () => {
    const h = await hubWithBody("một\nhai");
    const r = await h.call("hub_get", { ref: h.ref, from_line: 99 });
    expect(r.isError).toBe(false);
    expect(r.data.items).toEqual([]);
    expect(r.data.reason).toBe("from_line_past_end");
  });

  test("one line longer than the cap is cut on a character boundary and marked truncated", async () => {
    const h = await hubWithBody(`ngắn\n${"đ".repeat(5000)}\ncuối`);
    const r = await h.call("hub_get", { ref: h.ref, from_line: 2 });
    expect(r.data.truncated).toBe(true);
    expect(size(r.data)).toBeLessThanOrEqual(4096);
    expect(r.data.text).toMatch(/^đ+$/);
    expect(r.data.more.args.cursor).toBeDefined();
    const after = await h.call("hub_get", r.data.more.args);
    expect(after.data.text).toBe("cuối");
  });

  test("status, superseded_by and versions of a knowledge source stay on the first page", async () => {
    const h = hubWithKnowledge();
    for (let v = 1; v <= 4; v++) {
      putKnowledge(h.db, h.dataDir, h.dev, {
        project: "syn", repo: "synthetic", kind: "decision", title: "Dùng PostgreSQL",
        body: Array.from({ length: 30 }, (_, i) => `bản ${v} dòng ${i} ${"y".repeat(40)}`).join("\n"), key: "dung-postgres", refs: {},
      });
    }
    const first = await h.call("hub_get", { ref: encodeRef(h.source) });
    expect(first.data.status).toBeDefined();
    expect(first.data.versions.length).toBe(5);
    expect(size(first.data)).toBeLessThanOrEqual(4096);
    expect(first.data.more).toBeDefined();
    const next = await h.call("hub_get", first.data.more.args);
    for (const key of ["status", "versions", "superseded_by"]) expect(key in next.data).toBe(false);
  });
});
