import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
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
    const key = acceptCandidate(h.db, h.dataDir, h.dev, "syn", c.id, "decision", "Không cache theo file");
    const item = getKnowledge(h.db, "syn", undefined, key)!;
    expect(item.status).toBe("active");
    expect(item.refs.files).toEqual(["src/Cache.cs"]);
    const row = h.db.query("SELECT source_session FROM knowledge WHERE key = ?").get(key) as { source_session: number };
    expect(row.source_session).toBe(c.session_id);
    expect(listCandidates(h.db, h.projectId, "accepted")).toHaveLength(1);
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, "syn", c.id, "decision", "Lần hai")).toThrow();
  });

  test("rejecting a candidate creates nothing", () => {
    const h = setup();
    h.put([rec({ text: "bỏ cách này đi" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    rejectCandidate(h.db, h.dev, "syn", c.id);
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
    expect(() => acceptCandidate(h.db, h.dataDir, h.ba, "syn", c.id, "fact", "x")).toThrow(/không được phép/);
    expect(() => rejectCandidate(h.db, h.ba, "syn", c.id)).toThrow(/không được phép/);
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

  test("accept or reject on a candidate that is not pending is a 409", () => {
    const h = setup();
    h.put([rec({ text: "rollback" }), rec({ text: "bỏ cách này" })]);
    const [a, b] = listCandidates(h.db, h.projectId);
    rejectCandidate(h.db, h.dev, "syn", a!.id);
    expect(() => rejectCandidate(h.db, h.dev, "syn", a!.id)).toThrow(expect.objectContaining({ status: 409 }));
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, "syn", a!.id, "fact", "x")).toThrow(expect.objectContaining({ status: 409 }));
    acceptCandidate(h.db, h.dataDir, h.dev, "syn", b!.id, "fact", "Hai");
    expect(() => rejectCandidate(h.db, h.dev, "syn", b!.id)).toThrow(expect.objectContaining({ status: 409 }));
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, "syn", b!.id, "fact", "Ba")).toThrow(expect.objectContaining({ status: 409 }));
  });

  test("a candidate of another project cannot be accepted or rejected through this project, by function or hub_submit", async () => {
    const h = setup();
    h.db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'O', 'main')");
    h.put([rec({ text: "rollback" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, "other", c.id, "fact", "x")).toThrow(expect.objectContaining({ status: 404 }));
    expect(() => rejectCandidate(h.db, h.dev, "other", c.id)).toThrow(expect.objectContaining({ status: 404 }));
    const r = await h.call("hub_submit", { kind: "knowledge", project: "other", from_candidate: c.id, knowledge: { kind: "fact", title: "x", body: "y" } });
    expect(r.isError).toBe(true);
    expect(listCandidates(h.db, h.projectId, "pending")).toHaveLength(1);
    expect((h.db.query("SELECT count(*) AS n FROM knowledge").get() as { n: number }).n).toBe(0);
  });

  test("a refused knowledge write leaves the candidate pending", () => {
    const h = setup();
    h.put([rec({ text: "rollback" })]);
    const c = listCandidates(h.db, h.projectId)[0]!;
    expect(() => acceptCandidate(h.db, h.dataDir, h.dev, "syn", c.id, "fact", "x".repeat(300))).toThrow(expect.objectContaining({ status: 422 }));
    expect(listCandidates(h.db, h.projectId, "pending")).toHaveLength(1);
    expect(acceptCandidate(h.db, h.dataDir, h.dev, "syn", c.id, "fact", "Ngắn")).toBe("ngan");
  });
});

describe("admin candidate CLI", () => {
  function cliHub() {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-cand-cli-"));
    const db = openDb(join(dir, "hub.sqlite"));
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('syn', 'S', 'main')");
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'O', 'main')");
    createUser(db, "dev1", "dev");
    createUser(db, "admin1", "admin");
    createUser(db, "admin2", "admin");
    createUser(db, "ba1", "ba");
    const dev = db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
    ingestRecords(db, dev, {
      agent: "claude-code", session: "s", project: "syn", repo: "synthetic", branch: "main", head: "a",
      records: [rec({ text: "đã revert cách cache" }), rec({ text: "rollback nữa" })],
    } as any);
    db.close();
    const cli = (...args: string[]) => {
      const p = Bun.spawnSync(["bun", join(import.meta.dir, "..", "src", "admin.ts"), ...args], { env: { ...process.env, CTXHUB_DATA: dir }, cwd: dir });
      return { code: p.exitCode, out: p.stdout.toString(), err: p.stderr.toString() };
    };
    return { dir, cli };
  }

  test("list, accept and reject work and name the reviewer", () => {
    const { dir, cli } = cliHub();
    try {
      const list = cli("candidate", "list", "syn", "--state", "pending");
      expect(list.code).toBe(0);
      expect(list.out).toContain("đã revert cách cache");
      const ok = cli("candidate", "accept", "1", "--project", "syn", "--as", "admin2", "--kind", "decision", "--title", "Không cache theo file");
      expect(ok.err).toBe("");
      expect(ok.code).toBe(0);
      expect(ok.out).toContain("admin2");
      const no = cli("candidate", "reject", "2", "--project", "syn", "--as", "dev1");
      expect(no.code).toBe(0);
      const db = openDb(join(dir, "hub.sqlite"));
      const row = db.query("SELECT k.agent, k.source_session, s.submitter_id, u.name FROM knowledge k JOIN submissions s ON s.id = k.submission_id JOIN users u ON u.id = s.submitter_id").get() as any;
      expect(row.agent).toBe("admin-cli");
      expect(row.name).toBe("admin2");
      expect(row.source_session).toBe(1);
      expect(listCandidates(db, 1, "pending")).toHaveLength(0);
      db.close();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("--as and --project are required, ba and unknown users are refused, a candidate of another project is refused", () => {
    const { dir, cli } = cliHub();
    try {
      expect(cli("candidate", "reject", "1", "--project", "syn").code).toBe(1);
      expect(cli("candidate", "reject", "1", "--as", "admin1").code).toBe(1);
      expect(cli("candidate", "reject", "1", "--project", "syn", "--as", "ba1").code).toBe(1);
      expect(cli("candidate", "reject", "1", "--project", "syn", "--as", "nobody").code).toBe(1);
      expect(cli("candidate", "accept", "1", "--project", "syn", "--as", "admin1", "--kind", "fact").code).toBe(1);
      const cross = cli("candidate", "reject", "1", "--project", "other", "--as", "admin1");
      expect(cross.code).toBe(1);
      expect(cross.err).toContain("candidate_not_found");
      expect(cli("candidate", "list", "syn", "--state", "pending").out).toContain("đã revert");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("knowledge migration is whitespace tolerant", () => {
  test("a CHECK written with other spacing still migrates, and an unrecognisable one fails loudly", () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-mig-"));
    try {
      const path = join(dir, "hub.sqlite");
      const db = openDb(path);
      db.run("PRAGMA foreign_keys=OFF");
      const cols = "submission_id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, repo TEXT NOT NULL, key TEXT NOT NULL, version INTEGER NOT NULL, kind TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL";
      const rest = "superseded_by TEXT, agent TEXT, refs_json TEXT NOT NULL, UNIQUE (project_id, repo, key, version))";
      const remake = (check: string) => {
        db.run("DROP TABLE knowledge");
        db.run(`CREATE TABLE knowledge (${cols}, status TEXT NOT NULL CHECK (${check}), ${rest}`);
      };
      remake("status IN ( 'active' , 'superseded' ,\n  'retired' )");
      db.close();
      const ok = openDb(path);
      expect((ok.query("SELECT sql FROM sqlite_master WHERE name = 'knowledge'").get() as { sql: string }).sql).toContain("'rejected'");
      ok.close();
      const bad = openDb(path);
      bad.run("PRAGMA foreign_keys=OFF");
      bad.run("DROP TABLE knowledge");
      bad.run(`CREATE TABLE knowledge (${cols}, status TEXT NOT NULL CHECK (status <> 'x'), ${rest}`);
      bad.close();
      expect(() => openDb(path)).toThrow(/rejected/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
