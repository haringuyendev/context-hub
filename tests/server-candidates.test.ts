import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createUser, type AuthUser } from "../src/auth";
import { acceptCandidate, detectReversal, listCandidates, rejectCandidate } from "../src/candidates";
import { openDb } from "../src/db";
import { getKnowledge, putKnowledge } from "../src/knowledge";
import { ingestRecords } from "../src/sessions";
import { syntheticHub } from "./hub-synthetic";

let n = 0;
const rec = (over: Record<string, unknown>) => ({ seq: ++n, kind: "user", label: "human", at: new Date().toISOString(), ...over });

function setup() {
  const h = syntheticHub();
  const user = (name: string) => h.db.query("SELECT id, name, role FROM users WHERE name = ?").get(name) as AuthUser;
  createUser(h.db, "ba1", "ba");
  const dev = user("dev1");
  const ba = user("ba1");
  const put = (records: unknown[], session = "s-1") =>
    ingestRecords(h.db, dev, { agent: "claude-code", session, project: "syn", repo: "synthetic", branch: "main", head: "aaa", records } as any);
  const projectId = (h.db.query("SELECT id FROM projects WHERE slug = 'syn'").get() as { id: number }).id;
  return { ...h, dev, ba, put, projectId };
}

describe("reversal candidates", () => {
  test('"đã revert cách cache theo file" becomes a pending candidate with the last command as evidence', () => {
    const h = setup();
    h.put([
      rec({ kind: "edit", label: "tool", file: "src/Cache.cs", line: 1, end_line: 9 }),
      rec({ kind: "command", label: "tool", text: "bun test tests/cache.test.ts", exit_code: 1 }),
      rec({ kind: "conclusion", label: "agent", text: "Tôi đã revert cách cache theo file vì test đỏ." }),
    ]);
    const [c] = listCandidates(h.db, h.projectId, "pending");
    expect(c!.text).toContain("đã revert cách cache theo file");
    expect(c!.evidence.command).toEqual({ text: "bun test tests/cache.test.ts", exit_code: 1 });
    expect(c!.evidence.files).toEqual(["src/Cache.cs"]);
    expect(c!.state).toBe("pending");
  });

  test('"failed" or "lỗi" alone is not a candidate', () => {
    const h = setup();
    h.put([
      rec({ text: "Build failed và có lỗi ở màn hình kê đơn, code bị hỏng" }),
      rec({ kind: "conclusion", label: "agent", text: "The migration is broken; tests failed." }),
    ]);
    expect(listCandidates(h.db, h.projectId)).toEqual([]);
    for (const t of ["lỗi", "hỏng", "failed", "broken"]) expect(detectReversal(t)).toBe(false);
  });

  test("patterns match whole words in both languages, curly apostrophes and the gap pattern", () => {
    for (const t of [
      "đã revert", "Revert lại cách cũ", "rollback", "bỏ cách này", "quay lại cách cũ", "Không dùng cache này nữa",
      "reverted it", "we rolled back", "I gave up on it", "I’ve backed out", "dropped the approach",
    ]) expect(detectReversal(t)).toBe(true);
    for (const t of ["rollbacks happen", "preverted", "không dùng", "không dùng. Xong nữa", "unreverted"]) expect(detectReversal(t)).toBe(false);
  });

  test("only user and conclusion records are examined, and a resent record adds no second candidate", () => {
    const h = setup();
    const batch = [
      rec({ kind: "command", label: "tool", text: "git revert HEAD; echo reverted", exit_code: 0 }),
      rec({ text: "rollback đi" }),
    ];
    h.put(batch);
    h.put(batch);
    expect(listCandidates(h.db, h.projectId)).toHaveLength(1);
  });

  test("accepting a candidate creates a knowledge item linked to its session", () => {
    const h = setup();
    h.put([
      rec({ kind: "edit", label: "tool", file: "src/Cache.cs", line: 1, end_line: 2 }),
      rec({ kind: "conclusion", label: "agent", text: "Đã revert cách cache theo file." }),
    ]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    const key = acceptCandidate(h.db, h.dataDir, h.dev, c.id, "decision", "Không cache theo file");
    const item = getKnowledge(h.db, "syn", undefined, key)!;
    expect(item.status).toBe("active");
    expect(item.refs.files).toEqual(["src/Cache.cs"]);
    const row = h.db.query("SELECT source_session FROM knowledge WHERE key = ?").get(key) as { source_session: number };
    expect(row.source_session).toBe(c.session_id);
    expect(listCandidates(h.db, h.projectId, "accepted")).toHaveLength(1);
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, c.id, "decision", "Lần hai")).toThrow();
  });

  test("rejecting a candidate creates nothing", () => {
    const h = setup();
    h.put([rec({ text: "bỏ cách này đi" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    rejectCandidate(h.db, h.dev, c.id);
    expect(listCandidates(h.db, h.projectId, "rejected")).toHaveLength(1);
    expect((h.db.query("SELECT count(*) AS n FROM knowledge").get() as { n: number }).n).toBe(0);
  });

  test("hub_submit with from_candidate accepts it", async () => {
    const h = setup();
    h.put([rec({ text: "quay lại cách cũ nhé" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    const r = await h.call("hub_submit", {
      kind: "knowledge", project: "syn", from_candidate: c.id,
      knowledge: { kind: "fact", title: "Quay lại cách cũ", body: "Cách mới không chạy được.", status: "rejected", refs: { files: ["src/A.cs"] } },
    });
    expect(r.isError).toBe(false);
    expect(listCandidates(h.db, h.projectId, "accepted")).toHaveLength(1);
    const item = getKnowledge(h.db, "syn", undefined, r.data.key)!;
    expect(item.status).toBe("rejected");
    expect(item.refs.files).toEqual(["src/A.cs"]);
  });

  test('a knowledge item set to rejected shows as "tránh:" in hub_file for its file', async () => {
    const h = setup();
    putKnowledge(h.db, h.dataDir, h.dev, {
      project: "syn", kind: "decision", title: "Cache theo file", body: "Đã thử, bỏ vì chậm.",
      status: "rejected", refs: { files: ["src/A.cs"] },
    });
    putKnowledge(h.db, h.dataDir, h.dev, {
      project: "syn", kind: "fact", title: "Quy ước tên", body: "x", refs: { files: ["src/A.cs"] },
    });
    const file = (await h.call("hub_file", { project: "syn", repo: "synthetic", path: "src/A.cs" })).data;
    const titles = file.knowledge.map((k: { title: string }) => k.title);
    expect(titles).toContain("tránh: Cache theo file");
    expect(titles).toContain("Quy ước tên");
    const state = (await h.call("hub_state", { project: "syn", repo: "synthetic", branch: "main" })).data;
    expect(JSON.stringify(state.knowledge ?? [])).not.toContain("Cache theo file");
  });

  test("a ba user cannot accept or reject", async () => {
    const h = setup();
    h.put([rec({ text: "rollback" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    expect(() => acceptCandidate(h.db, h.dataDir, h.ba, c.id, "fact", "x")).toThrow(/không được phép/);
    expect(() => rejectCandidate(h.db, h.ba, c.id)).toThrow(/không được phép/);
    expect(listCandidates(h.db, h.projectId, "pending")).toHaveLength(1);
  });

  test("a hub database from before rejected and source_session opens and keeps its items", () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-cand-"));
    try {
      const path = join(dir, "hub.sqlite");
      const db = openDb(path);
      db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')");
      const { token: _t } = createUser(db, "dev1", "dev");
      const dev = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
      putKnowledge(db, dir, dev, { project: "p", kind: "fact", title: "Cũ", body: "còn nguyên" });
      // Put the table back into its old shape.
      db.run("PRAGMA foreign_keys=OFF");
      db.run(`CREATE TABLE knowledge_old (
        submission_id INTEGER PRIMARY KEY REFERENCES submissions(id), project_id INTEGER NOT NULL REFERENCES projects(id),
        repo TEXT NOT NULL, key TEXT NOT NULL, version INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('decision','convention','fact','guide')), title TEXT NOT NULL, body TEXT NOT NULL,
        status TEXT NOT NULL CHECK (status IN ('active','superseded','retired')), superseded_by TEXT, agent TEXT, refs_json TEXT NOT NULL,
        UNIQUE (project_id, repo, key, version))`);
      db.run(`INSERT INTO knowledge_old SELECT submission_id, project_id, repo, key, version, kind, title, body, status, superseded_by, agent, refs_json FROM knowledge`);
      db.run("DROP TABLE knowledge");
      db.run("ALTER TABLE knowledge_old RENAME TO knowledge");
      db.close();

      const again = openDb(path);
      expect(getKnowledge(again, "p", undefined, "cu")!.body).toBe("còn nguyên");
      putKnowledge(again, dir, dev, { project: "p", kind: "fact", title: "Mới", body: "b", status: "rejected" });
      expect(getKnowledge(again, "p", undefined, "moi")!.status).toBe("rejected");
      again.close();
      openDb(path).close(); // a second open changes nothing
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
