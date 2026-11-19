import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { createApp } from "../src/server";

const dirs: string[] = [];
const envDays = process.env.CTXHUB_SESSION_DAYS;
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
  if (envDays === undefined) delete process.env.CTXHUB_SESSION_DAYS;
  else process.env.CTXHUB_SESSION_DAYS = envDays;
});

function hub(dbPath = ":memory:") {
  const dataDir = mkdtempSync(join(tmpdir(), "ctxhub-sess-"));
  dirs.push(dataDir);
  const db = openDb(dbPath);
  db.run("INSERT OR IGNORE INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')");
  const dev = createUser(db, "dev1", "dev").token;
  const ba = createUser(db, "ba1", "ba").token;
  const app = createApp({ db, dataDir });
  const send = (token: string, method: string, path: string, body?: unknown) =>
    app.request(path, {
      method, headers: { authorization: `Bearer ${token}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  return { db, dev, ba, send };
}

const rec = (seq: number, over: Record<string, unknown> = {}) =>
  ({ seq, kind: "user", label: "human", text: `record ${seq}`, at: new Date().toISOString(), ...over });
const batch = (records: unknown[], over: Record<string, unknown> = {}) =>
  ({ agent: "claude-code", session: "sess-1", project: "medviet", repo: "his", branch: "main", head: "abc123", records, ...over });
const dump = (db: ReturnType<typeof hub>["db"]) =>
  JSON.stringify([db.query("SELECT * FROM session_record").all(), db.query("SELECT * FROM session").all(), db.query("SELECT * FROM session_record_fts").all()]);

describe("session records on the hub", () => {
  test("a batch is stored with secrets masked", async () => {
    const h = hub();
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1, { text: "dùng cấu hình sau\npassword = hunter2hunter2\nxong" }),
      rec(2, { kind: "edit", label: "tool", text: undefined, file: "src/a.cs", line: 3, end_line: 9 }),
    ]));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ stored: 2, duplicates: 0 });
    const view = await (await h.send(h.dev, "GET", "/api/session/1")).json() as any;
    expect(view.agent).toBe("claude-code");
    expect(view.records).toHaveLength(2);
    expect(view.records[0].text).toBe("dùng cấu hình sau\n[ctxhub: redacted password_assign]\nxong");
    expect(view.records[1]).toMatchObject({ kind: "edit", file: "src/a.cs", line: 3, end_line: 9 });
  });

  test("a password, an API key and a connection string never reach the database", async () => {
    const h = hub();
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1, { text: "password=S3cretPassw0rd!" }),
      rec(2, { kind: "command", label: "tool", text: "curl -H 'x' https://h?api_key=AbCdEf1234567890", exit_code: 0 }),
      rec(3, { text: "Server=db1;Database=his;User Id=sa;Password=Sup3rSecret;" }),
      rec(4, { kind: "edit", label: "tool", text: undefined, file: "config/token=ZZZZZZZZZZZZ.json" }),
    ]));
    expect(res.status).toBe(200);
    const all = dump(h.db);
    for (const secret of ["S3cretPassw0rd", "AbCdEf1234567890", "Sup3rSecret", "ZZZZZZZZZZZZ"]) expect(all).not.toContain(secret);
  });

  test("sending the same batch twice stores it once", async () => {
    const h = hub();
    const body = batch([rec(1), rec(2), rec(3)]);
    expect(await (await h.send(h.dev, "POST", "/api/session/records", body)).json()).toEqual({ stored: 3, duplicates: 0 });
    expect(await (await h.send(h.dev, "POST", "/api/session/records", body)).json()).toEqual({ stored: 0, duplicates: 3 });
    expect((h.db.query("SELECT COUNT(*) AS n FROM session_record").get() as any).n).toBe(3);
    expect((h.db.query("SELECT COUNT(*) AS n FROM session").get() as any).n).toBe(1);
  });

  test("a ba user cannot post or read session records", async () => {
    const h = hub();
    await h.send(h.dev, "POST", "/api/session/records", batch([rec(1)]));
    expect((await h.send(h.ba, "POST", "/api/session/records", batch([rec(2)]))).status).toBe(403);
    expect((await h.send(h.ba, "GET", "/api/session/1")).status).toBe(403);
    expect((await h.send(h.dev, "GET", "/api/session/1")).status).toBe(200);
    expect((h.db.query("SELECT COUNT(*) AS n FROM session_record").get() as any).n).toBe(1);
  });

  test("records older than 365 days are purged on open and newer ones stay", async () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const day = 86_400_000;
    const h = hub(path);
    await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1, { text: "ancient", at: new Date(Date.now() - 366 * day).toISOString() }),
      rec(2, { text: "recent", at: new Date(Date.now() - 364 * day).toISOString() }),
    ]));
    h.db.close();
    const reopened = openDb(path);
    expect(reopened.query("SELECT text FROM session_record ORDER BY seq").all()).toEqual([{ text: "recent" }]);
    expect(reopened.query("SELECT COUNT(*) AS n FROM session_record_fts").get()).toEqual({ n: 1 });
  });

  test("CTXHUB_SESSION_DAYS changes the window", async () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const day = 86_400_000;
    const h = hub(path);
    await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1, { text: "ten days", at: new Date(Date.now() - 10 * day).toISOString() }),
      rec(2, { text: "two days", at: new Date(Date.now() - 2 * day).toISOString() }),
    ]));
    h.db.close();
    process.env.CTXHUB_SESSION_DAYS = "5";
    const reopened = openDb(path);
    expect(reopened.query("SELECT text FROM session_record ORDER BY seq").all()).toEqual([{ text: "two days" }]);
  });

  test("the server log has counts and sizes, no record text", async () => {
    const h = hub();
    await h.send(h.dev, "POST", "/api/session/records", batch([rec(1, { text: "the quick brown fox" }), rec(2, { text: "jumps over" })]));
    const rows = h.db.query("SELECT tool, args_json, result_count FROM tool_log WHERE tool = 'session_records'").all() as any[];
    expect(rows).toHaveLength(1);
    expect(rows[0].result_count).toBe(2);
    const args = JSON.parse(rows[0].args_json);
    expect(args.records).toBe(2);
    expect(args.bytes).toBeGreaterThan(0);
    expect(JSON.stringify(rows)).not.toContain("quick brown fox");
    expect(JSON.stringify(rows)).not.toContain("jumps over");
  });
});
