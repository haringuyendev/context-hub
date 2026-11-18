import { afterAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { initParser, parseCSharp } from "../engine/csharp.ts";
import { initTypeScript, parseTypeScript } from "../engine/typescript.ts";
import { walk } from "../engine/walk.ts";

const WEB = join(import.meta.dir, "fixtures", "mini-ts");
const read = (rel: string) => readFileSync(join(WEB, rel), "utf8");
const dirs: string[] = [];

afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("TypeScript parser", () => {
  test("parses classes, functions, arrow functions assigned to const and methods with their line ranges", async () => {
    await initTypeScript();
    const file = "src/services/order-service.ts";
    const { symbols, warning } = parseTypeScript(file, read(file), false);
    expect(warning).toBeUndefined();
    const brief = symbols.map((s) => [s.id, s.kind, s.loc.line, s.loc.end_line]);
    expect(brief).toEqual([
      [`${file}#OrderService`, "class", 3, 15],
      [`${file}#OrderService.list`, "method", 6, 8],
      [`${file}#OrderService.create`, "method", 10, 14],
      [`${file}#totalQty`, "function", 19, 19],
      [`${file}#summarize`, "function", 21, 23],
    ]);
    const list = symbols.find((s) => s.name === "list")!;
    expect(list.container).toBe("OrderService");
    expect(list.signature).toBe("list(): Order[]");
    expect(symbols.find((s) => s.name === "summarize")!.signature).toBe("export function summarize(orders: Order[]): string");
  });

  test("keeps decorators as attributes with their first string argument", async () => {
    await initTypeScript();
    const file = "src/nest/orders.controller.ts";
    const { symbols } = parseTypeScript(file, read(file), false);
    const controller = symbols.find((s) => s.kind === "class")!;
    expect(controller.attributes).toEqual(["Controller"]);
    expect(controller.attr_args).toEqual({ Controller: "orders" });
    expect(symbols.find((s) => s.name === "findAll")!.attributes).toEqual(["Get"]);
    expect(symbols.find((s) => s.name === "create")!.attributes).toEqual(["Post"]);
  });

  test("records imports with names, default and path alias", async () => {
    await initTypeScript();
    const route = parseTypeScript("src/routes/orders.ts", read("src/routes/orders.ts"), false);
    expect(route.imports).toEqual([
      { file: "src/routes/orders.ts", spec: "express", names: ["Router"] },
      { file: "src/routes/orders.ts", spec: "@/services/order-service", names: ["orderService"] },
    ]);
    const server = parseTypeScript("src/server.ts", read("src/server.ts"), false);
    expect(server.imports[0]).toEqual({ file: "src/server.ts", spec: "express", names: [], default: "express" });
    const mixed = parseTypeScript("a.ts", 'import React, { useState as useS } from "react";\nimport * as path from "node:path";\nimport "./side";\n', false);
    expect(mixed.imports).toEqual([
      { file: "a.ts", spec: "react", names: ["useState"], default: "React" },
      { file: "a.ts", spec: "node:path", names: ["*"] },
      { file: "a.ts", spec: "./side", names: [] },
    ]);
  });

  test("records exports", async () => {
    await initTypeScript();
    const file = "src/services/order-service.ts";
    expect(parseTypeScript(file, read(file), false).exports).toEqual(["Order", "OrderService", "orderService", "totalQty", "summarize"]);
    const other = parseTypeScript("b.ts", "const a = 1;\nconst b = 2;\nexport { a, b as c };\nexport default function () {}\n", false);
    expect(other.exports).toEqual(["a", "c", "default"]);
  });

  test("records raw calls with the calling symbol", async () => {
    await initTypeScript();
    const file = "src/api/his-client.ts";
    const { rawCalls } = parseTypeScript(file, read(file), false);
    const from = `${file}#sendPrescription`;
    expect(rawCalls.map((c) => [c.from, c.callee])).toEqual([
      [from, "summarize"],
      [from, "fetch"],
      [from, "stringify"],
    ]);
    expect(rawCalls[0]!.loc).toEqual({ file, line: 7 });

    const ctl = "src/nest/orders.controller.ts";
    const calls = parseTypeScript(ctl, read(ctl), false).rawCalls;
    expect(calls.map((c) => [c.from, c.callee])).toEqual([
      [`${ctl}#OrdersController.findAll`, "list"],
      [`${ctl}#OrdersController.create`, "create"],
    ]);
    const made = parseTypeScript("c.ts", "export function f() { return new Foo.Bar(); }\n", false).rawCalls;
    expect(made.map((c) => c.callee)).toEqual(["Foo.Bar"]);
  });

  test("a TSX file parses", async () => {
    await initTypeScript();
    const src = [
      'import { useState } from "react";',
      "",
      "export function Counter({ start }: { start: number }) {",
      "  const [n, setN] = useState(start);",
      "  return <button onClick={() => setN(n + 1)}>{n}</button>;",
      "}",
      "",
      "export const Label = () => <span>hi</span>;",
      "",
    ].join("\n");
    const result = parseTypeScript("src/ui/Counter.tsx", src, true);
    expect(result.warning).toBeUndefined();
    expect(result.symbols.map((s) => [s.name, s.kind])).toEqual([["Counter", "function"], ["Label", "function"]]);
    expect(result.rawCalls.map((c) => c.callee)).toEqual(["useState", "setN"]);
    // the same source is not valid as plain TypeScript
    expect(parseTypeScript("src/ui/Counter.ts", src, false).warning).toEqual({ file: "src/ui/Counter.ts", reason: "parse_error" });
  });

  test("a file with a syntax error yields a warning and the symbols it could read", async () => {
    await initTypeScript();
    const file = "src/broken.ts";
    const { symbols, warning } = parseTypeScript(file, read(file), false);
    expect(warning).toEqual({ file, reason: "parse_error" });
    expect(symbols.map((s) => s.name)).toContain("fine");
  });

  test("a file over the size limit yields a too_large warning", async () => {
    await initTypeScript();
    const big = `export const x = "${"a".repeat(600 * 1024)}";\n`;
    expect(parseTypeScript("big.ts", big, false)).toEqual({ symbols: [], rawCalls: [], imports: [], exports: [], warning: { file: "big.ts", reason: "too_large" } });
  });

  test("no symbol carries a body", async () => {
    await initTypeScript();
    for (const file of ["src/services/order-service.ts", "src/nest/orders.controller.ts", "src/routes/orders.ts", "app/api/patients/route.ts"]) {
      for (const s of parseTypeScript(file, read(file), false).symbols) expect("body" in s).toBe(false);
    }
  });

  test("parseTypeScript before initTypeScript throws a clear error", async () => {
    const fresh = "../engine/typescript.ts?uninitialised";
    const mod = (await import(fresh)) as typeof import("../engine/typescript.ts");
    expect(() => mod.parseTypeScript("a.ts", "const a = 1;", false)).toThrow("parseTypeScript called before initTypeScript() resolved");
  });

  test("the C# parser still loads after the TypeScript one", async () => {
    await initTypeScript();
    await initParser();
    const cs = parseCSharp("A.cs", "class A { void M() { B(); } }");
    expect(cs.warning).toBeUndefined();
    expect(cs.symbols.map((s) => s.name)).toEqual(["A", "M"]);
    expect(parseTypeScript("a.ts", "export const a = () => 1;", false).symbols.map((s) => s.name)).toEqual(["a"]);
  });
});

describe("walk", () => {
  test("walk lists .ts and .tsx but not node_modules, dist, .next or .d.ts", async () => {
    const root = mkdtempSync(join(tmpdir(), "ctxhub-ts-walk-"));
    dirs.push(root);
    const files = [
      "src/a.ts", "src/b.tsx", "src/types.d.ts", "src/readme.md",
      "node_modules/pkg/index.ts", "packages/web/node_modules/x.ts",
      "dist/out.ts", "packages/web/dist/out.tsx", ".next/server/page.ts", "app/page.tsx",
    ];
    for (const f of files) {
      mkdirSync(dirname(join(root, f)), { recursive: true });
      writeFileSync(join(root, f), "export const x = 1;\n");
    }
    expect(await walk(root, loadConfig(root))).toEqual(["app/page.tsx", "src/a.ts", "src/b.tsx", "src/readme.md"]);
  });
});

describe("TypeScript call receivers and module-level code", () => {
  test("raw calls carry the receiver and the type read from parameters, locals and constructor properties", async () => {
    await initTypeScript();
    const ctl = "src/nest/orders.controller.ts";
    const list = parseTypeScript(ctl, read(ctl), false).rawCalls.find((c) => c.callee === "list")!;
    expect(list).toMatchObject({ receiver: "this.orders", receiverType: "OrderService" });

    const src = [
      "class C {",
      "  repo: Repo;",
      "  run(a: Alpha, b?: Box<Item>) {",
      "    a.go();",
      "    b.open();",
      "    this.repo.save();",
      "    const s: Store = make();",
      "    s.put();",
      "    const h = new Helper();",
      "    h.help();",
      "    this.local();",
      "    unknown.thing();",
      "    res.status(201).json();",
      "  }",
      "}",
    ].join("\n");
    const calls = parseTypeScript("c.ts", src, false).rawCalls.map((c) => [c.callee, c.receiver, c.receiverType]);
    expect(calls).toEqual([
      ["go", "a", "Alpha"],
      ["open", "b", "Box"],
      ["save", "this.repo", "Repo"],
      ["make", undefined, undefined],
      ["put", "s", "Store"],
      ["Helper", undefined, undefined],
      ["help", "h", "Helper"],
      ["local", "this", undefined],
      ["thing", "unknown", undefined],
      ["json", "res.status(201)", undefined],
      ["status", "res", undefined],
    ]);
  });

  test("module-level calls are recorded under a synthetic <module> symbol", async () => {
    await initTypeScript();
    const file = "src/server.ts";
    const { symbols, rawCalls } = parseTypeScript(file, read(file), false);
    const mod = symbols.find((s) => s.id === `${file}#<module>`)!;
    expect(mod).toMatchObject({ kind: "function", name: "<module>" });
    expect(symbols.filter((s) => s.name === "<module>").length).toBe(1);
    expect(rawCalls.filter((c) => c.from === mod.id).map((c) => [c.callee, c.receiver])).toEqual([
      ["use", "app"],
      ["json", "express"],
      ["use", "app"],
      ["get", "app"],
    ]);
    // a file with no module-level call gets no <module> symbol
    const svc = "src/services/order-service.ts";
    expect(parseTypeScript(svc, read(svc), false).symbols.some((s) => s.name === "<module>")).toBe(false);
  });

  test("an inline Express handler's call to orderService reaches the service as a raw call from the handler symbol", async () => {
    await initTypeScript();
    const file = "src/routes/orders.ts";
    const { symbols, rawCalls } = parseTypeScript(file, read(file), false);
    const getId = `${file}#<module>.get /:6`;
    const postId = `${file}#<module>.post /:10`;
    expect(symbols.find((s) => s.id === getId)).toMatchObject({ kind: "function", loc: { file, line: 6, end_line: 8 } });
    expect(symbols.find((s) => s.id === postId)).toMatchObject({ kind: "function" });
    expect(rawCalls).toContainEqual({ from: getId, callee: "list", receiver: "orderService", loc: { file, line: 7 } });
    expect(rawCalls.find((c) => c.from === postId && c.callee === "create")).toMatchObject({ receiver: "orderService" });
    expect(rawCalls.filter((c) => c.from === `${file}#<module>`).map((c) => c.callee)).toEqual(["get", "post"]);
  });

  test("re-exports are recorded as imports so barrels can be followed", async () => {
    await initTypeScript();
    const src = 'export { a, b as c } from "./x";\nexport * from "./y";\nexport { d };\n';
    const { imports, exports } = parseTypeScript("src/index.ts", src, false);
    expect(imports).toEqual([
      { file: "src/index.ts", spec: "./x", names: ["a", "b"], aliases: { c: "b" } },
      { file: "src/index.ts", spec: "./y", names: ["*"] },
    ]);
    expect(exports).toEqual(["a", "c", "d"]);
  });

  test("optional chaining is stripped from receivers", async () => {
    await initTypeScript();
    const src = "export function f(a: Alpha) { a?.go(); a?.b?.c(); }\n";
    expect(parseTypeScript("o.ts", src, false).rawCalls.map((c) => [c.callee, c.receiver, c.receiverType])).toEqual([
      ["go", "a", "Alpha"],
      ["c", "a.b", undefined],
    ]);
  });
});
