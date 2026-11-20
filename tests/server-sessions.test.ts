import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { authenticate, createUser } from "../src/auth";
import { openDb } from "../src/db";
import { maskSessionText } from "../src/session-mask";
import { ingestRecords } from "../src/sessions";
import { createApp } from "../src/server";

const DAY = 86_400_000;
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
  const devUser = authenticate(db, dev)!;
  return { db, dev, ba, send, devUser };
}

const rec = (seq: number, over: Record<string, unknown> = {}) =>
  ({ seq, kind: "user", label: "human", text: `record ${seq}`, at: new Date().toISOString(), ...over });
const batch = (records: unknown[], over: Record<string, unknown> = {}): any =>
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
    expect(await res.json()).toEqual({ stored: 2, duplicates: 0, rejected: 0 });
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
    expect(await (await h.send(h.dev, "POST", "/api/session/records", body)).json()).toEqual({ stored: 3, duplicates: 0, rejected: 0 });
    expect(await (await h.send(h.dev, "POST", "/api/session/records", body)).json()).toEqual({ stored: 0, duplicates: 3, rejected: 0 });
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

  test("records older than 365 days are purged on open and newer ones stay", () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const h = hub(path);
    const now = Date.now();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "ancient" })]), new Date(now - 366 * DAY));
    ingestRecords(h.db, h.devUser, batch([rec(2, { text: "recent" })]), new Date(now - 364 * DAY));
    h.db.close();
    const reopened = openDb(path);
    expect(reopened.query("SELECT text FROM session_record ORDER BY seq").all()).toEqual([{ text: "recent" }]);
    expect(reopened.query("SELECT COUNT(*) AS n FROM session_record_fts").get()).toEqual({ n: 1 });
  });

  test("CTXHUB_SESSION_DAYS changes the window", () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const h = hub(path);
    const now = Date.now();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "ten days" })]), new Date(now - 10 * DAY));
    ingestRecords(h.db, h.devUser, batch([rec(2, { text: "two days" })]), new Date(now - 2 * DAY));
    h.db.close();
    process.env.CTXHUB_SESSION_DAYS = "5";
    const reopened = openDb(path);
    expect(reopened.query("SELECT text FROM session_record ORDER BY seq").all()).toEqual([{ text: "two days" }]);
  });

  test("a long-running hub purges at most once an hour, from the ingest path", () => {
    const h = hub();
    const t0 = Date.now();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "old" })]), new Date(t0 - 400 * DAY)); // received 400 days before t0
    ingestRecords(h.db, h.devUser, batch([rec(2, { text: "new" })]), new Date(t0));
    expect(h.db.query("SELECT text FROM session_record ORDER BY seq").all()).toEqual([{ text: "new" }]);
    // an old row slipped in now stays until the hour is up...
    h.db.run("INSERT INTO session_record(session_id, seq, epoch, kind, label, text, at, received_at) SELECT id, 99, '', 'user', 'human', 'late old', ?, ? FROM session LIMIT 1", [new Date(t0 - 400 * DAY).toISOString(), new Date(t0 - 400 * DAY).toISOString()]);
    ingestRecords(h.db, h.devUser, batch([rec(3, { text: "ten min" })]), new Date(t0 + 10 * 60_000));
    expect(h.db.query("SELECT COUNT(*) AS n FROM session_record WHERE text = 'late old'").get()).toEqual({ n: 1 });
    // ...and goes with the first ingest after it
    ingestRecords(h.db, h.devUser, batch([rec(4, { text: "two hours" })]), new Date(t0 + 2 * 3600_000));
    expect(h.db.query("SELECT COUNT(*) AS n FROM session_record WHERE text = 'late old'").get()).toEqual({ n: 0 });
  });

  test("a record dated in the future is still purged by the time the hub received it", () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const h = hub(path);
    const future = new Date(Date.now() + 3650 * DAY).toISOString();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "from the future", at: future })]), new Date(Date.now() - 400 * DAY));
    h.db.close();
    expect(openDb(path).query("SELECT COUNT(*) AS n FROM session_record").get()).toEqual({ n: 0 });
  });

  test("a batch with bad records stores the good ones and counts the rest", async () => {
    const h = hub();
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1), rec(2, { kind: "nonsense" }), rec(3, { at: "not a date" }), rec(4, { seq: -1 }), rec(5, { label: 7 }), rec(6),
    ]));
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ stored: 2, duplicates: 0, rejected: 4 });
    expect(h.db.query("SELECT seq FROM session_record ORDER BY seq").all()).toEqual([{ seq: 1 }, { seq: 6 }]);
  });

  test("the same seq under a new journal epoch is a new record", async () => {
    const h = hub();
    await h.send(h.dev, "POST", "/api/session/records", batch([rec(1, { epoch: "aaa", text: "first life" })]));
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([rec(1, { epoch: "bbb", text: "second life" }), rec(1, { epoch: "aaa", text: "first life" })]));
    expect(await res.json()).toEqual({ stored: 1, duplicates: 1, rejected: 0 });
    expect(h.db.query("SELECT text FROM session_record ORDER BY id").all()).toEqual([{ text: "first life" }, { text: "second life" }]);
  });

  test("a git SHA, a UUID, a normal URL, a plain flag and ordinary words stay unmasked, and markers are whole", () => {
    const keep = [
      "commit 9fceb02d0ae598e95dc970b74767f19372d61af8 fixed it", "id 3f2b8c1e-7a4d-4e9b-9c1a-0b6d5e8f7a21", "see https://github.com/org/repo/pull/42?tab=files",
      "the token count is 300", "mkdir -p /tmp/out && mysql -u root his", "password rotation is due",
    ];
    for (const text of keep) expect(maskSessionText(text)).toBe(text);
    const out = maskSessionText("for example password=Hunter2Secret! and postgres://a:Pw12345678@h/db, sk-abcdefghijklmnop1234 Bearer abcdefghijklmnopqrstuvwx");
    const stripped = out.replace(/\[ctxhub: redacted [a-z_]+\]/g, "");
    expect(stripped).not.toContain("redacted");
    expect(stripped).not.toMatch(/[\[\]]/);
    expect(out).toContain("for example [ctxhub: redacted password_assign] and postgres://a:[ctxhub: redacted url_credentials]@h/db");
  });

  test("a 160k-character adversarial text is masked in well under a second", async () => {
    const h = hub();
    const started = performance.now();
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([
      rec(1, { text: "-p".repeat(80_000) }), rec(2, { text: "Server=".repeat(23_000) }), rec(3, { text: "a://".repeat(40_000) }),
    ]));
    expect(performance.now() - started).toBeLessThan(500);
    expect(await res.json()).toMatchObject({ stored: 3, rejected: 0 });
  });

  test("every adversarial family masks a 16,384-character window in under 100 ms", async () => {
    const fill = (s: string) => s.repeat(Math.ceil(16_384 / s.length)).slice(0, 16_384);
    const inputs = [
      fill("Server=a;"), fill("Server=;"), ("Host=".repeat(3000) + ";".repeat(1000)).slice(0, 16_384), fill("Server="),
      "mysql " + fill("-p"), fill("a://"), fill("password="), fill("eyJ"), fill("eyJa."), fill("QUJD+/"),
      fill("-----BEGIN RSA PRIVATE KEY-----"), fill("Data Source=x;Pwd"), fill("password is "), fill("Bearer "),
    ];
    for (const input of inputs) {
      const started = performance.now();
      maskSessionText(input);
      expect(performance.now() - started).toBeLessThan(100);
    }
    const h = hub();
    const started = performance.now();
    const res = await h.send(h.dev, "POST", "/api/session/records", batch(
      inputs.slice(0, 10).map((t, i) => rec(i + 1, { text: t })),
    ));
    expect(performance.now() - started).toBeLessThan(500);
    expect(await res.json()).toMatchObject({ stored: 10, rejected: 0 });
  });

  test("a secret cut at the 16,384 mask window edge leaves no fragment", async () => {
    const h = hub();
    const secret = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYzEXAMPLEKY";
    const head = "sk-" + "A".repeat(8997) + " ";
    const text = head + "b".repeat(16_345 - head.length) + secret + " tail".repeat(100);
    expect(text.indexOf(secret)).toBe(16_345);
    await h.send(h.dev, "POST", "/api/session/records", batch([rec(1, { text })]));
    const stored = (h.db.query("SELECT text FROM session_record").get() as any).text as string;
    for (let i = 0; i + 8 <= secret.length; i++) expect(stored).not.toContain(secret.slice(i, i + 8));
    expect(stored.replace(/\[ctxhub: redacted [a-z_]+\]/g, "")).not.toContain("[ctxhub");
  });

  test("the bounded connection-string rule still masks SQL Server strings", () => {
    const out = maskSessionText("conn Data Source=db;Initial Catalog=his;Pwd=Zq81secret; and Host=h;Port=5432;Password=Ab12cd");
    expect(out).not.toContain("Zq81");
    expect(out).not.toContain("Ab12");
  });

  test("a cut that lands inside a marker leaves no partial marker", async () => {
    const h = hub();
    const marker = "[ctxhub: redacted password_assign]";
    for (const offset of [1, 10, 20, 33]) { // the 8000 cut falls 1, 10, 20, 33 characters into the marker
      const text = "a".repeat(8000 - offset) + " password=Zq81LmN4pQ7rT0vXy tail";
      await h.send(h.dev, "POST", "/api/session/records", batch([rec(offset, { text })], { session: `cut-${offset}` }));
    }
    const rows = h.db.query("SELECT text FROM session_record ORDER BY id").all() as { text: string }[];
    expect(rows).toHaveLength(4);
    for (const { text } of rows) {
      expect(text.length).toBeLessThanOrEqual(8000);
      expect(text.replace(marker, "")).not.toContain("[ctxhub");
      expect(text).not.toContain("Zq81");
    }
  });

  test("a secret across the 8000-character cut is masked before the cut", async () => {
    const h = hub();
    const text = "a".repeat(7990) + " password=Zq81LmN4pQ7rT0vXy tail";
    await h.send(h.dev, "POST", "/api/session/records", batch([rec(1, { text })]));
    const stored = (h.db.query("SELECT text FROM session_record").get() as any).text as string;
    expect(stored).not.toContain("Zq81");
    expect(stored).not.toContain("password=Zq");
  });

  test("free-text secrets never reach the database file, its log, or the search index", async () => {
    const dir = mkdtempSync(join(tmpdir(), "ctxhub-sess-db-"));
    dirs.push(dir);
    const path = join(dir, "hub.sqlite");
    const h = hub(path);
    const secrets = [
      "sk-proj-Zq81LmN4pQ7rT0vXyAbCdEf", "ghp_Zq81LmN4pQ7rT0vXyAbCdEfGh1", "xoxb-1234567890-Zq81LmN4pQ7rT0v",
      "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJxbHp4In0.Zq81LmN4pQ7rT0vXyAb", "S3cretPwUrl77", "Hunter2Secret", "Hunter3Prose",
      "MIIEvQIBADANBgkqhkiG9w0BAQEFAASC", "BodyLineTwoOfTheKey", "Bearer-Value-Zq81LmN4pQ7rT0vXy", "MatKhauVN12345",
      "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEYzz", "Zq81LmN4pQ7rT0vXyAbCdEfGh1Ij2Kl3Mn4Op5Qr", "dGhpcyBpcyBhbiBhenVyZSBrZXkgZm9yIHRlc3Rz+Zq81==",
      "T0123ABCD/B0456EFGH/Zq81LmN4pQ7rT0vXyAb", "S3cretMysql", "S3 cret quoted",
    ];
    const lines = [
      `export KEY=${secrets[0]}`, `git push https://${secrets[1]}@github.com/x/y`, `slack ${secrets[2]}`, `jwt ${secrets[3]}`,
      `postgres://admin:${secrets[4]}@db.local:5432/his`, `for example password=${secrets[5]}!`, `set the DB password to ${secrets[6]}`,
      `-----BEGIN RSA PRIVATE KEY-----\n${secrets[7]}\n${secrets[8]}\n-----END RSA PRIVATE KEY-----\nafter the key`,
      `curl -H "Authorization: Bearer ${secrets[9]}" https://api.example.com/v1`, `mật khẩu là ${secrets[10]}`,
      `aws_secret_access_key = ${secrets[11]}`, `cfg ${secrets[12]} end`, `DefaultEndpointsProtocol=https;AccountName=his;AccountKey=${secrets[13]};EndpointSuffix=core`,
      `curl -X POST https://hooks.slack.com/services/${secrets[14]} -d hi`, `mysql -uroot -p${secrets[15]} his`, `mysqldump -u root -p'${secrets[16]}' his`,
    ];
    const res = await h.send(h.dev, "POST", "/api/session/records", batch([
      ...lines.map((text, i) => rec(i + 1, { text })),
      rec(50, { kind: "edit", label: "tool", text: undefined, file: `dumps/password=${secrets[5]}/a.cs` }),
    ]));
    expect(await res.json()).toEqual({ stored: lines.length + 1, duplicates: 0, rejected: 0 });
    const stored = h.db.query("SELECT text FROM session_record WHERE kind = 'user' ORDER BY seq").all().map((r: any) => r.text).join("\n");
    expect(stored).toContain("after the key"); // the rest of the text stays readable
    expect(stored).toContain("postgres://admin:");
    const fts = JSON.stringify(h.db.query("SELECT rowid, * FROM session_record_fts").all());
    h.db.run("PRAGMA wal_checkpoint(TRUNCATE)");
    const files = [path, path + "-wal"].filter(existsSync).map((f) => readFileSync(f).toString("latin1")).join("");
    for (const secret of secrets) {
      expect(stored).not.toContain(secret);
      expect(fts).not.toContain(secret);
      expect(files).not.toContain(secret);
    }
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

describe("retention on reads and for candidates", () => {
  test("an idle hub forgets: a read after 365 days finds nothing, with no ingest and no reopen", async () => {
    const { getSession } = await import("../src/sessions");
    const { latestHandoff, ownHandoff } = await import("../src/handoff");
    const h = hub();
    const t0 = Date.now();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "old words" })]), new Date(t0));
    const id = (h.db.query("SELECT id FROM session").get() as { id: number }).id;
    expect(getSession(h.db, h.devUser, id, 0, 500, new Date(t0 + 10 * 60_000))!.records).toHaveLength(1);
    const later = new Date(t0 + 366 * DAY);
    expect(getSession(h.db, h.devUser, id, 0, 500, later)).toBeNull();
    expect(h.db.query("SELECT COUNT(*) AS n FROM session_record").get()).toEqual({ n: 0 });

    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "again" })], { session: "sess-2" }), new Date(t0 + 400 * DAY));
    const q = { project: "medviet", repo: "his", branch: "main" };
    const much = new Date(t0 + 400 * DAY + 366 * DAY);
    expect(latestHandoff(h.db, h.devUser, { ...q, excludeAgentSession: "other" }, much)).toBeNull();
    ingestRecords(h.db, h.devUser, batch([rec(1, { text: "third" })], { session: "sess-3" }), new Date(t0 + 800 * DAY));
    expect(ownHandoff(h.db, h.devUser, { ...q, agentSession: "sess-3" }, new Date(t0 + 800 * DAY + 366 * DAY))).toBeNull();
  });

  test("pending and rejected candidates older than the window go, accepted ones stay", async () => {
    const { purgeExpired } = await import("../src/sessions");
    const h = hub();
    const now = new Date();
    const old = new Date(now.getTime() - 400 * DAY).toISOString();
    const fresh = now.toISOString();
    const ins = (rid: number, state: string, at: string) =>
      h.db.run("INSERT INTO candidate(project_id, repo, session_id, record_id, text, evidence_json, state, created_at) VALUES (1, 'his', 1, ?, 't', '{}', ?, ?)", [rid, state, at]);
    ins(1, "pending", old); ins(2, "rejected", old); ins(3, "accepted", old); ins(4, "pending", fresh);
    purgeExpired(h.db, now, 365);
    expect(h.db.query("SELECT record_id FROM candidate ORDER BY record_id").all()).toEqual([{ record_id: 3 }, { record_id: 4 }]);
  });
});
