import { beforeAll, describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { initParser, parseCSharp, type ParseResult } from "../engine/csharp.ts";
import { diEdges } from "../engine/graph/di.ts";
import { entityGraph } from "../engine/graph/entities.ts";
import { ENTRY_EXTRACTORS, routeEdges } from "../engine/graph/entry.ts";
import { computeFlows, moduleOf, type FlowInput } from "../engine/graph/flows.ts";
import { mediatrEdges } from "../engine/graph/mediatr.ts";
import { resolveEdges } from "../engine/graph/resolve.ts";
import type { EntryCtx } from "../engine/graph/route-path.ts";
import type { GEdge, GRoute, GSymbol } from "../engine/graph/types.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");

beforeAll(async () => {
  await initParser();
});

function listFiles(root: string, dir = root): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) out.push(...listFiles(root, full));
    else out.push(relative(root, full));
  }
  return out.sort();
}

/** The real chain on a C# repo: parsers, resolveEdges, entry extractors, DI and entities. */
function realGraph(root: string): FlowInput & { symbols: GSymbol[]; edges: GEdge[] } {
  const sources = Object.fromEntries(
    listFiles(root).filter((f) => f.endsWith(".cs")).map((f) => [f, readFileSync(join(root, f), "utf8")]),
  );
  const parsed = new Map<string, ParseResult>();
  const symbols: GSymbol[] = [];
  const supertypes = new Map<string, string[]>();
  const usings = new Map<string, string[]>();
  const rawCalls: ParseResult["rawCalls"] = [];
  for (const [file, text] of Object.entries(sources)) {
    const result = parseCSharp(file, text, { receivers: true });
    parsed.set(file, result);
    rawCalls.push(...result.rawCalls);
    const module = /namespace\s+([\w.]+)/.exec(text)?.[1] ?? dirname(file);
    usings.set(file, [...text.matchAll(/^\s*using\s+([\w.]+)\s*;/gm)].map((m) => m[1]!));
    for (const s of result.symbols) {
      const qualified = s.container ? `${s.container}.${s.name}` : s.name;
      symbols.push({ id: s.id, kind: s.kind, name: s.name, qualified, file, line: s.loc.line, end_line: s.loc.end_line ?? s.loc.line, module });
      if (s.kind === "class" || s.kind === "interface") {
        const base = /:\s*([^{]+)$/.exec(s.signature)?.[1];
        if (base) supertypes.set(s.id, base.split(",").map((b) => b.trim().replace(/<.*$/, "")));
      }
    }
  }
  const ctx: EntryCtx = { symbols, parsed, files: Object.keys(sources), read: (f) => sources[f] ?? "", cfg: loadConfig(HIS) };
  const routes: GRoute[] = [];
  for (const e of ENTRY_EXTRACTORS) if (e.detect(ctx.files!, ctx.read)) routes.push(...e.routes(ctx));
  const calls = resolveEdges({ symbols, rawCalls, imports: [], usings, supertypes });
  const { entities, edges: entityEdges } = entityGraph(ctx);
  const edges = [...calls.edges, ...mediatrEdges({ symbols, rawCalls, read: (f) => sources[f] ?? "" }), ...routeEdges(routes), ...diEdges(ctx), ...entityEdges];
  return { symbols, edges, routes, entities, rawCalls };
}

const sym = (name: string, kind: GSymbol["kind"] = "function", file = "f.ts"): GSymbol => ({
  id: `${file}#${name}`, kind, name, qualified: name, file, line: 1, end_line: 1, module: dirname(file),
});
const id = (name: string, file = "f.ts"): string => `${file}#${name}`;
const call = (a: string, b: string, confidence: GEdge["confidence"] = "high"): GEdge => ({
  src: id(a), dst: id(b), kind: "calls", confidence, reason: confidence === "high" ? "same-file" : "name-unique-guess",
});
const names = (steps: string[]): string[] => steps.map((s) => s.split("#")[1]!);

/** Symbols named in the edges, plus a route for each entry given. */
function graphOf(edges: GEdge[], entries: string[] = [], extra: Partial<FlowInput> = {}): FlowInput {
  const all = new Set<string>(entries);
  for (const e of edges) for (const n of [e.src, e.dst]) if (n.startsWith("f.ts#")) all.add(n.slice(5));
  return {
    symbols: [...all].map((n) => sym(n)),
    edges,
    routes: entries.map((n) => ({ verb: "GET", path: `/${n}`, handler: id(n), framework: "express" })),
    entities: [],
    ...extra,
  };
}

describe("computeFlows", () => {
  test("the real chain on mini-his reaches M02_Prescription from the command handler through high-confidence calls", () => {
    const g = realGraph(HIS);
    const handle = "HIS.Server/Features/Command/M02/M02F00720Commands.cs#M02F00720Commands.CUPrescriptionHandler.Handle";
    const save = "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save";
    expect(g.edges).toContainEqual({ src: handle, dst: save, kind: "calls", confidence: "high", reason: "interface-fanout" });
    expect(g.edges).toContainEqual(expect.objectContaining({ src: save, kind: "uses_entity" }));
  });

  test("the prescription controller flow in mini-his runs from the endpoint handler to M02_Prescription and is a data flow", () => {
    const g = realGraph(HIS);
    const flows = computeFlows(g);
    const handler = "HIS.API/Controllers/M02/M02F00720Controller.cs#M02F00720Controller.CUPrescription";
    const entity = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs#M02_Prescription";
    expect(g.routes.some((r) => r.handler === handler)).toBe(true);
    const flow = flows.find((f) => f.entry === handler && f.kind === "data");
    expect(flow).toBeDefined();
    expect(flow!.steps[0]).toBe(handler);
    expect(g.edges).toContainEqual(expect.objectContaining({ src: flow!.terminal, dst: entity, kind: "uses_entity" }));
    expect(flow!.terminal).toBe("HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save");
  });

  test("chains shorter than 3 steps are dropped", () => {
    expect(computeFlows(graphOf([call("a", "b")], ["a"]))).toEqual([]);
    const flows = computeFlows(graphOf([call("a", "b"), call("b", "c")], ["a"]));
    expect(flows.map((f) => names(f.steps))).toEqual([["a", "b", "c"]]);
  });

  test("depth stops at 10 and branching at 4", () => {
    const chain = Array.from({ length: 14 }, (_, i) => call(`n${i}`, `n${i + 1}`));
    const deep = computeFlows(graphOf(chain, ["n0"]));
    expect(deep).toHaveLength(1);
    expect(deep[0]!.steps).toHaveLength(10);
    expect(names(deep[0]!.steps)[9]).toBe("n9");

    const fan = ["b1", "b2", "b3", "b4", "b5", "b6"].flatMap((b) => [call("a", b), call(b, `${b}x`)]);
    const flows = computeFlows(graphOf(fan, ["a"]));
    expect(flows.map((f) => names(f.steps)[1]).sort()).toEqual(["b1", "b2", "b3", "b4"]);
  });

  test("a low-confidence edge is never followed", () => {
    const flows = computeFlows(graphOf([call("a", "b"), call("b", "c", "low"), call("b", "d")], ["a"]));
    expect(flows.map((f) => names(f.steps))).toEqual([["a", "b", "d"]]);
  });

  test("a cycle does not loop", () => {
    const flows = computeFlows(graphOf([call("a", "b"), call("b", "c"), call("c", "a"), call("c", "d")], ["a"]));
    expect(flows.map((f) => names(f.steps))).toEqual([["a", "b", "c", "d"]]);
  });

  test("a symbol with three callees and no caller is an entry, a called one is not", () => {
    const edges = [call("hub", "x"), call("hub", "y"), call("hub", "z"), call("x", "x2"), call("y", "y2"), call("z", "z2")];
    const flows = computeFlows(graphOf(edges));
    expect(new Set(flows.map((f) => names([f.entry])[0]))).toEqual(new Set(["hub"]));
  });

  test("one utility called everywhere does not take every slot", () => {
    const mids = ["m1", "m2", "m3", "m4"];
    const edges = mids.flatMap((m) => [call("a", m), call(m, "util"), call(m, `${m}p`), call(m, `${m}q`)]);
    const flows = computeFlows(graphOf(edges, ["a"]));
    expect(flows).toHaveLength(8);
    expect(flows.filter((f) => names([f.terminal])[0] === "util")).toHaveLength(1);
  });

  test("data, http and queue flows come before leaf flows", () => {
    const edges = [call("a", "b"), call("b", "leaf1"), call("b", "ent"), call("b", "web"), call("b", "q")];
    const g = graphOf(edges, ["a"], {
      entities: [{ id: "e#E", name: "E", file: "e.cs", line: 1 }],
      rawCalls: [
        { from: id("web"), callee: "fetch" },
        { from: id("q"), callee: "publish", receiver: "this.bus", receiverType: "IMessageBus" },
        { from: id("leaf1"), callee: "Send", receiver: "_mediator", receiverType: "IMediator" },
      ],
    });
    g.edges.push({ src: id("ent"), dst: "e#E", kind: "uses_entity", confidence: "low", reason: "name-unique-guess" });
    const flows = computeFlows(g);
    expect(flows.map((f) => [names([f.terminal])[0], f.kind])).toEqual([
      ["ent", "data"], ["web", "http"], ["q", "queue"], ["leaf1", "leaf"],
    ]);
  });

  test("http is recognised by the raw call: axios, HttpClient and its Async methods", () => {
    const edges = [call("a", "b"), call("b", "c1"), call("b", "c2"), call("b", "c3")];
    const raw = (from: string, callee: string, receiver?: string, receiverType?: string) => ({
      from: id(from), callee, receiver, receiverType,
    });
    const flows = computeFlows(
      graphOf(edges, ["a"], { rawCalls: [raw("c1", "get", "axios"), raw("c2", "GetAsync", "_client", "HttpClient"), raw("c3", "run", "svc", "Runner")] }),
    );
    expect(Object.fromEntries(flows.map((f) => [names([f.terminal])[0], f.kind]))).toEqual({ c1: "http", c2: "http", c3: "leaf" });
  });

  test("flow ids are stable across two runs", () => {
    const g = graphOf([call("a", "b"), call("b", "c"), call("b", "d")], ["a"]);
    const first = computeFlows(g);
    const second = computeFlows({ ...g, edges: [...g.edges].reverse() });
    expect(first.map((f) => f.id)).toEqual(second.map((f) => f.id));
    expect(new Set(first.map((f) => f.id)).size).toBe(first.length);
    expect(first[0]!.id).toMatch(/^[0-9a-f]{12}$/);
  });

  const usesEntity = (n: string): GEdge => ({ src: id(n), dst: "e.ts#Ent", kind: "uses_entity", confidence: "high", reason: "same-file" });

  test("a data step that calls further on still gets a data flow", () => {
    const edges = [call("ctl", "handler"), call("handler", "save"), call("save", "toEntity"), usesEntity("save")];
    const flows = computeFlows(graphOf(edges, ["ctl"]));
    const data = flows.find((f) => f.kind === "data");
    expect(data).toBeDefined();
    expect(names(data!.steps)).toEqual(["ctl", "handler", "save"]);
    expect(flows.some((f) => names(f.steps).join() === "ctl,handler,save,toEntity" && f.kind === "leaf")).toBe(true);
  });

  test("the branch cap ranks data, http and queue callees ahead of alphabetical order", () => {
    const edges = ["audit", "cache", "log", "map", "repoSave"].flatMap((c) => [call("h", c), call(c, `${c}X`)]);
    const flows = computeFlows(graphOf([call("ctl", "h"), ...edges, usesEntity("repoSave")], ["ctl"]));
    const second = new Set(flows.map((f) => names(f.steps)[2]));
    expect(second.has("repoSave")).toBe(true);
    expect(second.size).toBe(4);
    expect(flows.find((f) => names(f.steps)[2] === "repoSave" && f.kind === "data")).toBeDefined();
  });

  test("an _httpClient.GetAsync call without a receiver type is http", () => {
    const flows = computeFlows(
      graphOf([call("a", "b"), call("b", "c")], ["a"], { rawCalls: [{ from: id("c"), callee: "GetAsync", receiver: "_httpClient" }] }),
    );
    expect(flows.map((f) => f.kind)).toEqual(["http"]);
  });
});

describe("moduleOf", () => {
  test("the module of a C# file is its namespace and of a TS file its folder", () => {
    expect(moduleOf("HIS.API/Controllers/M02/M02F00720Controller.cs", "HIS.API.Controllers.M02")).toBe("HIS.API.Controllers.M02");
    expect(moduleOf("src/services/order-service.ts")).toBe("src/services");
    expect(moduleOf("index.ts")).toBe(".");
  });
});

describe("mediatrEdges", () => {
  function run(sources: Record<string, string>) {
    const symbols: GSymbol[] = [];
    const rawCalls: ParseResult["rawCalls"] = [];
    for (const [file, text] of Object.entries(sources)) {
      const r = parseCSharp(file, text, { receivers: true });
      rawCalls.push(...r.rawCalls);
      for (const s of r.symbols) {
        const qualified = s.container ? `${s.container}.${s.name}` : s.name;
        symbols.push({ id: s.id, kind: s.kind, name: s.name, qualified, file, line: s.loc.line, end_line: s.loc.end_line ?? s.loc.line, module: "N" });
      }
    }
    return mediatrEdges({ symbols, rawCalls, read: (f) => sources[f] ?? "" });
  }
  const caller = (arg: string) => `class C { IMediator _m; void Go() { _m.Send(${arg}); } }`;

  test("Send(new Outer.Req) reaches the Handle of the class whose first parameter is Req", () => {
    const edges = run({
      "c.cs": caller("new Cmds.Save(1)"),
      "h.cs": `static class Cmds {
  record Save(int Id);
  class Writer {
    Task Handle(Save r, CancellationToken ct) { return null; }
  }
  class Other {
    Task Handle(Get r) { return null; }
  }
}`,
    });
    expect(edges).toEqual([{ src: "c.cs#C.Go", dst: "h.cs#Cmds.Writer.Handle", kind: "calls", confidence: "high", reason: "convention" }]);
  });

  test("a handler found only by the name <Req>Handler is the fallback", () => {
    const edges = run({
      "c.cs": caller("new Save(1)"),
      "h.cs": `class SaveHandler {
  Task Handle(object r) { return null; }
}`,
    });
    expect(edges.map((e) => e.dst)).toEqual(["h.cs#SaveHandler.Handle"]);
  });

  test("two handlers for the same request give no edge", () => {
    const edges = run({
      "c.cs": caller("new Save(1)"),
      "h.cs": `class A {
  Task Handle(Save r) { return null; }
}
class B {
  Task Handle(Save r) { return null; }
}`,
    });
    expect(edges).toEqual([]);
  });

  test("an argument that is not a new expression gives no edge", () => {
    const edges = run({
      "c.cs": caller("cmd"),
      "h.cs": `class SaveHandler {
  Task Handle(Save r) { return null; }
}`,
    });
    expect(edges).toEqual([]);
  });
});
