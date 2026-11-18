import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { HttpError, type AuthUser } from "../src/auth";
import { putKnowledge } from "../src/knowledge";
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
