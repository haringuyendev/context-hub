import { beforeAll, describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { initParser, parseCSharp, type ParseResult } from "../engine/csharp.ts";
import { extractContracts } from "../engine/graph/contracts.ts";
import { ENTRY_EXTRACTORS } from "../engine/graph/entry.ts";
import type { EntryCtx } from "../engine/graph/route-path.ts";
import type { GRoute, GSymbol } from "../engine/graph/types.ts";
import { initTypeScript, parseTypeScript, type TsParseResult } from "../engine/typescript.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const TS = join(import.meta.dir, "fixtures", "mini-ts");

beforeAll(async () => {
  await initParser();
  await initTypeScript();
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

function contextOf(sources: Record<string, string>): EntryCtx {
  const parsed = new Map<string, ParseResult | TsParseResult>();
  const symbols: GSymbol[] = [];
  for (const [file, text] of Object.entries(sources)) {
    let result: ParseResult | TsParseResult | undefined;
    if (file.endsWith(".cs")) result = parseCSharp(file, text, { receivers: true });
    else if (/\.tsx?$/.test(file)) result = parseTypeScript(file, text, file.endsWith(".tsx"));
    if (!result) continue;
    parsed.set(file, result);
    const module = file.endsWith(".cs") ? (/namespace\s+([\w.]+)/.exec(text)?.[1] ?? "") : dirname(file);
    for (const s of result.symbols) {
      const qualified = s.container ? `${s.container}.${s.name}` : s.name;
      symbols.push({ id: s.id, kind: s.kind, name: s.name, qualified, file, line: s.loc.line, end_line: s.loc.end_line ?? s.loc.line, module });
    }
  }
  return { symbols, parsed, files: Object.keys(sources), read: (f) => sources[f] ?? "", cfg: loadConfig(HIS) };
}

function repoContext(root: string): EntryCtx {
  const sources = Object.fromEntries(
    listFiles(root).filter((f) => /\.(cs|tsx?)$/.test(f)).map((f) => [f, readFileSync(join(root, f), "utf8")]),
  );
  return contextOf(sources);
}

const run = (ctx: EntryCtx, routes: GRoute[] = []) => extractContracts({ routes, symbols: ctx.symbols, parsed: ctx.parsed, read: ctx.read });
const consumers = (ctx: EntryCtx) => run(ctx).filter((c) => c.role === "consumer");

describe("extractContracts", () => {
  test("every route becomes a provider contract", () => {
    const ctx = repoContext(HIS);
    const routes: GRoute[] = [];
    for (const e of ENTRY_EXTRACTORS) if (e.detect(ctx.files!, ctx.read)) routes.push(...e.routes(ctx));
    expect(routes.length).toBeGreaterThan(0);
    const providers = run(ctx, routes).filter((c) => c.role === "provider");
    expect(providers.length).toBe(routes.length);
    for (const r of routes) {
      expect(providers).toContainEqual({ role: "provider", verb: r.verb, path: r.path, symbol: r.handler });
    }
  });

  test("his-client in mini-ts is a consumer of POST /api/m02f00720/cuprescription", () => {
    const ctx = repoContext(TS);
    const found = consumers(ctx).filter((c) => c.path === "/api/m02f00720/cuprescription");
    expect(found.length).toBe(1);
    expect(found[0]!.verb).toBe("POST");
    const sym = ctx.symbols.find((s) => s.id === found[0]!.symbol);
    expect(sym?.file).toBe("src/api/his-client.ts");
    expect(sym?.name).toBe("sendPrescription");
  });

  test("a base URL constant in the same file is joined to the path", () => {
    const ctx = contextOf({
      "src/a.ts": [
        'const API = "https://svc.example.test/v1";',
        "export function load() {",
        '  return axios.get(API + "/Users/:id");',
        "}",
      ].join("\n"),
    });
    expect(consumers(ctx).map((c) => [c.verb, c.path])).toEqual([["GET", "/v1/users/{}"]]);
  });

  test("a URL from process.env or configuration is dropped", () => {
    const ctx = contextOf({
      "src/b.ts": [
        "const BASE = process.env.API_URL;",
        "export async function a() { return fetch(`${BASE}/api/x`); }",
        "export async function b() { return fetch(process.env.OTHER_URL + '/api/y'); }",
        "export async function c() { return fetch(`${import.meta.env.VITE_URL}/api/z`); }",
      ].join("\n"),
      "src/C.cs": [
        "class C {",
        "  string _u;",
        "  async Task A(HttpClient http) { await http.GetAsync(_config[\"Url\"] + \"/api/q\"); }",
        "}",
      ].join("\n"),
    });
    expect(consumers(ctx)).toEqual([]);
  });

  test("a C# HttpClient PostAsync with a constant path is a consumer", () => {
    const ctx = contextOf({
      "Svc/Client.cs": [
        "namespace Svc;",
        "public class Client {",
        '  private const string Base = "http://his.test";',
        "  public async Task Send(HttpClient http) {",
        '    await http.PostAsync("/api/Orders/Create", null);',
        '    await http.GetAsync($"{Base}/api/Orders/{id}");',
        "  }",
        "}",
      ].join("\n"),
    });
    const found = consumers(ctx).map((c) => `${c.verb} ${c.path}`).sort();
    expect(found).toEqual(["GET /api/orders/{}", "POST /api/orders/create"]);
    for (const c of consumers(ctx)) expect(ctx.symbols.find((s) => s.id === c.symbol)?.name).toBe("Send");
  });
});

describe("extractContracts false positives", () => {
  const pairs = (ctx: EntryCtx) => consumers(ctx).map((c) => `${c.verb} ${c.path}`).sort();

  test("a constant that is not path-like is not a URL", () => {
    const ctx = contextOf({
      "S.cs": 'class S { async Task A(ICache cache, Db db, HttpClient h) { await cache.GetStringAsync("user-profile"); await db.DeleteAsync("abc"); await h.GetAsync("/api/ok"); } }',
      "s.ts": 'export async function f() { await fetch("user-profile"); await axios.get("abc"); await fetch("/api/ts"); }',
    });
    expect(pairs(ctx)).toEqual(["GET /api/ok", "GET /api/ts"]);
  });

  test("calls inside comments are ignored and line numbers hold", () => {
    const ctx = contextOf({
      "c.ts": [
        '// fetch("/api/line")',
        '/* fetch("/api/block")',
        '   axios.get("/api/block2") */',
        "export async function real() {",
        '  return fetch("/api/real"); // fetch("/api/trail")',
        "}",
      ].join("\n"),
      "C.cs": ['class C {', '  // await h.GetAsync("/api/cs-comment");', '  async Task M(HttpClient h) { await h.GetAsync("/api/cs-real"); }', "}"].join("\n"),
    });
    expect(pairs(ctx)).toEqual(["GET /api/cs-real", "GET /api/real"]);
    const real = consumers(ctx).find((c) => c.path === "/api/real")!;
    expect(ctx.symbols.find((s) => s.id === real.symbol)?.name).toBe("real");
  });

  test("a fetch whose method is not a literal is dropped, plain fetch stays GET", () => {
    const ctx = contextOf({
      "m.ts": [
        'export async function a(m: string, opts: RequestInit) {',
        '  await fetch("/api/dyn", { method: m });',
        '  await fetch("/api/short", { method });',
        '  await fetch("/api/opts", opts);',
        '  await fetch("/api/spread", { ...opts });',
        '  await fetch("/api/plain");',
        '  await fetch("/api/del", { method: "delete", headers: {} });',
        "}",
      ].join("\n"),
    });
    expect(pairs(ctx)).toEqual(["DELETE /api/del", "GET /api/plain"]);
  });

  test("a member fetch is not HTTP unless the receiver is window, globalThis or self", () => {
    const ctx = contextOf({
      "f.ts": [
        "export async function a(cache: any) {",
        '  await cache.fetch("/api/cache");',
        '  await window.fetch("/api/win");',
        '  await globalThis.fetch("/api/glob", { method: "PUT" });',
        '  await self.fetch("/api/self");',
        "}",
      ].join("\n"),
    });
    expect(pairs(ctx)).toEqual(["GET /api/self", "GET /api/win", "PUT /api/glob"]);
  });
});
