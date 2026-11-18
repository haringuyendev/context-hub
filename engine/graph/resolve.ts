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

class Index {
  private byId = new Map<string, GSymbol>();
  private byName = new Map<string, GSymbol[]>();

  private files = new Set<string>();
  private importsByFile = new Map<string, TsImport[]>();
  /** simple supertype name -> classes naming it as a supertype */
  private implsByName = new Map<string, GSymbol[]>();
  private importCache = new Map<string, Set<string>>();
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
    for (const [id, sups] of input.supertypes) {
      const impl = this.byId.get(id);
      if (impl?.kind !== "class") continue;
      for (const name of new Set(sups.map(lastSegment))) push(this.implsByName, name, impl);
    }
  }

  /** `name` declared on a supertype of `owner` (never on `owner` itself). */
  private inheritedMember(owner: GSymbol, name: string): GSymbol | undefined {
    const visited = new Set([owner.id]);
    for (const sup of this.input.supertypes.get(owner.id) ?? []) {
      for (const t of this.types(lastSegment(sup))) {
        const m = this.memberOf(t, name, visited);
        if (m) return m;
      }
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
      const found = this.named(name).filter((s) => imported.has(s.file));
      if (found.length) return found.map((s) => ({ dst: s.id, reason: "import-resolved" }));
    }

    if (recv !== undefined && !SELF.has(recv)) {
      const visible = this.visibleModules(from, file);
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

  private visibleModules(from: GSymbol | undefined, file: string): Set<string> {
    return new Set([...(from ? [from.module] : []), ...(this.input.usings.get(file) ?? [])]);
  }

  private byReceiverType(typeName: string, name: string, from: GSymbol | undefined, file: string): Hit {
    let types = this.types(lastSegment(typeName));
    if (types.length > 1) {
      const visible = this.visibleModules(from, file);
      const narrowed = types.filter((t) => visible.has(t.module) || this.importedFiles(file, t.name).has(t.file));
      if (narrowed.length) types = narrowed;
    }
    const out: { dst: string; reason: EdgeReason }[] = [];
    for (const type of types) {
      const own = this.memberOf(type, name, new Set());
      if (own) out.push({ dst: own.id, reason: "receiver-type" });
      if (type.kind === "interface") {
        for (const impl of this.implementations(type).slice(0, MAX_FANOUT)) {
          const m = this.memberOf(impl, name, new Set());
          if (m) out.push({ dst: m.id, reason: "interface-fanout" });
        }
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
    for (const sup of this.input.supertypes.get(type.id) ?? []) {
      for (const t of this.types(lastSegment(sup))) {
        const m = this.memberOf(t, name, visited);
        if (m) return m;
      }
    }
    return undefined;
  }

  private implementations(iface: GSymbol): GSymbol[] {
    return this.implsByName.get(iface.name) ?? [];
  }

  /**
   * Files an import in `file` brings `name` from, following re-exports (`export { a } from`,
   * `export * from`) through barrels up to MAX_REEXPORT_DEPTH hops, cycle-safe.
   */
  private importedFiles(file: string, name: string): Set<string> {
    const cacheKey = `${file}\0${name}`;
    const cached = this.importCache.get(cacheKey);
    if (cached) return cached;
    const out = new Set<string>();
    const visited = new Set<string>([file]);
    let frontier = [file];
    for (let depth = 0; depth <= MAX_REEXPORT_DEPTH && frontier.length; depth++) {
      const next: string[] = [];
      for (const f of frontier) {
        for (const imp of this.importsByFile.get(f) ?? []) {
          const forwards = imp.names.includes(name) || imp.default === name || (depth > 0 && imp.names.includes("*"));
          if (!forwards) continue;
          for (const target of this.filesFor(f, imp.spec)) {
            if (visited.has(target)) continue;
            visited.add(target);
            out.add(target);
            next.push(target);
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
