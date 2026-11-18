import { describe, expect, test } from "bun:test";
import type { Call, Endpoint, Symbol as Sym } from "../engine/types";
import { MAX_REPLY_BYTES } from "../src/reply";
import { syntheticHub, type HubCall } from "./hub-synthetic";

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
