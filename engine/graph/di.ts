import { paramTypes, splitTopLevel } from "../extract/util.ts";
import type { TsParseResult } from "../typescript.ts";
import { resolveSpec, type EntryCtx } from "./route-path.ts";
import type { GEdge, GSymbol } from "./types.ts";

const REGISTRATION = /\b(?:AddScoped|AddTransient|AddSingleton)\s*<\s*([\w.]+(?:<[^<>]*>)?)\s*,\s*([\w.]+(?:<[^<>]*>)?)\s*>\s*\(/g;
const USING = /^\s*(?:global\s+)?using\s+(?:static\s+)?([\w.]+)\s*;/gm;
const TYPE_KINDS = new Set<GSymbol["kind"]>(["class", "interface"]);

const lastSegment = (name: string): string => name.split(".").pop() ?? name;
/** `IRepo<T>?` -> `IRepo`; `A.B[]` -> `A.B`. */
const bareType = (text: string): string => text.replace(/<.*$/s, "").replace(/[?\[\]\s]+$/g, "").trim();

/** Finds the one class or interface a type name written in some file refers to; undefined when none or several qualify. */
export type TypeFinder = (typeName: string, fromFile: string) => GSymbol | undefined;

export function typeFinder(ctx: EntryCtx): TypeFinder {
  const byName = new Map<string, GSymbol[]>();
  const moduleOfFile = new Map<string, string>();
  for (const s of ctx.symbols) {
    moduleOfFile.set(s.file, s.module);
    if (!TYPE_KINDS.has(s.kind)) continue;
    const list = byName.get(s.name);
    if (list) list.push(s);
    else byName.set(s.name, [s]);
  }
  const files = new Set(ctx.parsed.keys());
  const visibleCache = new Map<string, Set<string>>();
  const visibleModules = (file: string): Set<string> => {
    let seen = visibleCache.get(file);
    if (!seen) {
      seen = new Set([moduleOfFile.get(file) ?? ""]);
      if (file.endsWith(".cs")) for (const m of ctx.read(file).matchAll(USING)) seen.add(m[1]!);
      visibleCache.set(file, seen);
    }
    return seen;
  };
  const importedFiles = (file: string, name: string): Set<string> => {
    const out = new Set<string>();
    for (const imp of (ctx.parsed.get(file) as TsParseResult | undefined)?.imports ?? []) {
      if (!imp.names.includes(name) && imp.default !== name) continue;
      const target = resolveSpec(file, imp.spec, files);
      if (target) out.add(target);
    }
    return out;
  };

  return (typeName, fromFile) => {
    const name = bareType(typeName);
    let types = byName.get(lastSegment(name)) ?? [];
    if (name.includes(".")) {
      const exact = types.filter((t) => {
        const full = `${t.module}.${t.qualified}`;
        return full === name || full.endsWith(`.${name}`) || t.qualified === name;
      });
      if (exact.length) types = exact;
    }
    if (types.length <= 1) return types[0];
    const visible = visibleModules(fromFile);
    const imported = importedFiles(fromFile, lastSegment(name));
    const narrowed = types.filter((t) => t.file === fromFile || visible.has(t.module) || imported.has(t.file));
    return narrowed.length === 1 ? narrowed[0] : undefined;
  };
}

/** Parameter type names of a TS constructor signature: `constructor(private readonly a: A, @Inject(T) b?: B<C>)`. */
function tsParamTypes(signature: string): string[] {
  const open = signature.indexOf("(");
  const close = signature.lastIndexOf(")");
  if (open < 0 || close < open) return [];
  const out: string[] = [];
  for (const param of splitTopLevel(signature.slice(open + 1, close))) {
    const plain = param.replace(/@\w+\([^)]*\)\s*/g, "").replace(/\s*=[^=>].*$/s, "");
    const hit = /^[^:]*:\s*([A-Za-z_$][\w$.]*)\s*(?:<.*>)?(?:\[\])?$/s.exec(plain.trim());
    if (hit) out.push(hit[1]!);
  }
  return out;
}

/**
 * `injects` edges. A DI registration `AddScoped<I, T>` links the interface to the class that serves it
 * (`di-registration`); a constructor parameter links the class that takes it to the parameter's type (`ctor-param`).
 * Types the repo does not define, or that two namespaces both define, give no edge.
 */
export function diEdges(ctx: EntryCtx): GEdge[] {
  const find = typeFinder(ctx);
  const edges: GEdge[] = [];
  const seen = new Set<string>();
  const add = (src: string, dst: string, reason: "di-registration" | "ctor-param"): void => {
    const key = `${src}\0${dst}\0${reason}`;
    if (src === dst || seen.has(key)) return;
    seen.add(key);
    edges.push({ src, dst, kind: "injects", confidence: "high", reason });
  };

  for (const file of ctx.parsed.keys()) {
    if (!file.endsWith(".cs")) continue;
    for (const m of ctx.read(file).matchAll(REGISTRATION)) {
      const [iface, impl] = [find(m[1]!, file), find(m[2]!, file)];
      if (iface && impl) add(iface.id, impl.id, "di-registration");
    }
  }

  const classIds = new Set(ctx.symbols.filter((s) => s.kind === "class").map((s) => s.id));
  for (const [file, parsed] of ctx.parsed) {
    const isCs = file.endsWith(".cs");
    for (const ctor of parsed.symbols.filter((s) => s.kind === "ctor" && s.container)) {
      const owner = `${file}#${ctor.container}`;
      if (!classIds.has(owner)) continue;
      for (const type of isCs ? paramTypes(ctor.signature) : tsParamTypes(ctor.signature)) {
        const target = find(type, file);
        if (target) add(owner, target.id, "ctor-param");
      }
    }
  }
  return edges;
}
