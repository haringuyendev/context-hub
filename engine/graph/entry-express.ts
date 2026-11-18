import type { TsParseResult } from "../typescript.ts";
import { joinRoute, lineAt, normalizeRoute, resolveSpec, type EntryCtx, type EntryExtractor } from "./route-path.ts";
import type { GRoute } from "./types.ts";

const ROUTER_DECL = /\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=;]+)?=\s*(express\s*\(\s*\)|(?:express\.)?Router\s*\()/g;
const VERB_CALL = /\b([A-Za-z_$][\w$]*)\.(get|post|put|patch|delete)\(\s*(?:(["'])((?:(?!\3).)*)\3|`([^`$]*)`)/g;
const IDENT = "[A-Za-z_$][\\w$]*";
const MOUNT_CONST = new RegExp(`\\b(${IDENT})\\.use\\(\\s*(?:(["'])((?:(?!\\2).)*)\\2|\`([^\`$]*)\`)\\s*,\\s*(?:[^,()]+,\\s*)*(${IDENT})\\s*\\)`, "g");
const MOUNT_BARE = new RegExp(`\\b(${IDENT})\\.use\\(\\s*(${IDENT})\\s*\\)`, "g");
const MOUNT_DYNAMIC = new RegExp(`\\b(${IDENT})\\.use\\(\\s*[^"'\`\\s)][^,()]*,\\s*(?:[^,()]+,\\s*)*(${IDENT})\\s*\\)`, "g");
const MAX_DEPTH = 8;

type Call = { receiver: string; verb: string; path: string; line: number; end: number; handler?: string };
type Node = { file: string; name: string };
/** `prefix` null: mounted under a path that is not a constant. */
type Mount = { parent: Node; child: Node; prefix: string | null };

const keyOf = (n: Node): string => `${n.file}\0${n.name}`;

/** Express `app`/`Router()` handlers, with the prefixes the routers are mounted under. */
export const express: EntryExtractor = {
  name: "express",
  detect: (files, read) => files.some((f) => /\.[cm]?[jt]sx?$/.test(f) && /\b(express\s*\(|Router\s*\()/.test(read(f))),
  routes(ctx) {
    const files = new Set(ctx.parsed.keys());
    const routers = new Map<string, Set<string>>();
    const apps = new Set<string>(); // `express()` apps: their routes keep the local path, a `Router()` needs a recognised mount
    for (const file of files) {
      if (!/\.[cm]?[jt]sx?$/.test(file)) continue;
      const decls = [...ctx.read(file).matchAll(ROUTER_DECL)];
      for (const d of decls) if (/^express\s*\(/.test(d[2]!)) apps.add(keyOf({ file, name: d[1]! }));
      if (decls.length) routers.set(file, new Set(decls.map((d) => d[1]!)));
    }
    const mounts = mountsOf(ctx, routers, files);
    const prefixesOf = (node: Node, depth = 0): (string | null)[] => {
      const parents = mounts.filter((m) => keyOf(m.child) === keyOf(node));
      if (parents.length === 0) return apps.has(keyOf(node)) ? [""] : [null];
      if (depth >= MAX_DEPTH) return [null];
      return parents.flatMap((m) => prefixesOf(m.parent, depth + 1).map((p) => (p === null || m.prefix === null ? null : joinRoute(p, m.prefix))));
    };

    const routes: GRoute[] = [];
    for (const [file, names] of routers) {
      const text = ctx.read(file);
      const calls: Call[] = [...text.matchAll(VERB_CALL)]
        .filter((m) => names.has(m[1]!))
        .map((m) => ({ receiver: m[1]!, verb: m[2]!, path: m[4] ?? m[5]!, line: lineAt(text, m.index), end: m.index + m[0].length }));
      const inline = inlineHandlers(ctx, file);
      for (const sym of inline) {
        const call = calls.filter((c) => c.verb === sym.verb && c.path === sym.path && c.line <= sym.line).at(-1);
        if (call) call.handler = sym.id; // the last inline function of a call is the handler, earlier ones middleware
      }
      for (const call of calls) {
        const handler = call.handler ?? namedHandler(ctx, file, text.slice(call.end, call.end + 300), files);
        if (!handler) continue;
        for (const prefix of prefixesOf({ file, name: call.receiver })) {
          if (prefix === null) continue;
          routes.push({ verb: call.verb.toUpperCase(), path: normalizeRoute(joinRoute(prefix, call.path)), handler, framework: "express" });
        }
      }
    }
    return dedupe(routes);
  },
};

function mountsOf(ctx: EntryCtx, routers: Map<string, Set<string>>, files: Set<string>): Mount[] {
  const mounts: Mount[] = [];
  for (const [file, names] of routers) {
    const text = ctx.read(file);
    const add = (parent: string, child: string, prefix: string | null): void => {
      const node = names.has(parent) ? routerNamed(ctx, file, child, routers, files) : undefined;
      if (node) mounts.push({ parent: { file, name: parent }, child: node, prefix });
    };
    for (const m of text.matchAll(MOUNT_CONST)) add(m[1]!, m[5]!, m[3] ?? m[4]!);
    for (const m of text.matchAll(MOUNT_BARE)) add(m[1]!, m[2]!, "");
    for (const m of text.matchAll(MOUNT_DYNAMIC)) add(m[1]!, m[2]!, null);
  }
  return mounts;
}

/** The router `name` refers to in `file`: declared there, or imported from a file that declares one. */
function routerNamed(ctx: EntryCtx, file: string, name: string, routers: Map<string, Set<string>>, files: Set<string>): Node | undefined {
  if (routers.get(file)?.has(name)) return { file, name };
  const parsed = ctx.parsed.get(file) as TsParseResult | undefined;
  for (const imp of parsed?.imports ?? []) {
    const named = imp.names.includes(name);
    if (!named && imp.default !== name) continue;
    const target = resolveSpec(file, imp.spec, files);
    const declared = target ? routers.get(target) : undefined;
    if (!target || !declared) continue;
    if (named && declared.has(name)) return { file: target, name };
    const exported = /export\s+default\s+([A-Za-z_$][\w$]*)/.exec(ctx.read(target))?.[1];
    if (imp.default === name) return exported && declared.has(exported) ? { file: target, name: exported } : declared.size === 1 ? { file: target, name: [...declared][0]! } : undefined;
  }
  return undefined;
}

/** Inline handlers the TypeScript parser made symbols for: `<file>#<module>.get /x:12`. */
function inlineHandlers(ctx: EntryCtx, file: string): { id: string; verb: string; path: string; line: number }[] {
  const prefix = `${file}#<module>.`;
  const out: { id: string; verb: string; path: string; line: number }[] = [];
  for (const s of ctx.symbols) {
    if (s.file !== file || !s.id.startsWith(prefix)) continue;
    const hit = /^(\w+) (.*):(\d+)$/.exec(s.id.slice(prefix.length));
    if (hit) out.push({ id: s.id, verb: hit[1]!, path: hit[2]!, line: Number(hit[3]) });
  }
  return out;
}

/** `router.get("/x", auth, listUsers)`: the last argument when it is a plain identifier of this file or an import. */
function namedHandler(ctx: EntryCtx, file: string, after: string, files: Set<string>): string | undefined {
  const name = /^\s*,\s*(?:[\w$.]+\s*,\s*)*([A-Za-z_$][\w$]*)\s*\)/.exec(after)?.[1];
  if (!name) return undefined;
  const own = `${file}#${name}`;
  if (ctx.symbols.some((s) => s.id === own)) return own;
  const parsed = ctx.parsed.get(file) as TsParseResult | undefined;
  for (const imp of parsed?.imports ?? []) {
    if (!imp.names.includes(name) && imp.default !== name) continue;
    const target = resolveSpec(file, imp.spec, files);
    const id = target && `${target}#${name}`;
    if (id && ctx.symbols.some((s) => s.id === id)) return id;
  }
  return undefined;
}

function dedupe(routes: GRoute[]): GRoute[] {
  const seen = new Set<string>();
  return routes.filter((r) => {
    const key = `${r.verb} ${r.path} ${r.handler}`;
    return !seen.has(key) && !!seen.add(key);
  });
}
