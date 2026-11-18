import type { Symbol } from "../types.ts";
import { joinRoute, linesOf, normalizeRoute, type EntryExtractor } from "./route-path.ts";
import type { GRoute } from "./types.ts";

const VERBS = ["Get", "Post", "Put", "Patch", "Delete"];
/** A line holding nothing but one decorator: `@Get(":id")`. */
const DECORATOR_ONLY = /^\s*@[\w.]+\s*(\(.*\))?\s*$/;

/** Path argument of `@Name(...)` in `text`: a string, or null when it is not a constant. Undefined when absent. */
function decoratorPath(text: string, name: string): string | null | undefined {
  const hit = new RegExp(`@${name}\\b\\s*(?:\\(([^)]*)\\))?`).exec(text);
  if (!hit) return undefined;
  const args = hit[1]?.trim() ?? "";
  if (args === "") return "";
  const lit = /^(["'`])((?:(?!\1).)*)\1/.exec(args) ?? /\bpath\s*:\s*(["'`])((?:(?!\1).)*)\1/.exec(args);
  return lit && !lit[2]!.includes("${") ? lit[2]! : null;
}

export const nest: EntryExtractor = {
  name: "nest",
  detect: (files, read) => files.some((f) => /\.tsx?$/.test(f) && /@Controller\b/.test(read(f))),
  routes(ctx) {
    const lines = linesOf(ctx.read);
    const routes: GRoute[] = [];
    for (const [file, parsed] of ctx.parsed) {
      if (!/\.tsx?$/.test(file)) continue;
      const text = lines(file);
      for (const cls of parsed.symbols.filter((s) => s.kind === "class" && s.attributes.includes("Controller"))) {
        const header = classHeader(text, cls);
        const prefix = decoratorPath(header, "Controller");
        if (prefix === null || prefix === undefined) continue;
        for (const m of parsed.symbols.filter((s) => s.kind === "method" && s.container === cls.name)) {
          const above = methodDecorators(text, m);
          for (const verb of VERBS.filter((v) => m.attributes.includes(v))) {
            const path = decoratorPath(above, verb);
            if (path === null || path === undefined) continue;
            routes.push({ verb: verb.toUpperCase(), path: normalizeRoute(joinRoute(prefix, path)), handler: m.id, framework: "nest" });
          }
        }
      }
    }
    return routes;
  },
};

/** The class's lines from its first decorator to the `class` keyword. */
function classHeader(text: string[], cls: Symbol): string {
  const out: string[] = [];
  for (let i = cls.loc.line - 1; i < text.length; i++) {
    out.push(text[i]!);
    if (/\bclass\b/.test(text[i]!)) break;
  }
  return out.join("\n");
}

/** The decorator lines directly above a method, plus the method's own line (`@Get() list() {`). */
function methodDecorators(text: string[], m: Symbol): string {
  const out = [text[m.loc.line - 1] ?? ""];
  for (let i = m.loc.line - 2; i >= 0 && DECORATOR_ONLY.test(text[i]!); i--) out.unshift(text[i]!);
  return out.join("\n");
}
