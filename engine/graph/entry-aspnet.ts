import type { Symbol } from "../types.ts";
import { baseList, normalizeAttr, splitTopLevel } from "../extract/util.ts";
import { hisServerRoutes } from "./entry-hisserver.ts";
import { joinRoute, lineAt, normalizeRoute, type EntryCtx, type EntryExtractor } from "./route-path.ts";
import type { GRoute } from "./types.ts";

const HTTP_VERB = /^Http(Get|Post|Put|Delete|Patch)$/;
const CONTROLLER_BASE = /(^|\.)Controller(Base)?$/;
const MAP_CALL = /\b([A-Za-z_]\w*)\.Map(Get|Post|Put|Delete|Patch)\(\s*/g;
const MAP_GROUP = /\b([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\.MapGroup\(\s*"((?:[^"\\])*)"/g;
const STRING_LITERAL = /^\s*@?"((?:[^"\\]|\\.|"")*)"/;

/** `arg`: undefined when the attribute has no positional argument, null when the first one is not a string literal. */
type Attr = { name: string; arg: string | undefined | null };

/** The attribute lists written at `from` (e.g. `[Route("x")] [HttpGet]`), up to the first thing that is not one. */
function attributesAt(text: string, from: number): Attr[] {
  const out: Attr[] = [];
  let i = from;
  for (;;) {
    while (/\s/.test(text[i] ?? "")) i++;
    if (text[i] !== "[") return out;
    const end = closingBracket(text, i);
    if (end < 0) return out;
    for (const part of splitTopLevel(text.slice(i + 1, end))) {
      const hit = /^([\w.]+)\s*(?:\(([\s\S]*)\))?$/.exec(part.trim());
      if (hit) out.push({ name: normalizeAttr(hit[1]!), arg: firstArg(hit[2]) });
    }
    i = end + 1;
  }
}

function closingBracket(text: string, open: number): number {
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    const ch = text[i];
    if (ch === '"') {
      i++;
      while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
    } else if (ch === "[") depth++;
    else if (ch === "]" && --depth === 0) return i;
  }
  return -1;
}

function firstArg(args: string | undefined): string | undefined | null {
  if (args === undefined || args.trim() === "") return undefined;
  const lit = STRING_LITERAL.exec(args);
  if (lit) return lit[1]!;
  return /^\s*\w+\s*=[^=]/.test(args) ? undefined : null; // `Name = "x"` only: no positional route
}

function lineStarts(text: string): number[] {
  const starts = [0];
  for (let i = text.indexOf("\n"); i >= 0; i = text.indexOf("\n", i + 1)) starts.push(i + 1);
  return starts;
}

function controllerRoutes(ctx: EntryCtx, taken: Set<string>): GRoute[] {
  const routes: GRoute[] = [];
  for (const [file, parsed] of ctx.parsed) {
    if (!file.endsWith(".cs")) continue;
    const text = ctx.read(file);
    const starts = lineStarts(text);
    const attrs = (s: Symbol): Attr[] => attributesAt(text, starts[s.loc.line - 1] ?? 0);
    for (const cls of parsed.symbols.filter((s) => s.kind === "class")) {
      const classAttrs = attrs(cls);
      const isController = classAttrs.some((a) => a.name === "ApiController") || baseList(cls.signature).some((b) => CONTROLLER_BASE.test(b));
      if (!isController) continue;
      const classRoute = classAttrs.find((a) => a.name === "Route");
      if (classRoute?.arg === null) continue;
      const short = cls.name.replace(/Controller$/, "");
      const clsPath = cls.container ? `${cls.container}.${cls.name}` : cls.name;
      for (const m of parsed.symbols.filter((s) => s.kind === "method" && s.container === clsPath)) {
        const methodAttrs = attrs(m);
        const own = methodAttrs.find((a) => a.name === "Route");
        for (const http of methodAttrs.filter((a) => HTTP_VERB.test(a.name))) {
          const methodRoute = http.arg === undefined ? own?.arg : http.arg;
          if (methodRoute === null || taken.has(m.id)) continue;
          const template = methodRoute !== undefined && /^~?\//.test(methodRoute)
            ? methodRoute.replace(/^~?\//, "")
            : joinRoute(classRoute?.arg, methodRoute);
          routes.push({
            verb: HTTP_VERB.exec(http.name)![1]!.toUpperCase(),
            path: normalizeRoute(template.replaceAll("[controller]", short).replaceAll("[action]", m.name)),
            handler: m.id,
            framework: "aspnet",
          });
        }
      }
    }
  }
  return routes;
}

function minimalApiRoutes(ctx: EntryCtx): GRoute[] {
  const routes: GRoute[] = [];
  const methods = ctx.symbols.filter((s) => s.kind === "method" || s.kind === "ctor");
  for (const file of ctx.parsed.keys()) {
    if (!file.endsWith(".cs")) continue;
    const text = ctx.read(file);
    const groups = new Map<string, { parent: string; prefix: string }>();
    for (const g of text.matchAll(MAP_GROUP)) groups.set(g[1]!, { parent: g[2]!, prefix: g[3]! });
    const prefixOf = (name: string, depth = 0): string => {
      const g = groups.get(name);
      return g && depth < 8 ? joinRoute(prefixOf(g.parent, depth + 1), g.prefix) : "";
    };
    for (const call of text.matchAll(MAP_CALL)) {
      const afterPath = call.index + call[0].length;
      const lit = STRING_LITERAL.exec(text.slice(afterPath, afterPath + 400));
      if (!lit || text[afterPath] === "$") continue;
      const rest = text.slice(afterPath + lit[0].length).match(/^\s*,\s*([\s\S]{0,200})/)?.[1];
      if (rest === undefined) continue;
      const line = lineAt(text, call.index);
      const handler = handlerOf(rest, methods, file, line);
      if (!handler) continue;
      routes.push({
        verb: call[2]!.toUpperCase(),
        path: normalizeRoute(joinRoute(prefixOf(call[1]!), lit[1])),
        handler,
        framework: "aspnet",
      });
    }
  }
  return routes;
}

/** A method group (`Handlers.Get`) is that method; a lambda belongs to the method that maps it. */
function handlerOf(expr: string, methods: EntryCtx["symbols"], file: string, line: number): string | undefined {
  const group = /^([A-Za-z_][\w.]*)\s*[,)]/.exec(expr)?.[1];
  if (group) {
    const hits = methods.filter((m) => m.name === group.split(".").pop() && (m.qualified === group || m.qualified.endsWith(`.${group}`)));
    const here = hits.filter((m) => m.file === file);
    const pool = here.length === 1 ? here : hits;
    return pool.length === 1 ? pool[0]!.id : undefined;
  }
  const around = methods.filter((m) => m.file === file && m.line <= line && line <= m.end_line);
  return around.sort((a, b) => a.end_line - a.line - (b.end_line - b.line))[0]?.id;
}

export const aspnet: EntryExtractor = {
  name: "aspnet",
  detect: (files, read) =>
    files.some((f) => f.endsWith(".cs") && /\b(ControllerBase|ApiController)\b|\.Map(Get|Post|Put|Delete|Patch)\(/.test(read(f))),
  routes(ctx) {
    const covered = new Set(hisServerRoutes(ctx).map((r) => r.handler));
    return [...controllerRoutes(ctx, covered), ...minimalApiRoutes(ctx)];
  },
};
