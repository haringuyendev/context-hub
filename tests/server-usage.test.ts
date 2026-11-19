import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { createApp } from "../src/server";
import { recordUsage, usageStats } from "../src/usage";

let db: Database;
let dataDir: string;
let app: ReturnType<typeof createApp>;
let token: string;
let userId: number;

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')");
  token = createUser(db, "hai", "dev").token;
  userId = (db.query("SELECT id FROM users WHERE name = 'hai'").get() as { id: number }).id;
  dataDir = mkdtempSync(join(tmpdir(), "ctxhub-usage-"));
  app = createApp({ db, dataDir });
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

async function tool(name: string, args: Record<string, unknown>) {
  const res = await app.fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
  }));
  expect(res.status).toBe(200);
  return (await res.json()) as any;
}

type Row = { user_id: number; tool: string; mode: string | null; served_bytes: number; source_bytes: number };
const rows = () => db.query("SELECT user_id, tool, mode, served_bytes, source_bytes FROM usage ORDER BY id").all() as Row[];

describe("usage", () => {
  test("each read tool call records served and source bytes", async () => {
    const reply = await tool("hub_projects", {});
    const served = Buffer.byteLength(reply.result.content[0].text);
    await tool("hub", { mode: "changes", project: "p" });
    const got = rows();
    expect(got.map((r) => [r.tool, r.mode])).toEqual([["hub_projects", null], ["hub", "changes"]]);
    expect(got[0]!.user_id).toBe(userId);
    expect(got[0]!.served_bytes).toBe(served);
    for (const r of got) expect(r.source_bytes).toBeGreaterThanOrEqual(r.served_bytes);
  });

  test("a write mode and a write tool record nothing", async () => {
    await tool("hub", { mode: "note" });
    await tool("hub_submit", { kind: "knowledge", project: "p" });
    expect(rows()).toEqual([]);
  });

  test("source bytes are the size before paging", () => {
    const big = Array.from({ length: 200 }, (_, i) => ({ i, text: "x".repeat(60) }));
    const { pageItems } = require("../src/reply") as typeof import("../src/reply");
    const page = pageItems(big, { tool: "t", args: {} });
    const { sourceBytesOf } = require("../src/usage") as typeof import("../src/usage");
    expect(sourceBytesOf(page)).toBe(Buffer.byteLength(JSON.stringify(big)));
  });

  test("a failing usage write never fails the call", async () => {
    db.run("DROP TABLE usage");
    const reply = await tool("hub_projects", {});
    expect(reply.result.isError).toBeUndefined();
  });

  test("stats reports calls, saved ratio and reuse over the window", () => {
    const other = (db.query("INSERT INTO users(name, role, token_hash) VALUES ('an', 'ba', 'h') RETURNING id").get() as { id: number }).id;
    const rec = (served: number, source: number, tool = "hub", user = userId) =>
      recordUsage(db, { user, tool, mode: "find", served, source });
    rec(100, 400);
    rec(100, 600);
    rec(300, 300, "hub_get");
    rec(50, 50, "hub", other);
    db.run("INSERT INTO usage(at, user_id, tool, served_bytes, source_bytes) VALUES ('2000-01-01T00:00:00.000Z', ?, 'hub', 9999, 9999)", [userId]);
    const s = usageStats(db, 30);
    expect(s.calls).toBe(4);
    expect(s.served).toBe(550);
    expect(s.source).toBe(1350);
    expect(s.saved_ratio).toBeCloseTo(1 - 550 / 1350, 5);
    expect(s.by_tool).toEqual({ hub: 3, hub_get: 1 });
    expect(s.reuse).toBe(2); // the first user came back twice on the same day; the second did not
    expect(usageStats(db, 36500).calls).toBe(5);
  });

  test("reading every page of a paged answer saves nothing", async () => {
    const { pageItems } = require("../src/reply") as typeof import("../src/reply");
    const { sourceBytesOf } = require("../src/usage") as typeof import("../src/usage");
    const big = Array.from({ length: 120 }, (_, i) => ({ i, text: "x".repeat(200) }));
    let cursor: string | undefined;
    let start = 0;
    let pages = 0;
    for (;;) {
      const { decodeCursor } = require("../src/reply") as typeof import("../src/reply");
      start = decodeCursor("t", cursor);
      const page = pageItems(big, { tool: "t", args: {} }, start) as { items: unknown[]; more?: { args: { cursor: string } } };
      const served = Buffer.byteLength(JSON.stringify(page));
      recordUsage(db, { user: userId, tool: "t", served, source: sourceBytesOf(page) ?? served });
      pages++;
      if (!page.more) break;
      cursor = page.more.args.cursor;
    }
    expect(pages).toBeGreaterThan(5);
    const s = usageStats(db);
    expect(Math.abs(s.saved_ratio)).toBeLessThan(0.1);
  });

  test("stats on an empty table is zeros", () => {
    expect(usageStats(db)).toEqual({ calls: 0, served: 0, source: 0, saved_ratio: 0, by_tool: {}, reuse: 0 });
  });

  test("the usage table holds no query or answer text", async () => {
    const cols = db.query("PRAGMA table_info(usage)").all() as { name: string }[];
    expect(cols.map((c) => c.name)).toEqual(["id", "at", "user_id", "agent_session", "tool", "mode", "served_bytes", "source_bytes"]);
    await tool("hub", { mode: "find", q: "SECRETQUERYTEXT", project: "p" });
    await tool("hub_search", { query: "SECRETQUERYTEXT" });
    const all = JSON.stringify(db.query("SELECT * FROM usage").all());
    expect(all).not.toContain("SECRETQUERYTEXT");
    expect(rows().length).toBe(2);
  });

  test("an existing database without the table opens and gets it", () => {
    const path = join(dataDir, "old.sqlite");
    const old = openDb(path);
    old.run("DROP TABLE usage");
    old.close();
    const again = openDb(path);
    expect(again.query("SELECT count(*) AS n FROM usage").get()).toEqual({ n: 0 });
  });
});
