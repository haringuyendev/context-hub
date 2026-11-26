import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import { initTypeScript } from "../engine/typescript.ts";
import type { IndexJson } from "../engine/types.ts";
import { HttpError, authenticate, createUser, type AuthUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { INSTRUCTIONS } from "../src/mcp.ts";
import { HUB_DESCRIPTION, MODE_BYTES, hubTool, modeOf, type HubArgs } from "../src/hub-tool.ts";
import { ingestCodeIndex, ingestDocument } from "../src/ingest.ts";
import { createApp } from "../src/server.ts";
import { ingestRecords } from "../src/sessions.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const dirs: string[] = [];
const tempDir = (prefix: string): string => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};

let his: IndexJson;
let savedWorkdir: string | undefined;
let db: Database;
let dataDir: string;
let dev: AuthUser;
let ba: AuthUser;
let devToken: string;

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-hwork-");
  await initParser();
  await initTypeScript();
  const root = tempDir("ctxhub-hfix-");
  cpSync(HIS, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  his = (await buildIndex(root, {})).index;
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});
beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  devToken = createUser(db, "hai", "dev").token;
  const baToken = createUser(db, "ba1", "ba").token;
  dev = authenticate(db, devToken)!;
  ba = authenticate(db, baToken)!;
  dataDir = tempDir("ctxhub-hdata-");
  ingestCodeIndex(db, dataDir, { user: dev, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...his, repo: "his-server", branch: "main", commit: "abc1234", ancestors: [] }))), summary: "s" });
});

const bytes = (v: unknown): number => Buffer.byteLength(JSON.stringify(v));
const hub = (args: HubArgs, user: AuthUser = dev): any => hubTool(db, dataDir, user, { project: "his", ...args });
const commitOf = (): string => (db.query('SELECT "commit" AS c FROM submissions ORDER BY id LIMIT 1').get() as { c: string }).c;
const refused = (fn: () => unknown): HttpError => {
  try { fn(); } catch (e) { return e as HttpError; }
  throw new Error("expected a refusal");
};

async function rpc(method: string, params: Record<string, unknown> = {}, token = devToken): Promise<any> {
  const res = await createApp({ db, dataDir }).fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
  }));
  return (await res.json()) as any;
}
const call = async (name: string, args: Record<string, unknown>, token = devToken) => {
  const r = (await rpc("tools/call", { name, arguments: args }, token)).result;
  return { isError: !!r.isError, data: JSON.parse(r.content[0].text) };
};

let seqNo = 0;
const rec = (over: Record<string, unknown>) => ({ seq: ++seqNo, kind: "user", label: "human", at: new Date().toISOString(), ...over });
const putRecords = (records: unknown[], session = "s-1") =>
  ingestRecords(db, dev, { agent: "claude-code", session, project: "his", repo: "his-server", branch: "main", head: "aaa111", records } as any);
const repoOf = (): string => (db.query("SELECT repo FROM submissions ORDER BY id LIMIT 1").get() as { repo: string }).repo;

describe("hub tool", () => {
  test("mode find on \"prescription\" returns the flow, the feature and hits in one reply under 4096 bytes", () => {
    const r = hub({ mode: "find", q: "prescription" });
    const of = (kind: string) => r.items.filter((i: { type: string }) => i.type === kind);
    expect(of("flow").length).toBeGreaterThan(0);
    expect(of("feature").map((f: { code: string }) => f.code)).toContain("M02F00720");
    expect(of("hit").length).toBeGreaterThan(0);
    expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES.find);
    expect(MODE_BYTES.find).toBe(4096);
  });

  test("mode get may return up to 8192 bytes", async () => {
    const text = Array.from({ length: 130 }, (_, i) => `dòng ${i} của tài liệu zebrafish dài khoảng năm mươi ký tự`).join("\n");
    await ingestDocument(db, dataDir, { user: dev, project: "his", filename: "spec.md", bytes: new TextEncoder().encode(text), note: undefined } as any);
    const found = hub({ mode: "find", q: "zebrafish" });
    const doc = found.items.find((h: { type: string; kind: string }) => h.type === "hit" && h.kind === "doc");
    expect(doc).toBeDefined();
    const got = hub({ mode: "get", ref: doc.ref });
    expect(bytes(got)).toBeGreaterThan(4096);
    expect(bytes(got)).toBeLessThanOrEqual(8192);
    expect(got.truncated).toBeUndefined();
    expect(got.more).toBeUndefined();
    expect(MODE_BYTES.get).toBe(8192);
    expect(MODE_BYTES.recall).toBe(8192);
    for (const m of ["find", "symbol", "impact", "changes"] as const) expect(MODE_BYTES[m]).toBe(4096);
    expect("note" in MODE_BYTES).toBe(false);
    // the same text through hub_get stays at its 4096 cap
    const old = await call("hub_get", { ref: doc.ref });
    expect(Buffer.byteLength(JSON.stringify(old.data))).toBeLessThanOrEqual(4096);
    expect(old.data.truncated).toBe(true);
  });

  test("aliases search, read and history map to their modes", () => {
    expect(modeOf("search")).toBe("find");
    expect(modeOf("read")).toBe("get");
    expect(modeOf("history")).toBe("changes");
    expect(hub({ mode: "search", q: "prescription" })).toEqual(hub({ mode: "find", q: "prescription" }));
    const doc = hub({ mode: "find", q: "prescription" }).items.find((i: { type: string }) => i.type === "hit");
    expect(hub({ mode: "read", ref: doc.ref })).toEqual(hub({ mode: "get", ref: doc.ref }));
    expect(hub({ mode: "history" })).toEqual(hub({ mode: "changes" }));
  });

  test("an unknown mode is refused naming the field", async () => {
    const e = refused(() => hub({ mode: "teleport", q: "x" }));
    expect([e.status, e.message]).toEqual([422, "invalid_field:mode"]);
    const r = await call("hub", { mode: "teleport", q: "x" });
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 422, reason: "invalid_field:mode" });
  });

  test("mode recall returns the latest handoff for the repo", () => {
    putRecords([rec({ text: "Hãy sửa lỗi kê đơn thuốc." }), rec({ kind: "conclusion", label: "agent", text: "Đã xong phần cột mới." })]);
    const r = hub({ mode: "recall", repo: repoOf(), branch: "main", head: "aaa111" });
    expect(r.handoff).toContain("Hãy sửa lỗi kê đơn thuốc");
    expect(bytes(r)).toBeLessThanOrEqual(8192);
  });

  test("mode recall with an all-digits q is a session id: that session's handoff and a page of its records", () => {
    putRecords([rec({ text: "Hãy sửa lỗi kê đơn thuốc." }), rec({ kind: "conclusion", label: "agent", text: "Đã xong phần cột mới." })], "s-first");
    putRecords([rec({ text: "Phiên thứ hai về hóa đơn." })], "s-second");
    const r = hub({ mode: "recall", q: "1" });
    expect(r.session.id).toBe(1);
    expect(r.handoff).toContain("Hãy sửa lỗi kê đơn thuốc");
    expect(r.records.map((x: { text: string }) => x.text)).toContain("Đã xong phần cột mới.");
    expect(JSON.stringify(r)).not.toContain("Phiên thứ hai");
    expect(hub({ mode: "recall", q: "999" }).reason).toBe("session_not_found");
  });

  test("mode recall with other text searches the masked session records", () => {
    putRecords([rec({ text: "Lỗi hóa đơn xuất hiện khi thanh toán." }), rec({ text: "Việc khác hẳn." })]);
    const r = hub({ mode: "recall", q: "hóa đơn" });
    expect(r.hits.length).toBe(1);
    expect(r.hits[0].text).toContain("hóa đơn");
  });

  test("mode recall is refused for a ba like the other dev-only tools", async () => {
    const e = refused(() => hub({ mode: "recall", q: "1" }, ba));
    expect([e.status, e.message]).toEqual([403, "role ba không được phép"]);
  });

  const noteArgs = () => ({
    project: "his", repo: "his-server", branch: "main", commit: "abc123",
    refs: { files: ["src/a.cs"], symbols: [], features: ["M02F00720"], tickets: [] },
    sections: { doing: "d", done: "x", decisions: "y", abandoned: "z", pointers: "p", next: "n" },
  });

  test("mode note is refused as an unknown mode naming the field; notes go through hub_note", async () => {
    const before = (db.query("SELECT COUNT(*) AS n FROM submissions WHERE kind = 'work-note'").get() as { n: number }).n;
    const viaHub = await call("hub", { mode: "note", note: noteArgs() });
    expect(viaHub.isError).toBe(true);
    expect(viaHub.data).toEqual({ error: 422, reason: "invalid_field:mode" });
    const viaOld = await call("hub_note", noteArgs());
    expect(Object.keys(viaOld.data).sort()).toEqual(["id", "redacted"]);
    const after = (db.query("SELECT COUNT(*) AS n FROM submissions WHERE kind = 'work-note'").get() as { n: number }).n;
    expect(after - before).toBe(1);
  });

  test("mode impact passes head and returns staleness", () => {
    const target = "M02_Prescription";
    expect(hub({ mode: "impact", q: target, head: commitOf() }).staleness).toBe("current");
    expect(hub({ mode: "impact", q: target, head: "ffffffffffff" }).staleness).toBe("unknown");
    expect(hub({ mode: "impact", q: target }).staleness).toBe("unknown");
  });

  test("every code answer carries staleness, unknown without a head", () => {
    const ref = hub({ mode: "find", q: "prescription" }).items.find((i: { type: string }) => i.type === "hit").ref;
    const calls: HubArgs[] = [
      { mode: "find", q: "prescription" }, { mode: "symbol", q: "M02_Prescription" }, { mode: "impact", q: "M02_Prescription" },
      { mode: "changes" }, { mode: "get", ref }, { mode: "find", q: "zzzznomatch" }, { mode: "symbol", q: "NoSuchThing" },
    ];
    for (const a of calls) {
      expect({ a, s: hub(a).staleness }).toEqual({ a, s: "unknown" });
      expect({ a, s: hub({ ...a, head: commitOf() }).staleness }).toEqual({ a, s: "current" });
    }
  });

  test("every more.tool returned by hub is a registered tool", async () => {
    const names = ((await rpc("tools/list")).result.tools as { name: string }[]).map((t) => t.name);
    const many = Array.from({ length: 12 }, (_, i) => `prescription note ${i} ${"padding text ".repeat(20)}`);
    for (let i = 0; i < 12; i++) {
      await ingestDocument(db, dataDir, { user: dev, project: "his", filename: `doc${i}.md`, bytes: new TextEncoder().encode(many[i]), note: undefined } as any);
    }
    putRecords(Array.from({ length: 80 }, (_, i) => rec({ text: `bản ghi số ${i} ${"nội dung dài ".repeat(10)}` })));
    const firsts: HubArgs[] = [
      { mode: "find", q: "prescription" }, { mode: "changes" }, { mode: "recall", q: "1" }, { mode: "impact", q: "M02_Prescription" },
    ];
    let paged = 0;
    for (const first of firsts) {
      let r = hub(first);
      for (let guard = 0; r.more && guard < 20; guard++) {
        paged++;
        expect(names).toContain(r.more.tool);
        expect(r.more.tool).toBe("hub");
        expect(r.more.args.mode).toBe(first.mode);
        expect(r.more.args.cursor).toBeDefined();
        expect(bytes(r)).toBeLessThanOrEqual(MODE_BYTES[first.mode as keyof typeof MODE_BYTES]);
        r = hub(r.more.args as HubArgs);
      }
    }
    expect(paged).toBeGreaterThan(1);
  });

  test("a cursor of one mode is refused in another", () => {
    putRecords(Array.from({ length: 80 }, (_, i) => rec({ text: `bản ghi số ${i} ${"nội dung dài ".repeat(10)}` })));
    const r = hub({ mode: "recall", q: "1" });
    expect(r.more).toBeDefined();
    const e = refused(() => hub({ mode: "changes", cursor: r.more.args.cursor }));
    expect(e.message).toBe("invalid_field:cursor");
  });

  test("the description holds the trigger sentence", async () => {
    const trigger = "Gọi trước lần sửa đầu tiên, trước khi lập kế hoạch, trước khi nói X không tồn tại, trước khi gỡ lại một lỗi cũ. Không gọi cho câu hỏi lập trình chung.";
    expect(HUB_DESCRIPTION).toContain(trigger);
    const tool = ((await rpc("tools/list")).result.tools as any[]).find((t) => t.name === "hub");
    expect(tool.description).toContain(trigger);
    expect(tool.description).toContain("more");
    expect(tool.description).not.toContain("Chỉ mode note ghi");
    expect(tool.description).toContain("mode feature");
    expect(tool.description).toContain("mode overview");
    expect(tool.description.indexOf("mode feature")).toBeLessThan(tool.description.indexOf("find (q)"));
    expect(INSTRUCTIONS).toContain("mode feature");
    expect(INSTRUCTIONS).toContain("mode overview");
    expect(tool.annotations.readOnlyHint).toBe(true);
  });

  test("tools/list has the 13 old tools plus hub and fast_search", async () => {
    const names = ((await rpc("tools/list")).result.tools as { name: string }[]).map((t) => t.name);
    expect(names).toHaveLength(15);
    expect(names).toContain("hub");
    expect(names).toContain("fast_search");
    for (const old of [
      "hub_projects", "hub_features", "hub_search", "hub_feature", "hub_symbol", "hub_impact", "hub_timeline",
      "hub_file", "hub_state", "hub_get", "hub_submit", "hub_submit_document", "hub_note",
    ]) expect(names).toContain(old);
  });
});

describe("hub tool fix round 1", () => {
  test("hub mode note by a ba is refused as an unknown mode, nothing is written", async () => {
    const ba2 = createUser(db, "ba2", "ba").token;
    const r = await call("hub", { mode: "note", note: { junk: true } }, ba2);
    expect(r.isError).toBe(true);
    expect(r.data).toEqual({ error: 422, reason: "invalid_field:mode" });
  });

  test("hub carries readOnlyHint true", async () => {
    const tool = ((await rpc("tools/list")).result.tools as any[]).find((t) => t.name === "hub");
    expect(tool.annotations.readOnlyHint).toBe(true);
    expect(tool.annotations.openWorldHint).toBe(false);
  });

  test("the hints cut from tool descriptions live in field descriptions", async () => {
    const tools = (await rpc("tools/list")).result.tools as any[];
    const props = (n: string) => JSON.stringify(tools.find((t) => t.name === n).inputSchema);
    expect(props("hub_submit")).toContain("from_candidate");
    expect(props("hub_submit")).toContain("ứng viên");
    expect(props("hub_submit")).toContain("key_exists");
    expect(props("hub_submit")).toContain("convention");
    expect(props("hub_search")).toContain("tối đa 20");
    expect(props("hub_get")).toContain("đọc từ dòng");
  });
});

describe("final checks: logs and old tools", () => {
  test("no session record text, query or answer appears in tool_log or usage", async () => {
    const REC = "RECMARK-7f3a9", QRY = "QRYMARK-51c2e", FIND = "FINDMARK-88d0b";
    putRecords([rec({ text: `${REC} lỗi hóa đơn ${QRY}` }), rec({ kind: "conclusion", label: "agent", text: `${REC} đã sửa xong` })]);
    const sent = [
      call("hub", { mode: "recall", q: QRY, project: "his", repo: "his-server" }),
      call("hub", { mode: "recall", q: "1" }),
      call("hub", { mode: "find", q: FIND, project: "his" }),
      call("hub_search", { query: FIND, project: "his" }),
    ];
    const replies = await Promise.all(sent);
    // the answers do carry the record text, so the check below is meaningful
    expect(JSON.stringify(replies[0]!.data)).toContain(REC);
    expect(JSON.stringify(replies[1]!.data)).toContain(REC);
    const logRows = db.query("SELECT * FROM tool_log").all();
    const usageRows = db.query("SELECT * FROM usage").all();
    expect(logRows.length).toBeGreaterThanOrEqual(4);
    expect(usageRows.length).toBeGreaterThanOrEqual(4);
    const logDump = JSON.stringify(logRows);
    const usageDump = JSON.stringify(usageRows);
    for (const m of [REC, QRY, "lỗi hóa đơn", "đã sửa xong"]) {
      expect({ table: "tool_log", m, found: logDump.includes(m) }).toEqual({ table: "tool_log", m, found: false });
      expect({ table: "usage", m, found: usageDump.includes(m) }).toEqual({ table: "usage", m, found: false });
    }
    expect({ table: "usage", found: usageDump.includes(FIND) }).toEqual({ table: "usage", found: false });
    expect({ table: "tool_log", found: logDump.includes(FIND) }).toEqual({ table: "tool_log", found: false });
  });

  test("the 13 old tools still answer as before on a hub without a graph", async () => {
    expect(his.graph).toBeDefined();
    db.run("DELETE FROM tool_log");
    const bare = openDb(":memory:");
    bare.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
    const { token } = createUser(bare, "hai", "dev");
    const bareUser = authenticate(bare, token)!;
    const { graph: _graph, ...noGraph } = his;
    const bareData = tempDir("ctxhub-hbare-");
    ingestCodeIndex(bare, bareData, { user: bareUser, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify({ ...noGraph, repo: "his-server", branch: "main", commit: "abc1234", ancestors: [] }))), summary: "s" });
    expect((bare.query("SELECT count(*) AS n FROM g_symbol").get() as { n: number }).n).toBe(0);
    const bareCall = async (name: string, args: Record<string, unknown>) => {
      const res = await createApp({ db: bare, dataDir: bareData }).fetch(new Request("http://hub/mcp", {
        method: "POST",
        headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }),
      }));
      const r = ((await res.json()) as any).result;
      return { isError: !!r.isError, data: JSON.parse(r.content[0].text) as any };
    };
    const keys = (v: unknown): string[] => Object.keys(v as object).sort();

    const projects = await bareCall("hub_projects", {});
    expect(projects.isError).toBe(false);
    expect(Array.isArray(projects.data)).toBe(true);
    expect(keys(projects.data[0])).toEqual(["branches", "default_branch", "name", "repos", "slug"].filter((k) => k in projects.data[0]).sort());
    const features = await bareCall("hub_features", { project: "his" });
    expect(features.isError).toBe(false);
    expect(features.data.map((f: { code: string }) => f.code)).toContain("M02F00720");
    expect(keys(features.data[0])).toEqual(expect.arrayContaining(["code", "counts", "module", "name"]));
    const feature = await bareCall("hub_feature", { project: "his", code: "M02F00720" });
    expect(feature.isError).toBe(false);
    expect(feature.data.endpoints.length).toBeGreaterThanOrEqual(1);
    const found = await bareCall("hub_search", { query: "prescription", project: "his" });
    expect(found.isError).toBe(false);
    const hit = (found.data.items ?? found.data).find((h: { kind: string }) => h.kind !== "feature");
    expect(hit).toBeDefined();
    expect(keys(hit)).toEqual(expect.arrayContaining(["kind", "ref", "snippet", "title"]));
    const symbol = await bareCall("hub_symbol", { project: "his", name: "M02_Prescription" });
    expect(symbol.isError).toBe(false);
    expect(symbol.data).toHaveProperty("symbol");
    expect(symbol.data).toHaveProperty("callers");
    expect(symbol.data).not.toHaveProperty("graph");
    const impact = await bareCall("hub_impact", { project: "his", target: "M02_Prescription" });
    expect(impact.isError).toBe(false);
    expect(impact.data.resolution).toBe("by-name");
    expect(impact.data.graph).toBe("absent");
    expect(keys(impact.data)).toEqual(expect.arrayContaining(["levels", "resolution", "target"]));
    const timelineAnswer = await bareCall("hub_timeline", { project: "his" });
    expect(timelineAnswer.isError).toBe(false);
    expect(keys(timelineAnswer.data)).toEqual(expect.arrayContaining(["commits", "submissions"]));
    const state = await bareCall("hub_state", { project: "his", repo: "his-server" });
    expect(state.isError).toBe(false);
    expect(state.data).toHaveProperty("notes");
    const file = await bareCall("hub_file", { project: "his", repo: "his-server", path: his.symbols.find((x) => x.name.includes("Prescription"))!.loc.file });
    expect(file.isError).toBe(false);
    expect(keys(file.data)).toEqual(expect.arrayContaining(["commits", "notes", "symbols"]));
    const got = await bareCall("hub_get", { ref: hit.ref });
    expect(got.isError).toBe(false);
    expect(got.data).toHaveProperty("text");
    expect(got.data).toHaveProperty("range");
    const noted = await bareCall("hub_note", {
      project: "his", repo: "his-server", branch: "main", commit: "abc123",
      refs: { files: ["src/a.cs"], symbols: [], features: ["M02F00720"], tickets: [] },
      sections: { doing: "d", done: "x", decisions: "y", abandoned: "z", pointers: "p", next: "n" },
    });
    expect(noted.isError).toBe(false);
    expect(keys(noted.data)).toEqual(["id", "redacted"]);
    const knowledge = await bareCall("hub_submit", { kind: "knowledge", project: "his", knowledge: { kind: "fact", title: "Quy ước cuối", body: "Nội dung ngắn." } });
    expect(knowledge.isError).toBe(false);
    expect(knowledge.data).toHaveProperty("key");
    const doc = await bareCall("hub_submit_document", { project: "his", filename: "spec.md", content: "# Đặc tả\n\nNội dung đặc tả ngắn." });
    expect(doc.isError).toBe(false);
    expect(keys(doc.data)).toEqual(expect.arrayContaining(["chunks", "id"]));
  });
});

describe("slice 4 fixes", () => {
  test("a note (hub_note, or a stray note object sent to hub) is logged as its size only, never the section text", async () => {
    db.run("DELETE FROM tool_log");
    const SECRET = "password=Sup3rS3cretVal9", DOING = "NOTEMARK-4b1e doing text";
    const note = {
      project: "his", repo: repoOf(), branch: "main", commit: commitOf(),
      refs: { files: ["src/a.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing: `${DOING} ${SECRET}`, done: "đã xong NOTEMARK-done", decisions: "", abandoned: "", pointers: "", next: "NOTEMARK-next" },
    };
    expect((await call("hub_note", note)).isError).toBe(false);
    expect((await call("hub", { mode: "note", note })).isError).toBe(true);
    const rows = db.query("SELECT tool, args_json FROM tool_log WHERE tool IN ('hub', 'hub_note')").all() as { tool: string; args_json: string }[];
    expect(rows.length).toBe(2);
    for (const row of rows) for (const m of ["NOTEMARK", "Sup3rS3cretVal9", "password", "đã xong"]) expect({ m, found: row.args_json.includes(m) }).toEqual({ m, found: false });
    const viaNote = JSON.parse(rows.find((r) => r.tool === "hub_note")!.args_json);
    expect(viaNote.sections).toEqual({ bytes: expect.any(Number) });
  });

  test("hub find with a repo file path returns the same notes and knowledge as hub_file", async () => {
    const repo = repoOf();
    const path = his.symbols.find((x) => x.name.includes("Prescription"))!.loc.file;
    const noted = await call("hub_note", {
      project: "his", repo, branch: "main", commit: commitOf(),
      refs: { files: [path], symbols: [], features: [], tickets: [] },
      sections: { doing: "sửa kê đơn", done: "", decisions: "", abandoned: "", pointers: "", next: "" },
    });
    expect(noted.isError).toBe(false);
    const kn = await call("hub_submit", { kind: "knowledge", project: "his", knowledge: { kind: "decision", title: "Giữ hàm Save cũ", body: "tránh: đổi chữ ký Save", refs: { files: [path] } } });
    expect(kn.isError).toBe(false);
    const viaFile = await call("hub_file", { project: "his", repo, path });
    const viaFind = await call("hub", { mode: "find", q: path, project: "his" });
    expect(viaFile.isError).toBe(false);
    expect(viaFind.isError).toBe(false);
    expect(viaFind.data.file).toEqual({ repo, path });
    expect(viaFind.data.notes.length).toBeGreaterThan(0);
    expect(viaFind.data.knowledge.length).toBeGreaterThan(0);
    expect(viaFind.data.notes).toEqual(viaFile.data.notes);
    expect(viaFind.data.knowledge).toEqual(viaFile.data.knowledge);
    expect(JSON.stringify(viaFind.data)).toContain("Giữ hàm Save cũ");
    expect(Object.keys(viaFind.data)).toEqual(expect.arrayContaining(["notes", "knowledge", "commits"]));
    expect(bytes(viaFind.data)).toBeLessThanOrEqual(MODE_BYTES.find);
    // a plain word still runs the normal find
    expect(hub({ mode: "find", q: "prescription" }).file).toBeUndefined();
  });

  test("recall by session id cuts each record text", () => {
    putRecords([rec({ text: "x".repeat(2000) })], "s-long");
    const id = (db.query("SELECT id FROM session WHERE agent_session = 's-long'").get() as { id: number }).id;
    const got = hub({ mode: "recall", q: String(id) });
    for (const r of got.records) if (r.text) expect(r.text.length).toBeLessThanOrEqual(310);
    expect(got.records.length).toBeGreaterThan(0);
  });
});
