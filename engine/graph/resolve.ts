import { posix } from "node:path";
import type { Loc } from "../types.ts";
import type { TsImport } from "../typescript.ts";
import type { EdgeReason, GEdge, GSymbol, GUnresolved } from "./types.ts";

export type ResolveInput = {
  symbols: GSymbol[];
  rawCalls: { from: string; callee: string; receiver?: string; receiverType?: string; loc: Loc }[];
  imports: TsImport[];
  /** C# file -> namespaces it brings in with `using`. */
  usings: Map<string, string[]>;
  /** class or interface symbol id -> names (simple or qualified) of the types it extends or implements. */
  supertypes: Map<string, string[]>;
};

const MAX_FANOUT = 32;
const MAX_REEXPORT_DEPTH = 5;
const PLAIN_RECEIVER = /^[A-Za-z_$][\w$]*(\.[A-Za-z_$][\w$]*)*$/;
const SELF = new Set(["this", "base", "super"]);
const TYPE_KINDS = new Set<GSymbol["kind"]>(["class", "interface"]);

type Hit = { dst: string; reason: EdgeReason }[] | GUnresolved["cause"];

/**
 * Turn raw calls into `calls` edges, trying the R20 tiers in order: same class or file; receiver type
 * (with interface fan-out, at most 32 implementations); TS import or C# `using`; unique-name guess
 * (low confidence, only for calls without a receiver). A call none of them settles is counted in
 * `unresolved` per calling symbol and cause, and adds no edge.
 */
export function resolveEdges(input: ResolveInput): { edges: GEdge[]; unresolved: GUnresolved[] } {
  const ix = new Index(input);
  const edges: GEdge[] = [];
  const seen = new Set<string>();
  const unresolved = new Map<string, GUnresolved>();
  for (const call of input.rawCalls) {
    const hit = ix.resolve(call);
    if (typeof hit === "string") {
      const key = `${call.from}\0${hit}`;
      const row = unresolved.get(key) ?? { symbol: call.from, cause: hit, count: 0 };
      row.count++;
      unresolved.set(key, row);
      continue;
    }
    for (const { dst, reason } of hit) {
      const key = `${call.from}\0${dst}`;
      if (seen.has(key)) continue;
      seen.add(key);
      edges.push({ src: call.from, dst, kind: "calls", confidence: reason === "name-unique-guess" ? "low" : "high", reason });
    }
  }
  return { edges, unresolved: [...unresolved.values()] };
}

const lastSegment = (name: string): string => name.replace(/<.*$/s, "").split(".").pop() ?? name;
const fileOf = (id: string): string => id.slice(0, id.indexOf("#"));
const withoutExt = (path: string): string => path.replace(/\.(d\.)?[cm]?[jt]sx?$/, "");

/** The types a possibly qualified name can mean: those matching on a namespace boundary, else all of them. */
export function qualifiedMatches(types: GSymbol[], typeName: string): GSymbol[] {
  if (!typeName.includes(".")) return types;
  const qualified = types.filter((t) => {
    const full = `${t.module}.${t.qualified}`;
    return full === typeName || full.endsWith(`.${typeName}`) || t.qualified === typeName;
  });
  return qualified.length ? qualified : types;
}

/** The single type left after keeping those in a visible module, an imported file or `fromFile`; undefined otherwise. */
export function visibleType(types: GSymbol[], visibleModules: Set<string>, importedFiles: Set<string>, fromFile?: string): GSymbol | undefined {
  const narrowed = types.filter((t) => visibleModules.has(t.module) || importedFiles.has(t.file) || t.file === fromFile);
  return narrowed.length === 1 ? narrowed[0] : undefined;
}

class Index {
  private byId = new Map<string, GSymbol>();
  private byName = new Map<string, GSymbol[]>();

  private files = new Set<string>();
  private importsByFile = new Map<string, TsImport[]>();
  /** interface symbol id -> classes whose supertype names resolve to it */
  private implsById = new Map<string, GSymbol[]>();
  private supertypeCache = new Map<string, GSymbol[]>();
  private importCache = new Map<string, Map<string, string>>();
  /** file path without extension -> files */
  private byBarePath = new Map<string, string[]>();
  private aliasCache = new Map<string, string[]>();

  constructor(private input: ResolveInput) {
    for (const s of input.symbols) {
      this.byId.set(s.id, s);
      push(this.byName, s.name, s);
      this.files.add(s.file);
    }
    for (const imp of input.imports) push(this.importsByFile, imp.file, imp);
    for (const file of new Set([...this.files, ...this.importsByFile.keys()])) push(this.byBarePath, withoutExt(file), file);
    for (const id of input.supertypes.keys()) {
      const impl = this.byId.get(id);
      if (impl?.kind !== "class") continue;
      for (const sup of this.supertypesOf(impl)) if (sup.kind === "interface") push(this.implsById, sup.id, impl);
    }
  }

  /** `name` declared on a supertype of `owner` (never on `owner` itself). */
  private inheritedMember(owner: GSymbol, name: string): GSymbol | undefined {
    const visited = new Set([owner.id]);
    for (const t of this.supertypesOf(owner)) {
      const m = this.memberOf(t, name, visited);
      if (m) return m;
    }
    return undefined;
  }

  resolve(call: ResolveInput["rawCalls"][number]): Hit {
    const name = lastSegment(call.callee);
    const from = this.byId.get(call.from);
    const file = from?.file ?? fileOf(call.from);
    const recv = call.receiver;
    if (recv !== undefined && !PLAIN_RECEIVER.test(recv)) return "dynamic";

    if (recv === undefined || SELF.has(recv)) {
      const owner = from && this.ownerOf(from);
      const isBase = recv === "base" || recv === "super";
      const member = owner && !isBase && this.byId.get(`${owner.id}.${name}`);
      if (member) return [{ dst: member.id, reason: "same-class" }];
      const inherited = owner && this.inheritedMember(owner, name);
      if (inherited && inherited.id !== call.from) return [{ dst: inherited.id, reason: "receiver-type" }];
      if (recv === undefined) {
        const local = this.named(name).filter((s) => s.file === file && s.id !== call.from);
        if (local.length) return local.map((s) => ({ dst: s.id, reason: "same-file" }));
      }
    }

    if (call.receiverType) return this.byReceiverType(call.receiverType, name, from, file);

    const key = recv === undefined ? name : recv.split(".")[0]!;
    const imported = this.importedFiles(file, key);
    if (imported.size) {
      const found = [...imported].flatMap(([f, local]) => this.named(recv === undefined ? local : name).filter((s) => s.file === f));
      if (found.length) return found.map((s) => ({ dst: s.id, reason: "import-resolved" }));
    }

    if (recv !== undefined && !SELF.has(recv)) {
      const visible = this.visibleModules(from?.module, file);
      const members = this.types(lastSegment(recv))
        .filter((t) => visible.has(t.module))
        .map((t) => this.byId.get(`${t.id}.${name}`))
        .filter((m): m is GSymbol => !!m);
      if (members.length) return members.map((m) => ({ dst: m.id, reason: "using-visible" }));
      return "unknown-receiver";
    }

    if (recv === undefined) {
      const all = this.named(name).filter((s) => s.id !== call.from);
      if (all.length === 1) return [{ dst: all[0]!.id, reason: "name-unique-guess" }];
      if (all.length === 0) return "external";
    }
    return "unknown-receiver";
  }

  private named(name: string): GSymbol[] {
    return this.byName.get(name) ?? [];
  }

  private types(name: string): GSymbol[] {
    return this.named(name).filter((s) => TYPE_KINDS.has(s.kind));
  }

  /** The class or interface a member is declared in, found by its qualified name in the same file. */
  private ownerOf(sym: GSymbol): GSymbol | undefined {
    const dot = sym.qualified.lastIndexOf(".");
    if (dot < 0) return undefined;
    const owner = this.byId.get(`${sym.file}#${sym.qualified.slice(0, dot)}`);
    return owner && TYPE_KINDS.has(owner.kind) ? owner : undefined;
  }

  private visibleModules(module: string | undefined, file: string): Set<string> {
    return new Set([...(module !== undefined ? [module] : []), ...(this.input.usings.get(file) ?? [])]);
  }

  /**
   * The one type `typeName` means where `module`/`file` use it: a single same-named type, or the
   * single one left after keeping types in visible namespaces or imported files.
   */
  private typeFor(typeName: string, module: string | undefined, file: string): GSymbol | "none" | "ambiguous" {
    const types = qualifiedMatches(this.types(lastSegment(typeName)), typeName);
    if (types.length === 0) return "none";
    if (types.length === 1) return types[0]!;
    const imported = new Set(this.importedFiles(file, types[0]!.name).keys());
    return visibleType(types, this.visibleModules(module, file), imported) ?? "ambiguous";
  }

  /** Supertypes of a type that resolve to exactly one symbol from the type's own module and file. */
  private supertypesOf(type: GSymbol): GSymbol[] {
    const cached = this.supertypeCache.get(type.id);
    if (cached) return cached;
    const found: GSymbol[] = [];
    for (const sup of this.input.supertypes.get(type.id) ?? []) {
      const t = this.typeFor(sup, type.module, type.file);
      if (typeof t !== "string" && t.id !== type.id) found.push(t);
    }
    this.supertypeCache.set(type.id, found);
    return found;
  }

  private byReceiverType(typeName: string, name: string, from: GSymbol | undefined, file: string): Hit {
    const type = this.typeFor(typeName, from?.module, file);
    if (type === "none") return "external";
    if (type === "ambiguous") return "unknown-receiver";
    const out: { dst: string; reason: EdgeReason }[] = [];
    const own = this.memberOf(type, name, new Set());
    if (own) out.push({ dst: own.id, reason: "receiver-type" });
    if (type.kind === "interface") {
      for (const impl of (this.implsById.get(type.id) ?? []).slice(0, MAX_FANOUT)) {
        const m = this.memberOf(impl, name, new Set());
        if (m) out.push({ dst: m.id, reason: "interface-fanout" });
      }
    }
    return out.length ? out : "external";
  }

  /** The member `name` of a type, looked up on the type then its supertypes. */
  private memberOf(type: GSymbol, name: string, visited: Set<string>): GSymbol | undefined {
    if (visited.has(type.id)) return undefined;
    visited.add(type.id);
    const own = this.byId.get(`${type.id}.${name}`);
    if (own) return own;
    for (const t of this.supertypesOf(type)) {
      const m = this.memberOf(t, name, visited);
      if (m) return m;
    }
    return undefined;
  }

  /**
   * Files an import in `file` brings `name` from, each with the name it has there, following
   * re-exports (`export { a } from`, `export { b as c } from`, `export * from`) through barrels up to
   * MAX_REEXPORT_DEPTH hops, cycle-safe.
   */
  private importedFiles(file: string, name: string): Map<string, string> {
    const cacheKey = `${file}\0${name}`;
    const cached = this.importCache.get(cacheKey);
    if (cached) return cached;
    const out = new Map<string, string>();
    const visited = new Set<string>([`${file}\0${name}`]);
    let frontier: [string, string][] = [[file, name]];
    for (let depth = 0; depth <= MAX_REEXPORT_DEPTH && frontier.length; depth++) {
      const next: [string, string][] = [];
      for (const [f, n] of frontier) {
        for (const imp of this.importsByFile.get(f) ?? []) {
          const aliased = depth > 0 ? imp.aliases?.[n] : undefined;
          const local = aliased ?? n;
          const forwards = aliased !== undefined || imp.names.includes(n) || imp.default === n || (depth > 0 && imp.names.includes("*"));
          if (!forwards) continue;
          for (const target of this.filesFor(f, imp.spec)) {
            const key = `${target}\0${local}`;
            if (visited.has(key)) continue;
            visited.add(key);
            if (!out.has(target)) out.set(target, local);
            next.push([target, local]);
          }
        }
      }
      frontier = next;
    }
    this.importCache.set(cacheKey, out);
    return out;
  }

  /** Files an import spec points at; relative specs by exact path, aliases by path suffix. Cached. */
  private filesFor(importer: string, spec: string): string[] {
    if (spec.startsWith(".")) {
      const target = posix.join(posix.dirname(importer), spec);
      return [...(this.byBarePath.get(target) ?? []), ...(this.byBarePath.get(`${target}/index`) ?? [])];
    }
    const cached = this.aliasCache.get(spec);
    if (cached) return cached;
    const tail = spec.replace(/^[@~#]\//, "");
    const found: string[] = [];
    if (tail !== spec || spec.includes("/")) {
      // not a bare package name
      for (const [bare, files] of this.byBarePath) {
        if (bare === tail || bare.endsWith(`/${tail}`) || bare.endsWith(`/${tail}/index`)) found.push(...files);
      }
    }
    this.aliasCache.set(spec, found);
    return found;
  }
}

function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const list = map.get(key);
  if (list) list.push(value);
  else map.set(key, [value]);
}
