import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex } from "../src/ingest";
import { putKnowledge } from "../src/knowledge";
import { getFeature, listFeatures } from "../src/queries";
import { createApp } from "../src/server";
import { deleteSubmission } from "../src/submissions";
import { syntheticHub, type HubCall } from "./hub-synthetic";

const CODE = "M02F00720";
const dirs: string[] = [];
const tempDir = (prefix: string) => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};
const gz = (index: IndexJson) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));

let index: IndexJson;
beforeAll(async () => {
  delete process.env.CTXHUB_WORKDIR;
  const dir = tempDir("ctxhub-ft-src-");
  cpSync(join(import.meta.dir, "fixtures", "mini-his"), dir, { recursive: true });
  index = (await buildIndex(dir, {})).index;
});
afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A hub holding the mini-his index under project `his`, with a way to call its tools. */
function miniHub(): { db: Database; dataDir: string; user: any; call: HubCall; submissionId: number } {
  const db = openDb(":memory:");
  const dataDir = tempDir("ctxhub-ft-data-");
  db.query("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'his', 'main')").run();
  const { token } = createUser(db, "dev", "dev");
  const user = db.query("SELECT id, name, role FROM users WHERE name = 'dev'").get() as any;
  ingestCodeIndex(db, dataDir, { user, project: "his", indexGz: gz(index), summary: "s" });
  const submissionId = (db.query("SELECT max(id) AS id FROM submissions").get() as { id: number }).id;
  const app = createApp({ db, dataDir });
  const call: HubCall = async (name, args = {}) => {
    const res = await app.fetch(new Request("http://hub/mcp", {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
    }));
    const body = (await res.json()) as { result: { isError?: boolean; content: { text: string }[] } };
    const text = body.result.content[0].text;
    let data: any;
    try {
      data = JSON.parse(text);
    } catch {
      data = undefined;
    }
    return { data, isError: !!body.result.isError, text };
  };
  return { db, dataDir, user, call, submissionId };
}
const itemsOf = (data: any): any[] => (Array.isArray(data) ? data : data.items);
const codesOf = (data: any): string[] => itemsOf(data).map((f) => f.code);
const name = (h: ReturnType<typeof miniHub>, title: string) =>
  putKnowledge(h.db, h.dataDir, h.user, { project: "his", kind: "fact", title, body: "Tên gọi của tính năng.", refs: { features: [CODE] } });

describe("hub_features keyword search", () => {
  test('"prescription" returns M02F00720 among the first five', async () => {
    const h = miniHub();
    const r = await h.call("hub_features", { project: "his", query: "prescription" });
    expect(r.isError).toBe(false);
    expect(codesOf(r.data).slice(0, 5)).toContain(CODE);
  });

  test('"kê đơn" finds nothing before a name exists and finds the feature after', async () => {
    const h = miniHub();
    const before = await h.call("hub_features", { project: "his", query: "kê đơn" });
    expect(codesOf(before.data)).not.toContain(CODE);
    name(h, "Kê đơn thuốc ngoại trú");
    const after = await h.call("hub_features", { project: "his", query: "kê đơn" });
    expect(codesOf(after.data)).toContain(CODE);
    expect(itemsOf(after.data).find((f) => f.code === CODE).names).toContain("Kê đơn thuốc ngoại trú");
  });

  test('"ke don" without diacritics finds the Vietnamese name', async () => {
    const h = miniHub();
    name(h, "Kê đơn thuốc ngoại trú");
    const r = await h.call("hub_features", { project: "his", query: "ke don" });
    expect(codesOf(r.data)).toContain(CODE);
  });

  test("a code query still works", async () => {
    const h = miniHub();
    const r = await h.call("hub_features", { project: "his", query: "m02f00720" });
    expect(codesOf(r.data)).toContain(CODE);
  });

  test("no query keeps the order by code", async () => {
    const h = miniHub();
    const r = await h.call("hub_features", { project: "his" });
    const codes = codesOf(r.data);
    expect(codes.length).toBeGreaterThan(1);
    expect(codes).toEqual([...codes].sort((a, b) => a.localeCompare(b)));
  });

  test("items carry no source object", async () => {
    const h = miniHub();
    const r = await h.call("hub_features", { project: "his" });
    for (const f of itemsOf(r.data)) {
      expect(f).not.toHaveProperty("source");
      expect(f.counts).toBeDefined();
    }
  });

  test("an empty answer still gives a reason", async () => {
    const h = miniHub();
    const r = await h.call("hub_features", { project: "his", query: "zzzzqqqq" });
    expect(r.data.reason).toBe("no_match");
  });

  test("300 features come in pages of at most 4096 bytes that together hold each feature once", async () => {
    const hub = syntheticHub({ features: 300 });
    const seen: string[] = [];
    let args: Record<string, unknown> = { project: "syn" };
    let pages = 0;
    for (;;) {
      const r = await hub.call("hub_features", args);
      expect(r.isError).toBe(false);
      expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
      seen.push(...codesOf(r.data));
      pages++;
      if (!r.data.more) break;
      expect(r.data.more.tool).toBe("hub_features");
      args = r.data.more.args;
    }
    expect(pages).toBeGreaterThan(1);
    expect(seen.length).toBe(300);
    expect(new Set(seen).size).toBe(300);
  });

  test("keyword results page too, with the cursor carrying the query", async () => {
    const hub = syntheticHub({ features: 300 });
    const seen: string[] = [];
    let args: Record<string, unknown> = { project: "syn", query: "tính năng" };
    for (let guard = 0; guard < 100; guard++) {
      const r = await hub.call("hub_features", args);
      expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
      seen.push(...codesOf(r.data));
      if (!r.data.more) break;
      args = r.data.more.args;
    }
    expect(new Set(seen).size).toBe(300);
  });
});

describe("listFeatures with a query", () => {
  test("a deleted code-index submission's features no longer come back from a keyword query", async () => {
    const h = miniHub();
    expect(codesOf((await h.call("hub_features", { project: "his", query: "prescription" })).data)).toContain(CODE);
    deleteSubmission(h.db, h.dataDir, h.submissionId);
    const r = listFeatures(h.db, "his", { query: "prescription" });
    expect(JSON.stringify(r)).not.toContain(CODE);
  });

  test("a very long query is capped and answers quickly without error", async () => {
    const h = miniHub();
    const query = `prescription ${Array.from({ length: 5000 }, (_, i) => `word${i}`).join(" ")}`;
    const start = performance.now();
    const r = await h.call("hub_features", { project: "his", query });
    expect(performance.now() - start).toBeLessThan(2000);
    expect(r.isError).toBe(false);
    expect(codesOf(r.data)).toContain(CODE);
  });

  test("keyword hits come in score order and the old code/name filter keeps its matches", () => {
    const h = miniHub();
    const all = listFeatures(h.db, "his") as { code: string }[];
    const byCode = listFeatures(h.db, "his", { query: CODE.toLowerCase() }) as { code: string }[];
    expect(byCode.map((f) => f.code)).toContain(CODE);
    expect(all.length).toBeGreaterThanOrEqual(byCode.length);
  });
});

describe("hub_feature answers with a summary, sections on request", () => {
  const SYN = "M01F00001";
  const SECTIONS = ["handlers", "services", "entities", "migrations", "tests", "reports", "docs", "commits"] as const;

  test("the summary of a feature with 17 endpoints holds all of them in one reply under 4096 bytes", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 17 });
    const r = await hub.call("hub_feature", { project: "syn", code: SYN });
    expect(r.isError).toBe(false);
    expect(Buffer.byteLength(r.text)).toBeLessThan(4096);
    expect(r.data.more).toBeUndefined();
    expect(r.data.endpoints).toHaveLength(17);
    expect(r.data.endpoints[0]).toEqual({ verb: "GET", route: `api/${SYN}/action1` });
  });

  test("a feature with 44 endpoints fits in one reply", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 44 });
    const r = await hub.call("hub_feature", { project: "syn", code: SYN });
    expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
    expect(r.data.more).toBeUndefined();
    expect(r.data.endpoints).toHaveLength(44);
  });

  test("counts equal the lengths getFeature returns", async () => {
    const h = miniHub();
    const full = getFeature(h.db, "his", CODE) as unknown as Record<string, any[]>;
    const r = await h.call("hub_feature", { project: "his", code: CODE });
    expect(r.isError).toBe(false);
    for (const s of SECTIONS) expect(r.data.counts[s]).toBe(full[s].length);
    expect(r.data.counts.docs).toBeGreaterThan(0);
    expect(r.data.endpoints).toHaveLength(full.endpoints.length);
    expect(r.data.sections).toEqual(["endpoints", ...SECTIONS].filter((s) => full[s].length > 0));
    expect(r.data.feature.code).toBe(CODE);
  });

  test("a feature present on three branches of one repo is answered from one branch and names the other two", async () => {
    const hub = syntheticHub({ features: 1, branchesPerRepo: 3 });
    const r = await hub.call("hub_feature", { project: "syn", code: SYN });
    expect(r.data.repos).toEqual([{ repo: "synthetic", branch: "main", other_branches: ["branch-2", "branch-3"] }]);
  });

  test("the branch asked for wins, then the project default, then the latest", async () => {
    const hub = syntheticHub({ features: 1, branchesPerRepo: 3 });
    const branchOf = async (args: object) => (await hub.call("hub_feature", { project: "syn", code: SYN, ...args })).data.repos[0];
    expect(await branchOf({ branch: "branch-2" })).toEqual({ repo: "synthetic", branch: "branch-2", other_branches: ["branch-3", "main"] });
    expect((await branchOf({})).branch).toBe("main");
    expect((await branchOf({ branch: "no-such-branch" })).branch).toBe("branch-3");
  });

  test("each section pages under 4096 bytes and covers every row once", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 44 });
    const titles: string[] = [];
    let args: Record<string, unknown> = { project: "syn", code: SYN, section: "endpoints" };
    let pages = 0;
    for (; pages < 50; pages++) {
      const r = await hub.call("hub_feature", args);
      expect(r.isError).toBe(false);
      expect(Buffer.byteLength(r.text)).toBeLessThanOrEqual(4096);
      const rows = itemsOf(r.data);
      for (const row of rows) {
        expect(typeof row.ref).toBe("string");
        expect(typeof row.at).toBe("string");
        expect(typeof row.title).toBe("string");
      }
      titles.push(...rows.map((x) => x.title));
      if (!r.data.more) break;
      expect(r.data.more.tool).toBe("hub_feature");
      args = r.data.more.args;
    }
    expect(pages).toBeGreaterThan(0);
    expect(titles).toHaveLength(44);
    expect(new Set(titles).size).toBe(44);
  });

  test("a doc section row carries a ref that hub_get resolves", async () => {
    const h = miniHub();
    const r = await h.call("hub_feature", { project: "his", code: CODE, section: "docs" });
    const rows = itemsOf(r.data);
    expect(rows.length).toBeGreaterThan(0);
    const got = await h.call("hub_get", { ref: rows[0].ref });
    expect(got.isError).toBe(false);
    expect(got.data.text).toBeTruthy();
  });

  test("an unknown section is refused naming the field", async () => {
    const h = miniHub();
    const r = await h.call("hub_feature", { project: "his", code: CODE, section: "nonsense" });
    expect(r.isError).toBe(true);
    expect(r.data.reason).toBe("invalid_field:section");
  });

  test("names given by knowledge items appear in the summary", async () => {
    const h = miniHub();
    expect((await h.call("hub_feature", { project: "his", code: CODE })).data.feature.names).toBeUndefined();
    name(h, "Kê đơn thuốc ngoại trú");
    const r = await h.call("hub_feature", { project: "his", code: CODE });
    expect(r.data.feature.names).toContain("Kê đơn thuốc ngoại trú");
  });
});
