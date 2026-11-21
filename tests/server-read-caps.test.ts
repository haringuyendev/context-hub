import { describe, expect, test } from "bun:test";
import type { Call, Endpoint, Symbol as Sym } from "../engine/types";
import { listFeatures, listProjects, search, timeline } from "../src/queries";
import { findFlows, type FlowAnswer } from "../src/queries/flows";
import { graphImpact, type GraphImpact } from "../src/queries/graph-impact";
import { MODE_BYTES } from "../src/hub-tool";
import { fileHistory } from "../src/queries/memory";
import { MAX_REPLY_BYTES, pageObject } from "../src/reply";
import { enrollRepo } from "../src/repos";
import { putKnowledge } from "../src/knowledge";
import type { AuthUser } from "../src/auth";
import { syntheticGraph, syntheticHub, type HubCall } from "./hub-synthetic";

const TARGET_ID = "Target.cs#Target.Run";
const BODY = "public void Run() { /* BODY-MARK */ }";
const target: Sym = {
  id: TARGET_ID, kind: "method", name: "Run", container: "Target", signature: "void Run()", body: BODY,
  attributes: [], loc: { file: "Target.cs", line: 7 },
};
const callerId = (i: number) => `Svc${i}.cs#Svc${i}.Call`;
const callers = (n: number): Sym[] => Array.from({ length: n }, (_, i) => ({
  id: callerId(i), kind: "method", name: "Call", container: `Svc${i}`, signature: `void Call()`, attributes: [], loc: { file: `Svc${i}.cs`, line: 3 },
}));
const callsTo = (n: number): Call[] => Array.from({ length: n }, (_, i) => ({ from: callerId(i), to: TARGET_ID, resolution: "by-name" }));
const endpointsOf = (n: number): Endpoint[] => Array.from({ length: n }, (_, i) => ({
  verb: "GET", route: `api/svc${i}`, controller: `Svc${i}`, method: "Call", feature: "M01F00001", loc: { file: `Svc${i}.cs`, line: 3 },
}));

const bytes = (text: string) => Buffer.byteLength(text, "utf8");

/** Every page of a call, following `more` until there is none. */
async function pagesOf(call: HubCall, name: string, args: object) {
  const pages: { data: any; text: string }[] = [];
  let next: { tool: string; args: object } | undefined = { tool: name, args };
  while (next && pages.length < 200) {
    const r = await call(next.tool, next.args);
    expect(r.isError).toBe(false);
    pages.push(r);
    next = r.data.more;
  }
  return pages;
}

describe("hub_symbol and hub_impact reply cap", () => {
  test("a symbol with 200 callers is answered in pages under 4096 bytes that cover each caller once", async () => {
    const { call } = syntheticHub({ index: { symbols: [target, ...callers(200)], calls: callsTo(200) } });
    const pages = await pagesOf(call, "hub_symbol", { project: "syn", name: "Target.Run" });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) {
      expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      expect(p.data.symbol.name).toBe("Run");
    }
    const ids = pages.flatMap((p) => p.data.callers.map((c: { id: string }) => c.id));
    expect(ids.length).toBe(200);
    expect(new Set(ids).size).toBe(200);
    for (const c of pages.flatMap((p) => p.data.callers)) {
      expect(typeof c.ref).toBe("string");
      expect(typeof c.at).toBe("string");
      expect(c.source).toBeUndefined();
    }
  });

  test("an ambiguous name with many candidates is paged and keeps reason \"ambiguous\" on each page", async () => {
    const dups: Sym[] = Array.from({ length: 120 }, (_, i) => ({
      id: `Dup${i}.cs#Dup${i}.Same`, kind: "method", name: "Same", container: `Dup${i}`, signature: "void Same()", attributes: [], loc: { file: `Dup${i}.cs`, line: 2 },
    }));
    const { call } = syntheticHub({ index: { symbols: dups } });
    const pages = await pagesOf(call, "hub_symbol", { project: "syn", name: "Same" });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) {
      expect(p.data.reason).toBe("ambiguous");
      expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    }
    const ids = pages.flatMap((p) => p.data.candidates.map((c: { id: string }) => c.id));
    expect(new Set(ids).size).toBe(120);
    expect(ids.length).toBe(120);
    expect(pages[0]!.data.candidates[0].ref).toBeTypeOf("string");
  });

  test("impact pages keep target and resolution and cover each level's symbols once", async () => {
    const { call } = syntheticHub({ index: { symbols: [target, ...callers(150)], calls: callsTo(150), endpoints: endpointsOf(150) } });
    const pages = await pagesOf(call, "hub_impact", { project: "syn", target: "Target.Run", depth: 1 });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) {
      expect(p.data.target).toBe("Target.Run");
      expect(p.data.resolution).toBe("by-name");
      expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      expect(p.data.levels.map((l: { depth: number }) => l.depth)).toEqual([0, 1]);
    }
    const at = (depth: number, key: string) => pages.flatMap((p) => p.data.levels[depth][key]);
    expect(at(0, "symbols").map((s: { id: string }) => s.id)).toEqual([TARGET_ID]);
    const ids = at(1, "symbols").map((s: { id: string }) => s.id);
    expect(ids.length).toBe(150);
    expect(new Set(ids).size).toBe(150);
    const routes = at(1, "endpoints").map((e: { route: string }) => e.route);
    expect(routes.length).toBe(150);
    expect(new Set(routes).size).toBe(150);
    for (const e of at(1, "endpoints")) {
      expect(e.ref).toBeTypeOf("string");
      expect(e.at).toBeTypeOf("string");
      expect(e.source).toBeUndefined();
    }
  });

  test("a small answer has no more key", async () => {
    const { call } = syntheticHub({ index: { symbols: [target, ...callers(3)], calls: callsTo(3) } });
    const s = await call("hub_symbol", { project: "syn", name: "Target.Run" });
    expect(s.data.more).toBeUndefined();
    expect(s.data.callers).toHaveLength(3);
    const i = await call("hub_impact", { project: "syn", target: "Target.Run", depth: 1 });
    expect(i.data.more).toBeUndefined();
    expect(i.data.levels[1].symbols).toHaveLength(3);
  });

  test("the symbol body is fetched with hub_get by its ref", async () => {
    const { call } = syntheticHub({ index: { symbols: [target] } });
    const s = await call("hub_symbol", { project: "syn", name: "Target.Run" });
    expect(s.text).not.toContain("BODY-MARK");
    expect(s.data.source).toBeUndefined();
    expect(s.data.symbol.source).toBeUndefined();
    const got = await call("hub_get", { ref: s.data.symbol.ref });
    expect(got.isError).toBe(false);
    expect(got.data.text).toContain("BODY-MARK");
  });
});

const NOTE_REFS = { files: ["Big.cs"], symbols: [], features: [], tickets: [] };
const longNote = (tag: string, size: number, fill = "x") => ({
  project: "syn", repo: "synthetic", branch: "main", commit: "c1", session_id: `s-${tag}`, refs: NOTE_REFS,
  sections: { doing: `${tag} ` + fill.repeat(size), done: "d", decisions: "d", abandoned: "a", pointers: "p", next: "n" },
});
const bigFileSymbols = (n: number): Sym[] => Array.from({ length: n }, (_, i) => ({
  id: `Big.cs#Big.Member${i}`, kind: "method", name: `Member${i}`, container: "Big", signature: `void Member${i}()`, attributes: [], loc: { file: "Big.cs", line: i + 1 },
}));

describe("hub_timeline, hub_state and hub_file reply cap", () => {
  test("a small state is byte-for-byte what GET /api/state returns", async () => {
    const { call, app, token } = syntheticHub();
    await call("hub_note", longNote("a", 20));
    const viaMcp = await call("hub_state", { project: "syn", repo: "synthetic", branch: "main" });
    const http = await app.fetch(new Request("http://hub/api/state?project=syn&repo=synthetic&branch=main", { headers: { authorization: `Bearer ${token}` } }));
    expect(viaMcp.text).toBe(await http.text());
    expect(viaMcp.data.more).toBeUndefined();
  });

  test("a state with three long notes comes in pages and no note is cut unless it alone exceeds the cap", async () => {
    const { call } = syntheticHub();
    for (const t of ["a", "b", "c"]) await call("hub_note", longNote(t, 1500));
    const pages = await pagesOf(call, "hub_state", { project: "syn", repo: "synthetic", branch: "main" });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) {
      expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      expect(p.data.truncated).toBeUndefined();
      expect(p.data.repo).toBe("synthetic");
    }
    const notes = pages.flatMap((p) => p.data.notes);
    expect(notes).toHaveLength(3);
    expect(new Set(notes.map((n: { id: number }) => n.id)).size).toBe(3);
    for (const n of notes) expect(n.sections.doing.length).toBeGreaterThan(1500);
  });

  test("one note larger than the cap comes alone, marked truncated", async () => {
    const { call } = syntheticHub();
    await call("hub_note", longNote("huge", 1900, "ế"));
    const r = await call("hub_state", { project: "syn", repo: "synthetic", branch: "main" });
    expect(bytes(r.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(r.data.truncated).toBe(true);
    expect(r.data.notes).toHaveLength(1);
    expect(r.data.notes[0].sections.doing.startsWith("huge ế")).toBe(true);
  });

  test("a timeline cursor continues from submissions into commits without repeating", async () => {
    const commits = Array.from({ length: 40 }, (_, i) => ({
      hash: `h${String(i).padStart(3, "0")}`, date: `2026-10-${String((i % 28) + 1).padStart(2, "0")}T00:00:00Z`, author: "An",
      message: `commit message number ${i} with some padding text`, features: [], jira: [], files: ["Big.cs"],
    }));
    const { call } = syntheticHub({ index: { commits } });
    for (let i = 0; i < 30; i++) await call("hub_note", { ...longNote(`n${i}`, 60), session_id: `sess-${i}` });
    const pages = await pagesOf(call, "hub_timeline", { project: "syn" });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    const subs = pages.flatMap((p) => p.data.submissions.map((s: { id: number }) => s.id));
    const hashes = pages.flatMap((p) => p.data.commits.map((c: { hash: string }) => c.hash));
    expect(subs.length).toBe(31); // 30 notes and the code index
    expect(new Set(subs).size).toBe(subs.length);
    expect(hashes.length).toBe(40);
    expect(new Set(hashes).size).toBe(40);
    expect(pages.some((p) => p.data.submissions.length > 0 && p.data.commits.length > 0)).toBe(true);
  });

  test("hub_file pages its commits and symbols", async () => {
    const commits = Array.from({ length: 10 }, (_, i) => ({
      hash: `f${i}`, date: `2026-10-0${i}T00:00:00Z`, author: "An", message: "m".repeat(200), features: [], jira: [], files: ["Big.cs"],
    }));
    const { call } = syntheticHub({ index: { commits, symbols: bigFileSymbols(150) } });
    const pages = await pagesOf(call, "hub_file", { project: "syn", repo: "synthetic", path: "Big.cs" });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) {
      expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      expect(p.data.path).toBe("Big.cs");
    }
    expect(pages.flatMap((p) => p.data.commits)).toHaveLength(10);
    const names = pages.flatMap((p) => p.data.symbols.map((s: { name: string }) => s.name));
    expect(names).toHaveLength(150);
    expect(new Set(names).size).toBe(150);
  });

  test("every page of the three tools is at most 4096 bytes", async () => {
    const { call } = syntheticHub({ index: { symbols: bigFileSymbols(200) } });
    for (let i = 0; i < 40; i++) await call("hub_note", { ...longNote(`e${i}`, 1900), session_id: `e-${i}` });
    const runs = [
      ["hub_timeline", { project: "syn" }],
      ["hub_state", { project: "syn", repo: "synthetic", branch: "main" }],
      ["hub_file", { project: "syn", repo: "synthetic", path: "Big.cs" }],
    ] as const;
    for (const [name, args] of runs) {
      const pages = await pagesOf(call, name, args);
      expect(pages.length).toBeGreaterThan(1);
      for (const p of pages) expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    }
  });
});

// ---- Cross-tool checks on one large hub (Task 17) ----

const OLD_TOOLS = [
  "hub_projects", "hub_features", "hub_search", "hub_feature", "hub_symbol", "hub_impact", "hub_timeline", "hub_get", "hub_state", "hub_file",
  "hub_note", "hub_submit", "hub_submit_document",
];
const WRITING_TOOLS = ["hub_note", "hub_submit", "hub_submit_document"];
const LONG_BODY_FILE = "Long.cs";
const LONG_BODY = Array.from({ length: 300 }, (_, i) => `    var line${i} = Compute(${i}); // LONGBODY-LINE-${i}`).join("\n");
const longSymbols: Sym[] = [
  { id: "Long.cs#Long.Body", kind: "method", name: "Body", container: "Long", signature: "void Body()", body: LONG_BODY, attributes: [], loc: { file: LONG_BODY_FILE, line: 1 } },
  { id: "Wide.cs#Wide.Line", kind: "method", name: "Line", container: "Wide", signature: "void Line()", body: "w".repeat(9000), attributes: [], loc: { file: "Wide.cs", line: 1 } },
];
const docs = Array.from({ length: 60 }, (_, i) => ({
  file: `docs/spec${i}.md`, heading: `Kê đơn thuốc phần ${i}`, text: `Quy trình kê đơn thuốc ngoại trú bước ${i}. ` + "Bác sĩ chọn thuốc và liều dùng. ".repeat(20),
  features: ["M01F00001"], loc: { file: `docs/spec${i}.md`, line: 1 },
}));
const hubCommits = Array.from({ length: 60 }, (_, i) => ({
  hash: `c${String(i).padStart(3, "0")}`, date: `2026-10-${String((i % 28) + 1).padStart(2, "0")}T00:00:00Z`, author: "An",
  message: `commit ${i} kê đơn ${"m".repeat(120)}`, features: ["M01F00001"], jira: [], files: ["Big.cs"],
}));

let largeHub: Promise<ReturnType<typeof syntheticHub>> | undefined;
/** Many features, repos, branches, projects, notes, a symbol with 150 callers and 150 endpoints: every list is longer than one page. */
function large() {
  largeHub ??= (async () => {
    const hub = syntheticHub({
      features: 120, endpointsPerFeature: 2, repos: 1, branchesPerRepo: 25,
      index: {
        symbols: [target, ...callers(150), ...bigFileSymbols(80), ...longSymbols], calls: callsTo(150),
        endpoints: endpointsOf(150), docs, commits: hubCommits,
        features: Array.from({ length: 120 }, (_, i) => ({ code: `M01F${String(i + 1).padStart(5, "0")}`, module: "M01", name: `Tính năng kê đơn ${i + 1}`, files: [`F${i + 1}.cs`] })),
      },
    });
    for (let p = 0; p < 150; p++) hub.db.run("INSERT INTO projects(slug, name, default_branch) VALUES (?, ?, 'main')", [`proj-${String(p).padStart(3, "0")}`, `Dự án số ${p}`]);
    for (let i = 0; i < 12; i++) await hub.call("hub_note", { ...longNote(`big${i}`, 1500), session_id: `big-${i}` });
    return hub;
  })();
  return largeHub;
}

/** Every item a chain of pages returns, from all the lists the tool pages (`keys`), or the items themselves for a plain list. */
const itemsOf = (data: any, keys: string[]): unknown[] =>
  keys.length === 0 ? (Array.isArray(data) ? data : data.items) : keys.flatMap((k) => (k.includes(".") ? k.split(".").reduce((v, p) => v[p], data) : data[k]));

type ListCase = { name: string; args: object; keys: string[]; expected?: (hub: Awaited<ReturnType<typeof large>>) => number };
const LIST_CASES: ListCase[] = [
  { name: "hub_projects", args: {}, keys: [], expected: (h) => listProjects(h.db).length },
  { name: "hub_projects", args: { repo: "synthetic" }, keys: [] },
  { name: "hub_features", args: { project: "syn" }, keys: [], expected: (h) => (listFeatures(h.db, "syn", {}) as unknown[]).length },
  { name: "hub_search", args: { project: "syn", query: "kê đơn thuốc" }, keys: [] },
  { name: "hub_feature", args: { project: "syn", code: "M01F00001" }, keys: ["endpoints"] },
  { name: "hub_feature", args: { project: "syn", code: "M01F00001", section: "docs" }, keys: [] },
  { name: "hub_symbol", args: { project: "syn", name: "Target.Run" }, keys: ["callers"], expected: () => 150 },
  { name: "hub_timeline", args: { project: "syn" }, keys: ["submissions", "commits"] },
  { name: "hub_state", args: { project: "syn", repo: "synthetic", branch: "main" }, keys: ["notes"], expected: () => 3 },
  { name: "hub_file", args: { project: "syn", repo: "synthetic", path: "Big.cs" }, keys: ["commits", "symbols"], expected: (h) => { const v = fileHistory(h.db, "syn", "synthetic", "Big.cs") as { commits: unknown[]; symbols: unknown[] }; return v.commits.length + v.symbols.length; } },
];

describe("every read tool on a large hub", () => {
  test("every read tool on a large synthetic hub answers within 4096 bytes, first page and following pages", async () => {
    const hub = await large();
    const cases: [string, object][] = [
      ...LIST_CASES.map((c): [string, object] => [c.name, c.args]),
      ["hub_impact", { project: "syn", target: "Target.Run", depth: 2 }],
      ["hub_symbol", { project: "syn", name: "Big.Member1" }],
    ];
    for (const [name, args] of cases) {
      const pages = await pagesOf(hub.call, name, args);
      expect({ name, pages: pages.length }).not.toEqual({ name, pages: 0 });
      for (const p of pages) expect({ name, size: bytes(p.text) <= MAX_REPLY_BYTES }).toEqual({ name, size: true });
    }
    // hub_get: a symbol body of 300 lines and a single 9000-byte line
    for (const symbolName of ["Long.Body", "Wide.Line"]) {
      const sym = await hub.call("hub_symbol", { project: "syn", name: symbolName });
      const pages = await pagesOf(hub.call, "hub_get", { ref: sym.data.symbol.ref });
      expect(pages.length).toBeGreaterThanOrEqual(symbolName === "Long.Body" ? 2 : 1);
      for (const p of pages) expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    }
    // an unknown reference answers small too
    const missing = await hub.call("hub_get", { ref: "c.1.0.AAAA" });
    expect(bytes(missing.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
  });

  for (const c of LIST_CASES) {
    test(`following more from the first page to the last visits every item once: ${c.name} ${JSON.stringify(c.args)}`, async () => {
      const hub = await large();
      const pages = await pagesOf(hub.call, c.name, c.args);
      const items = pages.flatMap((p) => itemsOf(p.data, c.keys));
      const keys = items.map((i) => JSON.stringify(i));
      expect(new Set(keys).size).toBe(keys.length);
      expect(items.length).toBeGreaterThan(0);
      if (c.expected) expect(items.length).toBe(c.expected(hub));
      // each page but the last carries more, the last does not
      pages.forEach((p, i) => expect(p.data.more === undefined).toBe(i === pages.length - 1));
    });
  }

  test("hub_get from page one to the last line returns the body once, line by line", async () => {
    const hub = await large();
    const sym = await hub.call("hub_symbol", { project: "syn", name: "Long.Body" });
    const pages = await pagesOf(hub.call, "hub_get", { ref: sym.data.symbol.ref });
    expect(pages.length).toBeGreaterThan(1);
    expect(pages.map((p) => p.data.text).join("\n")).toBe(LONG_BODY);
    let next = 1;
    for (const p of pages) {
      expect(p.data.range.from_line).toBe(next);
      next = p.data.range.to_line + 1;
    }
    expect(next).toBe(301);
  });

  test("the tool log stores sizes, not the cursor or ref contents beyond their bytes", async () => {
    const hub = await large();
    hub.db.run("DELETE FROM tool_log");
    const sym = await hub.call("hub_symbol", { project: "syn", name: "Long.Body" });
    const sent: { tool: string; args: Record<string, unknown> }[] = [{ tool: "hub_symbol", args: { project: "syn", name: "Long.Body" } }];
    let next: { tool: string; args: any } | undefined = { tool: "hub_get", args: { ref: sym.data.symbol.ref } };
    while (next) {
      sent.push(next);
      next = (await hub.call(next.tool, next.args)).data.more;
    }
    await hub.call("hub_note", { ...longNote("SECRET-NOTE-TEXT", 400), session_id: "log-check" });
    const rows = hub.db.query("SELECT tool, args_json FROM tool_log ORDER BY id").all() as { tool: string; args_json: string }[];
    expect(rows.length).toBe(sent.length + 1);
    sent.forEach((s, i) => {
      expect(rows[i]!.tool).toBe(s.tool);
      expect(JSON.parse(rows[i]!.args_json)).toEqual(s.args); // exactly what the caller sent: no part of the reply
      expect(bytes(rows[i]!.args_json)).toBeLessThan(1024);
    });
    const all = rows.map((r) => r.args_json).join("\n");
    expect(all).not.toContain("LONGBODY-LINE");
    expect(all).not.toContain("SECRET-NOTE-TEXT");
    expect(JSON.parse(rows.at(-1)!.args_json).sections).toEqual({ bytes: expect.any(Number) });
  });

  test("every read tool is still marked read-only and the 13 old tools are present", async () => {
    const { app, token } = await large();
    const res = await app.fetch(new Request("http://hub/mcp", {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
    }));
    const list = ((await res.json()) as { result: { tools: { name: string; annotations?: { readOnlyHint?: boolean; openWorldHint?: boolean } }[] } }).result.tools;
    const names = list.map((t) => t.name);
    for (const name of OLD_TOOLS) expect(names).toContain(name);
    for (const t of list.filter((x) => OLD_TOOLS.includes(x.name))) {
      expect({ name: t.name, readOnly: t.annotations?.readOnlyHint }).toEqual({ name: t.name, readOnly: !WRITING_TOOLS.includes(t.name) });
      expect(t.annotations?.openWorldHint).toBe(false);
    }
  });
});

describe("hub_get with almost no room left", () => {
  test("a source whose head leaves no room for text still answers promptly", async () => {
    const hugeFile = `${"d".repeat(60)}/`.repeat(70) + "Huge.cs"; // ~4.3 KB path: meta alone passes the cap
    const body = Array.from({ length: 40 }, (_, i) => `line ${i} ${"x".repeat(80)}`).join("\n");
    const hub = syntheticHub({
      index: { symbols: [{ id: `${hugeFile}#Huge.Run`, kind: "method", name: "Run", container: "Huge", signature: "void Run()", body, attributes: [], loc: { file: hugeFile, line: 1 } }] },
    });
    const submission = hub.db.query("SELECT id FROM submissions ORDER BY id LIMIT 1").get() as { id: number };
    const r = await hub.call("hub_get", { source: { submission_id: submission.id, file: hugeFile, line: 1, kind: "code" } });
    expect(r.isError).toBe(false);
    expect(r.data.range.from_line).toBe(1);
    expect(r.data.truncated).toBe(true);
    expect(r.data.text).toBe("");
  });
});

describe("hub_feature summary and hub_get versions stay within the cap", () => {
  function hubWithKnowledgeNames(opts: Parameters<typeof syntheticHub>[0]) {
    const hub = syntheticHub(opts);
    const dev = hub.db.query("SELECT id, name, role FROM users WHERE name = 'dev1'").get() as AuthUser;
    enrollRepo(hub.db, dev, {
      project: "syn", repo: "synthetic", origin: "git@example.com:org/synthetic.git", conventions: "generic",
      default_branch: "main", exclude: [], feature_regex: "",
    });
    return { ...hub, dev };
  }

  test("a feature with 100 names and 100 branches is summarised under 4096 bytes and its endpoints are still reachable", async () => {
    const hub = hubWithKnowledgeNames({ features: 1, endpointsPerFeature: 17, branchesPerRepo: 100 });
    for (let i = 0; i < 100; i++) {
      putKnowledge(hub.db, hub.dataDir, hub.dev, {
        project: "syn", repo: "synthetic", kind: "fact", title: `Tên gọi thứ ${i} của tính năng kê đơn thuốc ngoại trú`, body: "b", key: `ten-${i}`,
        refs: { features: ["M01F00001"] },
      });
    }
    const pages = await pagesOf(hub.call, "hub_feature", { project: "syn", code: "M01F00001" });
    for (const p of pages) expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    const first = pages[0].data;
    expect(first.feature.names).toHaveLength(5);
    expect(first.feature.names[4]).toContain("thứ 99 ");
    expect(first.feature.names_total).toBe(100);
    expect(first.repos[0].other_branches).toHaveLength(5);
    expect(first.repos[0].other_branches_total).toBe(99);
    expect(pages.flatMap((p) => p.data.endpoints)).toHaveLength(17);
  });

  test("a small feature carries no names_total or other_branches_total", async () => {
    const { call } = syntheticHub({ features: 1, endpointsPerFeature: 2 });
    const r = await call("hub_feature", { project: "syn", code: "M01F00001" });
    expect(r.data.feature.names_total).toBeUndefined();
    expect(r.data.repos[0].other_branches_total).toBeUndefined();
  });

  test("pageObject shrinks a base that leaves no room instead of overflowing", () => {
    const out = pageObject({ title: "x".repeat(6000) }, { rows: [{ n: 1 }, { n: 2 }] }, { tool: "t", args: {} });
    expect(bytes(JSON.stringify(out))).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect((out as any).truncated).toBe(true);
  });

  test("hub_get on a knowledge item with 60 versions answers under 4096 bytes with the newest 10 and versions_total", async () => {
    const hub = hubWithKnowledgeNames({ features: 1 });
    for (let v = 1; v <= 60; v++) {
      putKnowledge(hub.db, hub.dataDir, hub.dev, {
        project: "syn", repo: "synthetic", kind: "decision", title: "Dùng PostgreSQL", body: `bản ${v}`, key: "dung-postgres", refs: {},
      });
    }
    const sub = hub.db.query("SELECT id FROM submissions WHERE kind = 'knowledge' ORDER BY id DESC LIMIT 1").get() as { id: number };
    const r = await hub.call("hub_get", { source: { submission_id: sub.id, file: "dung-postgres", kind: "knowledge" } });
    expect(r.isError).toBe(false);
    expect(bytes(r.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(r.data.versions.map((x: { version: number }) => x.version)).toEqual(Array.from({ length: 10 }, (_, i) => 51 + i));
    expect(r.data.versions_total).toBe(60);
  });

  test("a hub_search query over 500 characters is refused naming the field", async () => {
    const { call } = syntheticHub({ features: 2 });
    const r = await call("hub_search", { query: "q".repeat(501), project: "syn" });
    expect(r.isError).toBe(true);
    expect(r.text).toContain("invalid_field:query");
    expect((await call("hub_search", { query: "q".repeat(500), project: "syn" })).isError).toBe(false);
  });

  test("a hub_features query of 5000 characters pages under 4096 bytes with a short query in more.args", async () => {
    const { call } = syntheticHub({ features: 300 });
    const query = `action1${" action1".repeat(1000)}`; // the same word, so the keyword search sees one term
    const pages = await pagesOf(call, "hub_features", { project: "syn", query });
    expect(pages.length).toBeGreaterThan(1);
    for (const p of pages) expect(bytes(p.text)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(bytes(JSON.stringify(pages[0].data.more.args.query))).toBeLessThanOrEqual(502);
  });
});

// ---- Task 41: every mode of the `hub` tool on one large hub that has a graph and session records ----
const MARK_RECORDS = 20;
let graphedHub: ReturnType<typeof syntheticHub> | undefined;
function graphed() {
  graphedHub ??= (() => {
    const hub = syntheticHub({
      features: 60, endpointsPerFeature: 2,
      index: {
        symbols: [target, ...callers(150), ...longSymbols], calls: callsTo(150), endpoints: endpointsOf(100), docs, commits: hubCommits,
        features: Array.from({ length: 60 }, (_, i) => ({ code: `M01F${String(i + 1).padStart(5, "0")}`, module: "M01", name: `Tính năng kê đơn ${i + 1}`, files: [`F${i + 1}.cs`] })),
        graph: syntheticGraph(150, 120),
      },
      sessions: {
        sessions: 2, recordsPerSession: 120,
        text: (s, i) => `bản ghi ${s}.${i} ${s === 0 && i < MARK_RECORDS ? "ZEBRAMARK " : ""}${"nội dung dài ".repeat(s === 0 && i < MARK_RECORDS ? 40 : 10)}`,
      },
    });
    return hub;
  })();
  return graphedHub;
}

const HUB_MODE_BYTES = { find: 4096, symbol: 4096, impact: 4096, changes: 4096, recall: 8192, get: 8192, feature: 4096, overview: 4096 } as const;

describe("hub tool on a large hub with a graph and session records", () => {
  test("every mode of hub answers within its byte cap on a large synthetic hub", async () => {
    const hub = graphed();
    expect((hub.db.query("SELECT count(*) AS n FROM g_symbol").get() as { n: number }).n).toBeGreaterThan(100);
    expect((hub.db.query("SELECT count(*) AS n FROM session_record").get() as { n: number }).n).toBe(240);
    const sym = await hub.call("hub_symbol", { project: "syn", name: "Long.Body" });
    const calls: [keyof typeof HUB_MODE_BYTES, object][] = [
      ["find", { mode: "find", q: "kê đơn thuốc", project: "syn" }],
      ["symbol", { mode: "symbol", q: "Target.Run", project: "syn" }],
      ["impact", { mode: "impact", q: "Target.Run", project: "syn", head: "c1" }],
      ["changes", { mode: "changes", project: "syn" }],
      ["recall", { mode: "recall", q: "1" }],
      ["recall", { mode: "recall", q: "ZEBRAMARK", project: "syn", repo: "synthetic" }],
      ["get", { mode: "get", ref: sym.data.symbol.ref }],
      ["feature", { mode: "feature", q: "M01F00001", project: "syn" }],
      ["overview", { mode: "overview", q: "Target.Run", project: "syn", head: "c1" }],
      ["overview", { mode: "overview", q: "Target.cs", project: "syn" }],
    ];
    for (const [mode, args] of calls) {
      let next: { tool: string; args: object } | undefined = { tool: "hub", args };
      let pages = 0;
      while (next && pages < 100) {
        const r = await hub.call(next.tool, next.args);
        expect({ mode, error: r.isError ? r.text : undefined }).toEqual({ mode, error: undefined });
        expect({ mode, page: pages, ok: bytes(r.text) <= HUB_MODE_BYTES[mode] }).toEqual({ mode, page: pages, ok: true });
        pages++;
        next = r.data.more;
      }
      expect(pages).toBeGreaterThan(0);
    }
    // the caps are the ones the tool declares
    expect(MODE_BYTES).toEqual(HUB_MODE_BYTES);
  });

  test("a file-mode overview call has p95 under 1000 ms over 10 calls on the large hub", async () => {
    const hub = graphed();
    for (const q of ["Target.cs", "Big.cs"]) {
      const times: number[] = [];
      for (let i = 0; i < 10; i++) {
        const t0 = performance.now();
        const r = await hub.call("hub", { mode: "overview", q, project: "syn", head: "c1" });
        times.push(performance.now() - t0);
        expect(r.isError).toBe(false);
        expect(r.data.target.kind).toBe("file");
      }
      times.sort((a, b) => a - b);
      expect(times[Math.ceil(times.length * 0.95) - 1]!).toBeLessThan(1000);
    }
  });

  test("feature and symbol overview have p95 under 1000 ms over 20 calls on the large hub", async () => {
    const hub = graphed();
    for (const [what, q, kind] of [["feature", "M01F00001", undefined], ["overview", "Target.Run", "symbol"]] as const) {
      const times: number[] = [];
      for (let i = 0; i < 20; i++) {
        const t0 = performance.now();
        const r = await hub.call("hub", { mode: what, q, project: "syn", head: "c1" });
        times.push(performance.now() - t0);
        expect(r.isError).toBe(false);
        if (kind) expect(r.data.target.kind).toBe(kind);
        else expect((r.data.endpoints?.length ?? 0) + (r.data.files?.length ?? 0)).toBeGreaterThan(0);
      }
      times.sort((a, b) => a - b);
      expect(times[Math.ceil(times.length * 0.95) - 1]!).toBeLessThan(1000);
    }
  });

  test("mode feature on a feature with 130 endpoints and distinct handlers has p95 under 1000 ms and a complete callee list", async () => {
    const mk = (id: string, container: string, name: string): Sym => ({ id, kind: "method", name, container, signature: `void ${name}()`, attributes: [], loc: { file: `${container}.cs`, line: 1 } });
    const actions = Array.from({ length: 130 }, (_, i) => mk(`A.cs#Action${i + 1}`, "M01F00001Controller", `Action${i + 1}`));
    const callees = Array.from({ length: 130 }, (_, i) => [mk(`S${i}a.cs#Run`, `Sa${i}`, "Run"), mk(`S${i}b.cs#Run`, `Sb${i}`, "Run")]).flat();
    const hub = syntheticHub({
      features: 1, endpointsPerFeature: 130,
      index: {
        symbols: [...actions, ...callees],
        calls: actions.flatMap((a, i) => [{ from: a.id, to: `S${i}a.cs#Run`, resolution: "by-name" }, { from: a.id, to: `S${i}b.cs#Run`, resolution: "by-name" }]) as Call[],
      },
    });
    const times: number[] = [];
    for (let i = 0; i < 10; i++) {
      const t0 = performance.now();
      const r = await hub.call("hub", { mode: "feature", q: "M01F00001", project: "syn" });
      times.push(performance.now() - t0);
      expect(r.isError).toBe(false);
    }
    times.sort((x, y) => x - y);
    expect(times[Math.ceil(times.length * 0.95) - 1]!).toBeLessThan(1000);
    const seen: string[] = [];
    let next: { tool: string; args: object } | undefined = { tool: "hub", args: { mode: "feature", q: "M01F00001", project: "syn" } };
    for (let pages = 0; next && pages < 200; pages++) {
      const r: { data: any } = await hub.call(next.tool, next.args);
      seen.push(...r.data.callees.map((c: any) => c.name));
      next = r.data.more;
    }
    expect(seen.length).toBe(260);
    expect(new Set(seen).size).toBe(260);
  });

  test("following more visits every item once for each paged mode", async () => {
    const hub = graphed();
    const pagesOfHub = async (args: object) => {
      const pages: any[] = [];
      let next: { tool: string; args: object } | undefined = { tool: "hub", args };
      while (next && pages.length < 200) {
        const r = await hub.call(next.tool, next.args);
        expect(r.isError).toBe(false);
        pages.push(r.data);
        next = r.data.more;
      }
      return pages;
    };
    const once = (items: unknown[], expected: number, what: string) => {
      const keys = items.map((i) => JSON.stringify(i));
      expect({ what, unique: new Set(keys).size, total: keys.length }).toEqual({ what, unique: expected, total: expected });
    };

    // find: flows, features, hits and symbols together
    const q = "kê đơn thuốc";
    const flows = findFlows(hub.db, "syn", q, { maxBytes: Number.MAX_SAFE_INTEGER }) as FlowAnswer;
    const listed = listFeatures(hub.db, "syn", { query: q }) as unknown[];
    const found = (search(hub.db, q, { project: "syn", limit: 10 }) as { kind: string }[]).filter((h) => h.kind !== "feature");
    const find = await pagesOf2(await pagesOfHub({ mode: "find", q, project: "syn" }), ["items"]);
    expect(find.pages).toBeGreaterThan(1);
    once(find.items, flows.flows.length + flows.symbols.length + listed.length + found.length, "find");

    // symbol: callers, callees, notes
    const symbol = await pagesOf2(await pagesOfHub({ mode: "symbol", q: "Target.Run", project: "syn" }), ["callers", "callees", "notes"]);
    expect(symbol.pages).toBeGreaterThan(1);
    once(symbol.items, 150, "symbol");

    // impact: the symbols of every level, routes, cross_repo, flows, modules
    const g = graphImpact(hub.db, "syn", "Target.Run", { head: "c1" }) as GraphImpact;
    const wantImpact = g.levels.reduce((n, l) => n + l.symbols.length, 0) + g.routes.length + g.cross_repo.length + g.flows.length + g.modules.length;
    const impactPages = await pagesOfHub({ mode: "impact", q: "Target.Run", project: "syn", head: "c1" });
    const impactItems = impactPages.flatMap((p) => [
      ...p.levels.flatMap((l: { symbols: unknown[] }) => l.symbols), ...p.routes ?? [], ...p.cross_repo ?? [], ...p.flows ?? [], ...p.modules ?? [],
    ]);
    expect(impactPages.length).toBeGreaterThan(1);
    once(impactItems, wantImpact, "impact");

    // changes: submissions and commits
    const tl = timeline(hub.db, "syn", {}) as { submissions: unknown[]; commits: unknown[] };
    const changes = await pagesOf2(await pagesOfHub({ mode: "changes", project: "syn" }), ["submissions", "commits"]);
    expect(changes.pages).toBeGreaterThan(1);
    once(changes.items, tl.submissions.length + tl.commits.length, "changes");

    // recall: the records of session 1, and the hits of a text search
    const rows = (hub.db.query("SELECT seq FROM session_record WHERE session_id = 1 ORDER BY id").all() as { seq: number }[]).length;
    const recs = await pagesOf2(await pagesOfHub({ mode: "recall", q: "1" }), ["records"]);
    expect(recs.pages).toBeGreaterThan(1);
    once(recs.items, rows, "recall records");
    expect(new Set(recs.items.map((r: any) => r.seq)).size).toBe(rows);
    const hits = await pagesOf2(await pagesOfHub({ mode: "recall", q: "ZEBRAMARK", project: "syn", repo: "synthetic" }), ["hits"]);
    expect(hits.pages).toBeGreaterThan(1);
    once(hits.items, MARK_RECORDS, "recall hits");

    // get: the lines of one body, once each
    const sym = await hub.call("hub_symbol", { project: "syn", name: "Long.Body" });
    const get = await pagesOfHub({ mode: "get", ref: sym.data.symbol.ref });
    expect(get.length).toBeGreaterThan(1);
    expect(get.map((p) => p.text).join("\n")).toBe(LONG_BODY);
  });

  function pagesOf2(pages: any[], keys: string[]) {
    return { pages: pages.length, items: pages.flatMap((p) => keys.flatMap((k) => p[k] ?? [])) };
  }
});
