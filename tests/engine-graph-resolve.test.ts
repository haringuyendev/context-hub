import { describe, expect, test } from "bun:test";
import { resolveEdges } from "../engine/graph/resolve.ts";
import type { GSymbol } from "../engine/graph/types.ts";
import type { TsImport } from "../engine/typescript.ts";

type Kind = GSymbol["kind"];

/** `sym("a.cs", "Ns", "A.run", "method")` -> id `a.cs#A.run`, name `run`, qualified `A.run`. */
function sym(file: string, module: string, qualified: string, kind: Kind): GSymbol {
  const name = qualified.split(".").pop()!;
  return { id: `${file}#${qualified}`, kind, name, qualified, file, line: 1, end_line: 1, module };
}

type Call = { from: string; callee: string; receiver?: string; receiverType?: string };

function run(symbols: GSymbol[], calls: Call[], extra: { imports?: TsImport[]; usings?: Map<string, string[]>; supertypes?: Map<string, string[]> } = {}) {
  return resolveEdges({
    symbols,
    rawCalls: calls.map((c) => ({ ...c, loc: { file: c.from.split("#")[0]!, line: 1 } })),
    imports: extra.imports ?? [],
    usings: extra.usings ?? new Map(),
    supertypes: extra.supertypes ?? new Map(),
  });
}

describe("resolveEdges", () => {
  test("a call to a method of the same class resolves as same-class", () => {
    const symbols = [sym("a.cs", "Ns", "A", "class"), sym("a.cs", "Ns", "A.Run", "method"), sym("a.cs", "Ns", "A.Save", "method")];
    const { edges, unresolved } = run(symbols, [{ from: "a.cs#A.Run", callee: "Save" }]);
    expect(edges).toEqual([{ src: "a.cs#A.Run", dst: "a.cs#A.Save", kind: "calls", confidence: "high", reason: "same-class" }]);
    expect(unresolved).toEqual([]);
    const self = run(symbols, [{ from: "a.cs#A.Run", callee: "Save", receiver: "this" }]);
    expect(self.edges.map((e) => e.reason)).toEqual(["same-class"]);
  });

  test("a call to a function of the same file resolves as same-file", () => {
    const symbols = [sym("a.ts", "src", "main", "function"), sym("a.ts", "src", "helper", "function"), sym("b.ts", "src", "helper", "function")];
    const { edges } = run(symbols, [{ from: "a.ts#main", callee: "helper" }]);
    expect(edges).toEqual([{ src: "a.ts#main", dst: "a.ts#helper", kind: "calls", confidence: "high", reason: "same-file" }]);
  });

  test("a call on a parameter of a known type resolves as receiver-type", () => {
    const symbols = [
      sym("a.cs", "Ns", "A", "class"),
      sym("a.cs", "Ns", "A.Run", "method"),
      sym("repo.cs", "Ns.Data", "Repo", "class"),
      sym("repo.cs", "Ns.Data", "Repo.Save", "method"),
    ];
    const { edges } = run(symbols, [{ from: "a.cs#A.Run", callee: "Save", receiver: "repo", receiverType: "Repo" }]);
    expect(edges).toEqual([{ src: "a.cs#A.Run", dst: "repo.cs#Repo.Save", kind: "calls", confidence: "high", reason: "receiver-type" }]);
  });

  test("an imported function resolves as import-resolved", () => {
    const symbols = [
      sym("src/api/client.ts", "src/api", "send", "function"),
      sym("src/services/order-service.ts", "src/services", "summarize", "function"),
      sym("src/other/x.ts", "src/other", "summarize", "function"),
      sym("src/services/order-service.ts", "src/services", "OrderService", "class"),
      sym("src/services/order-service.ts", "src/services", "OrderService.list", "method"),
      sym("src/other/x.ts", "src/other", "Other.list", "method"),
    ];
    const imports: TsImport[] = [
      { file: "src/api/client.ts", spec: "@/services/order-service", names: ["summarize", "orderService"] },
    ];
    const { edges } = run(
      symbols,
      [
        { from: "src/api/client.ts#send", callee: "summarize" },
        { from: "src/api/client.ts#send", callee: "list", receiver: "orderService" },
      ],
      { imports },
    );
    expect(edges).toEqual([
      { src: "src/api/client.ts#send", dst: "src/services/order-service.ts#summarize", kind: "calls", confidence: "high", reason: "import-resolved" },
      { src: "src/api/client.ts#send", dst: "src/services/order-service.ts#OrderService.list", kind: "calls", confidence: "high", reason: "import-resolved" },
    ]);
    const relative: TsImport[] = [{ file: "src/api/client.ts", spec: "../other/x", names: ["summarize"] }];
    expect(run(symbols, [{ from: "src/api/client.ts#send", callee: "summarize" }], { imports: relative }).edges.map((e) => e.dst)).toEqual([
      "src/other/x.ts#summarize",
    ]);
  });

  test("a type visible through using resolves as using-visible", () => {
    const symbols = [
      sym("a.cs", "App", "A", "class"),
      sym("a.cs", "App", "A.Run", "method"),
      sym("h1.cs", "Lib.One", "Helper", "class"),
      sym("h1.cs", "Lib.One", "Helper.Format", "method"),
      sym("h2.cs", "Lib.Two", "Helper", "class"),
      sym("h2.cs", "Lib.Two", "Helper.Format", "method"),
    ];
    const usings = new Map([["a.cs", ["Lib.Two"]]]);
    const { edges } = run(symbols, [{ from: "a.cs#A.Run", callee: "Format", receiver: "Helper" }], { usings });
    expect(edges).toEqual([{ src: "a.cs#A.Run", dst: "h2.cs#Helper.Format", kind: "calls", confidence: "high", reason: "using-visible" }]);
  });

  test("a call on an interface fans out to its implementations, at most 32", () => {
    const symbols = [
      sym("a.cs", "Ns", "A", "class"),
      sym("a.cs", "Ns", "A.Run", "method"),
      sym("i.cs", "Ns", "IRepo", "interface"),
      sym("i.cs", "Ns", "IRepo.Save", "method"),
    ];
    const supertypes = new Map<string, string[]>();
    for (let i = 0; i < 40; i++) {
      symbols.push(sym(`r${i}.cs`, "Ns", `Repo${i}`, "class"), sym(`r${i}.cs`, "Ns", `Repo${i}.Save`, "method"));
      supertypes.set(`r${i}.cs#Repo${i}`, ["IRepo"]);
    }
    const { edges } = run(symbols, [{ from: "a.cs#A.Run", callee: "Save", receiver: "_repo", receiverType: "IRepo" }], { supertypes });
    expect(edges[0]).toEqual({ src: "a.cs#A.Run", dst: "i.cs#IRepo.Save", kind: "calls", confidence: "high", reason: "receiver-type" });
    const fan = edges.filter((e) => e.reason === "interface-fanout");
    expect(fan.length).toBe(32);
    expect(fan.every((e) => e.confidence === "high" && /^r\d+\.cs#Repo\d+\.Save$/.test(e.dst))).toBe(true);
  });

  test("a unique name with no other evidence becomes a low-confidence guess", () => {
    const symbols = [sym("a.cs", "Ns", "A.Run", "method"), sym("b.cs", "Other", "B.Compute", "method")];
    const { edges } = run(symbols, [{ from: "a.cs#A.Run", callee: "Compute" }]);
    expect(edges).toEqual([{ src: "a.cs#A.Run", dst: "b.cs#B.Compute", kind: "calls", confidence: "low", reason: "name-unique-guess" }]);
  });

  test("an unknown receiver adds to unresolved and adds no edge", () => {
    const symbols = [sym("a.cs", "Ns", "A.Run", "method"), sym("b.cs", "Ns", "B.Compute", "method")];
    const { edges, unresolved } = run(symbols, [
      { from: "a.cs#A.Run", callee: "Compute", receiver: "thing" },
      { from: "a.cs#A.Run", callee: "Compute", receiver: "other" },
      { from: "a.cs#A.Run", callee: "Compute", receiver: "make()" },
      { from: "a.cs#A.Run", callee: "Send", receiver: "_http", receiverType: "HttpClient" },
    ]);
    expect(edges).toEqual([]);
    expect(unresolved).toEqual([
      { symbol: "a.cs#A.Run", cause: "unknown-receiver", count: 2 },
      { symbol: "a.cs#A.Run", cause: "dynamic", count: 1 },
      { symbol: "a.cs#A.Run", cause: "external", count: 1 },
    ]);
  });

  test("two methods with the same name in different classes are not confused", () => {
    const symbols = [
      sym("ab.cs", "Ns", "A", "class"),
      sym("ab.cs", "Ns", "A.Run", "method"),
      sym("ab.cs", "Ns", "A.Save", "method"),
      sym("ab.cs", "Ns", "B", "class"),
      sym("ab.cs", "Ns", "B.Save", "method"),
    ];
    const { edges } = run(symbols, [
      { from: "ab.cs#A.Run", callee: "Save" },
      { from: "ab.cs#A.Run", callee: "Save", receiver: "b", receiverType: "B" },
    ]);
    expect(edges.map((e) => [e.dst, e.reason])).toEqual([
      ["ab.cs#A.Save", "same-class"],
      ["ab.cs#B.Save", "receiver-type"],
    ]);
  });

  test("base calls go to the supertype and inherited members resolve through supertypes", () => {
    const symbols = [
      sym("p.cs", "Ns", "Parent", "class"),
      sym("p.cs", "Ns", "Parent.Save", "method"),
      sym("p.cs", "Ns", "Parent.Log", "method"),
      sym("c.cs", "Ns", "Child", "class"),
      sym("c.cs", "Ns", "Child.Save", "method"),
      sym("o.cs", "Ns", "Other.Log", "method"),
    ];
    const supertypes = new Map([["c.cs#Child", ["Parent"]]]);
    const { edges } = run(
      symbols,
      [
        { from: "c.cs#Child.Save", callee: "Save", receiver: "base" },
        { from: "c.cs#Child.Save", callee: "Log", receiver: "this" },
        { from: "c.cs#Child.Save", callee: "Log" },
      ],
      { supertypes },
    );
    expect(edges.map((e) => [e.dst, e.confidence])).toEqual([
      ["p.cs#Parent.Save", "high"],
      ["p.cs#Parent.Log", "high"],
    ]);
    expect(edges.some((e) => e.src === e.dst)).toBe(false);
  });

  test("a supertype cycle ends as external", () => {
    const symbols = [sym("a.cs", "Ns", "A", "class"), sym("b.cs", "Ns", "B", "class"), sym("x.cs", "Ns", "X.Run", "method")];
    const supertypes = new Map([["a.cs#A", ["B"]], ["b.cs#B", ["A"]]]);
    const r = run(symbols, [{ from: "x.cs#X.Run", callee: "Missing", receiver: "a", receiverType: "A" }], { supertypes });
    expect(r.edges).toEqual([]);
    expect(r.unresolved).toEqual([{ symbol: "x.cs#X.Run", cause: "external", count: 1 }]);
  });

  test("imports follow re-export chains through barrels", () => {
    const symbols = [
      sym("src/app.ts", "src", "main", "function"),
      sym("src/lib/x.ts", "src/lib", "a", "function"),
      sym("src/lib/y.ts", "src/lib", "b", "function"),
      sym("src/lib/index.ts", "src/lib", "unused", "function"),
      sym("src/z.ts", "src", "b", "function"),
    ];
    const imports: TsImport[] = [
      { file: "src/app.ts", spec: "./lib", names: ["a", "b"] },
      { file: "src/lib/index.ts", spec: "./x", names: ["a"] },
      { file: "src/lib/index.ts", spec: "./more", names: ["*"] },
      { file: "src/lib/more.ts", spec: "./y", names: ["*"] },
      { file: "src/lib/more.ts", spec: "./index", names: ["*"] },
    ];
    const { edges } = run(symbols, [{ from: "src/app.ts#main", callee: "a" }, { from: "src/app.ts#main", callee: "b" }], { imports });
    expect(edges.map((e) => [e.dst, e.reason])).toEqual([
      ["src/lib/x.ts#a", "import-resolved"],
      ["src/lib/y.ts#b", "import-resolved"],
    ]);
  });

  test("the guess tier never makes a self-edge", () => {
    const { edges } = run([sym("a.ts", "src", "loop", "function")], [{ from: "a.ts#loop", callee: "loop" }]);
    expect(edges).toEqual([]);
  });

  test("a large input resolves quickly", () => {
    const symbols: GSymbol[] = [];
    const supertypes = new Map<string, string[]>();
    const imports: TsImport[] = [];
    for (let i = 0; i < 5000; i++) {
      const f = `src/m${i}.ts`;
      symbols.push(sym(f, "src", `C${i}`, "class"), sym(f, "src", `C${i}.run`, "method"), sym(f, "src", `f${i}`, "function"), sym(f, "src", `x${i}`, "function"));
      if (i < 50) symbols.push(sym(f, "src", `I${i}`, "interface"), sym(f, "src", `I${i}.run`, "method"));
      supertypes.set(`${f}#C${i}`, [`I${i % 50}`]);
      imports.push({ file: f, spec: `./m${(i + 1) % 5000}`, names: [`f${(i + 1) % 5000}`] });
    }
    const calls: Call[] = [];
    for (let i = 0; i < 50000; i++) {
      const k = i % 5000;
      const from = `src/m${k}.ts#C${k}.run`;
      calls.push(i % 3 === 0 ? { from, callee: `f${(k + 1) % 5000}` } : i % 3 === 1 ? { from, callee: "run", receiver: "x", receiverType: `I${k % 50}` } : { from, callee: "nothing", receiver: "y" });
    }
    const t0 = performance.now();
    const r = run(symbols, calls, { imports, supertypes });
    expect(performance.now() - t0).toBeLessThan(3000);
    expect(r.edges.length).toBeGreaterThan(0);
  });

  test("a renamed re-export through a barrel resolves to the source name", () => {
    const symbols = [sym("src/app.ts", "src", "main", "function"), sym("src/lib/x.ts", "src/lib", "b", "function")];
    const imports: TsImport[] = [
      { file: "src/app.ts", spec: "./lib", names: ["c"] },
      { file: "src/lib/index.ts", spec: "./x", names: ["b"], aliases: { c: "b" } },
    ];
    const { edges } = run(symbols, [{ from: "src/app.ts#main", callee: "c" }], { imports });
    expect(edges.map((e) => [e.dst, e.reason])).toEqual([["src/lib/x.ts#b", "import-resolved"]]);
  });

  test("an interface name shared by two namespaces fans out only within the visible one", () => {
    const symbols = [sym("a.cs", "App", "A", "class"), sym("a.cs", "App", "A.Run", "method")];
    const supertypes = new Map<string, string[]>();
    for (const ns of ["One", "Two"]) {
      symbols.push(sym(`${ns}/i.cs`, ns, "IRepository", "interface"), sym(`${ns}/i.cs`, ns, "IRepository.Save", "method"));
      symbols.push(sym(`${ns}/r.cs`, ns, "Repo", "class"), sym(`${ns}/r.cs`, ns, "Repo.Save", "method"));
      supertypes.set(`${ns}/r.cs#Repo`, ["IRepository"]);
    }
    const call = { from: "a.cs#A.Run", callee: "Save", receiver: "_r", receiverType: "IRepository" };
    const seen = run(symbols, [call], { supertypes, usings: new Map([["a.cs", ["Two"]]]) });
    expect(seen.edges.map((e) => [e.dst, e.reason])).toEqual([
      ["Two/i.cs#IRepository.Save", "receiver-type"],
      ["Two/r.cs#Repo.Save", "interface-fanout"],
    ]);
    const blind = run(symbols, [call], { supertypes });
    expect(blind.edges).toEqual([]);
    expect(blind.unresolved).toEqual([{ symbol: "a.cs#A.Run", cause: "unknown-receiver", count: 1 }]);
  });

  test("100 same-named interfaces with 32 implementations each resolve fast and only within the visible namespace", () => {
    const symbols: GSymbol[] = [sym("app.cs", "App", "A", "class"), sym("app.cs", "App", "A.Run", "method")];
    const supertypes = new Map<string, string[]>();
    for (let n = 0; n < 100; n++) {
      const ns = `Ns${n}`;
      symbols.push(sym(`${ns}/i.cs`, ns, "IRepository", "interface"), sym(`${ns}/i.cs`, ns, "IRepository.Save", "method"));
      for (let k = 0; k < 32; k++) {
        const f = `${ns}/r${k}.cs`;
        symbols.push(sym(f, ns, `Repo${k}`, "class"), sym(f, ns, `Repo${k}.Save`, "method"));
        supertypes.set(`${f}#Repo${k}`, ["IRepository"]);
      }
    }
    const calls: Call[] = [];
    for (let i = 0; i < 50000; i++) calls.push({ from: "app.cs#A.Run", callee: "Save", receiver: `r${i}`, receiverType: "IRepository" });
    const t0 = performance.now();
    const { edges } = run(symbols, calls, { supertypes, usings: new Map([["app.cs", ["Ns7"]]]) });
    expect(performance.now() - t0).toBeLessThan(3000);
    expect(edges.length).toBe(33);
    expect(edges.every((e) => e.dst.startsWith("Ns7/"))).toBe(true);
  });
});

describe("qualified receiver types", () => {
  test("a qualified type name matches on a namespace boundary, so Ns.IRepo is not OtherNs.IRepo", () => {
    const symbols = [
      sym("app.cs", "App", "A", "class"),
      sym("app.cs", "App", "A.Run", "method"),
      sym("ns.cs", "Ns", "IRepo", "interface"),
      sym("ns.cs", "Ns", "IRepo.Save", "method"),
      sym("other.cs", "OtherNs", "IRepo", "interface"),
      sym("other.cs", "OtherNs", "IRepo.Save", "method"),
    ];
    const { edges } = run(symbols, [{ from: "app.cs#A.Run", callee: "Save", receiver: "r", receiverType: "Ns.IRepo" }]);
    expect(edges).toEqual([{ src: "app.cs#A.Run", dst: "ns.cs#IRepo.Save", kind: "calls", confidence: "high", reason: "receiver-type" }]);
  });
});
