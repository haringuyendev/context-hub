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
