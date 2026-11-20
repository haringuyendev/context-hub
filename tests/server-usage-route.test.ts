import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { createUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { createApp } from "../src/server.ts";

let db: Database;
let dataDir: string;
let token: string;
let app: ReturnType<typeof createApp>;

beforeEach(() => {
  db = openDb(":memory:");
  token = createUser(db, "hai", "dev").token;
  dataDir = mkdtempSync(join(tmpdir(), "ctxhub-usage-route-"));
  app = createApp({ db, dataDir });
});
afterEach(() => rmSync(dataDir, { recursive: true, force: true }));

const post = (path: string, body: unknown, bearer?: string) =>
  app.request(path, {
    method: "POST",
    headers: { "content-type": "application/json", ...(bearer ? { authorization: `Bearer ${bearer}` } : {}) },
    body: JSON.stringify(body),
  });

describe("POST /api/usage", () => {
  test("records sizes for the caller", async () => {
    const r = await post("/api/usage", { tool: "hub_exec", served: 900, source: 120000 }, token);
    expect(r.status).toBe(200);
    expect(await r.json()).toEqual({ ok: true });
    expect(db.query("SELECT tool, served_bytes, source_bytes FROM usage").all()).toEqual([{ tool: "hub_exec", served_bytes: 900, source_bytes: 120000 }]);
    const uid = (db.query("SELECT id FROM users WHERE name = 'hai'").get() as { id: number }).id;
    expect((db.query("SELECT user_id FROM usage").get() as { user_id: number }).user_id).toBe(uid);
  });

  test("rejects unknown tool names and non-integer sizes with 400", async () => {
    expect((await post("/api/usage", { tool: "x", served: 1, source: 1 }, token)).status).toBe(400);
    expect((await post("/api/usage", { tool: "hub_exec", served: -1, source: 1 }, token)).status).toBe(400);
    expect((await post("/api/usage", { tool: "hub_exec", served: 1.5, source: 1 }, token)).status).toBe(400);
    expect((await post("/api/usage", { tool: "hub_exec", served: "1", source: 1 }, token)).status).toBe(400);
    expect((await post("/api/usage", { tool: "hub_exec", served: 1 }, token)).status).toBe(400);
    expect((await post("/api/usage", { served: 1, source: 1 }, token)).status).toBe(400);
    expect((db.query("SELECT count(*) AS n FROM usage").get() as { n: number }).n).toBe(0);
  });

  test("accepts every allowed tool name", async () => {
    for (const tool of ["hub_exec", "hub_batch", "hub_index", "hub_fetch", "hub_find_output", "hub_resume", "hub_stats", "hub_doctor", "hub_purge", "hook_deny", "hook_replace"]) {
      expect((await post("/api/usage", { tool, served: 0, source: 0 }, token)).status).toBe(200);
    }
  });

  test("still accepts hub_run from plugins <=0.3.0", async () => {
    expect((await post("/api/usage", { tool: "hub_exec", served: 1, source: 2 }, token)).status).toBe(200);
    expect((await post("/api/usage", { tool: "hub_run", served: 1, source: 2 }, token)).status).toBe(200);
  });

  test("extra fields such as text are never stored", async () => {
    await post("/api/usage", { tool: "hub_exec", served: 1, source: 2, text: "SECRET" }, token);
    expect(JSON.stringify(db.query("SELECT * FROM usage").all())).not.toContain("SECRET");
  });

  test("needs a token", async () => {
    expect((await post("/api/usage", { tool: "hub_exec", served: 1, source: 1 })).status).toBe(401);
  });
});
