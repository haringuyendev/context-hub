import { createHash } from "node:crypto";
import { dirname } from "node:path";
import { loadConfig } from "../config.ts";
import { initParser, parseCSharp, type ParseResult } from "../csharp.ts";
import type { Warning } from "../types.ts";
import { initTypeScript, parseTypeScript, type TsImport, type TsParseResult } from "../typescript.ts";
import { extractContracts } from "./contracts.ts";
import { diEdges } from "./di.ts";
import { entityGraph } from "./entities.ts";
import { ENTRY_EXTRACTORS, routeEdges } from "./entry.ts";
import { computeFlows, moduleOf } from "./flows.ts";
import { mediatrEdges } from "./mediatr.ts";
import { resolveEdges } from "./resolve.ts";
import { resolveSpec, type EntryCtx } from "./route-path.ts";
import type { GEdge, GEntity, GFile, GRoute, GSymbol, Graph } from "./types.ts";

type Parsed = ParseResult | TsParseResult;

/** The previous run: its graph and the content hash of every file it saw. */
export type GraphPrev = { graph: Graph; hashes: Map<string, string> };

/** Where parse results live between runs; keys name a file and its content hash. */
export type ParseStore = { get(key: string): Parsed | undefined; put(key: string, value: Parsed): void };

export type BuildGraphResult = {
  graph: Graph;
  mode: "full" | "incremental";
  /** Source files affected and re-resolved: all of them in `full`, the changed files and their dependents in `incremental`. */
  reparsed: number;
  /** Files with a syntax error (or too large); the rest of the repo is still indexed. */
  warnings: Warning[];
  /** Content hash (sha256, first 16 hex chars) of every file the graph depends on; pass as `prev.hashes` next time. */
  hashes: Map<string, string>;
};

const FULL_MIN_FILES = 50;
/** Pseudo path in `hashes` that stands for the repo config. */
const CONFIG_KEY = "\0config";
const MEMO_LIMIT = 20000;
const SOURCE = /\.(cs|tsx?)$/;
/** Files the graph reads: sources, and the ones the extractors look at (schema, project, plain JS). */
const TRACKED = /\.(cs|tsx?|prisma|csproj|[cm]?jsx?)$/;

const memo = new Map<string, Parsed>();
/** Parse results kept for the life of the process, so a second run in it reparses only what changed. */
export const memoryStore: ParseStore = {
  get: (key) => {
    const hit = memo.get(key);
    return hit ? structuredClone(hit) : undefined;
  },
  put: (key, value) => {
    if (memo.size >= MEMO_LIMIT) memo.clear();
    memo.set(key, structuredClone(value));
  },
};

const sha16 = (text: string): string => createHash("sha256").update(text).digest("hex").slice(0, 16);
const cmp = (a: string, b: string): number => (a < b ? -1 : a > b ? 1 : 0);
const languageOf = (file: string): GFile["language"] => (file.endsWith(".cs") ? "csharp" : "typescript");
const importsOf = (p: Parsed): TsImport[] => ("imports" in p ? p.imports : []);

/** The repo's `.csproj` folder a C# file sits in, else its top-level folder. */
function projectOf(file: string, dirsWithProject: Set<string>): string {
  for (let dir = dirname(file); ; dir = dirname(dir)) {
    if (dirsWithProject.has(dir)) return dir;
    if (dir === "." || dir === "/" || dir === "") break;
  }
  const i = file.indexOf("/");
  return i < 0 ? "" : file.slice(0, i);
}

/** `Base`, `IFoo` from `class A : Base, IFoo` (C#) or `class A extends Base implements IFoo` (TypeScript). */
function supertypesOf(signature: string, csharp: boolean): string[] {
  const clean = signature.replace(/<[^<>]*>/g, "").replace(/<[^<>]*>/g, "");
  const names = csharp
    ? (/:\s*([^{]+)$/.exec(clean)?.[1] ?? "").split(",")
    : [/\bextends\s+([^{]+?)(?=\bimplements\b|$)/.exec(clean)?.[1] ?? "", /\bimplements\s+([^{]+)$/.exec(clean)?.[1] ?? ""].flatMap((s) => s.split(","));
  return names.map((n) => n.trim().replace(/\s+where\s.*$/, "")).filter((n) => /^[\w$.]+$/.test(n));
}

/**
 * The code graph of a repository: files, symbols, edges, routes, entities, flows, unresolved calls and HTTP contracts.
 * With `prev`, only the files that changed (or were deleted) and the files that depend on them (TypeScript importers,
 * C# files of the same project) are parsed and resolved again; the rest comes from `store`. The global passes run
 * over every file either way, so the two paths give the same graph. More than half the files affected, in a repo of
 * 50 files or more, falls back to a full rebuild. The graph keeps pointers and names, never source text.
 */
export async function buildGraph(
  repoRoot: string,
  files: string[],
  read: (file: string) => string,
  prev?: GraphPrev,
  store: ParseStore = memoryStore,
): Promise<BuildGraphResult> {
  await initParser();
  await initTypeScript();
  const all = [...new Set(files)].sort(cmp);
  const texts = new Map<string, string>();
  const text = (f: string): string => {
    let t = texts.get(f);
    if (t === undefined) {
      try {
        t = read(f);
      } catch {
        t = "";
      }
      texts.set(f, t);
    }
    return t;
  };

  const hashes = new Map<string, string>();
  for (const f of all) if (TRACKED.test(f)) hashes.set(f, sha16(text(f)));
  // the graph also depends on the repo config (conventions, feature regex, excludes); a change there re-resolves everything
  hashes.set(CONFIG_KEY, sha16(JSON.stringify(loadConfig(repoRoot))));
  const sources = [...hashes.keys()].filter((f) => SOURCE.test(f));
  const keyOf = (f: string) => `${f}\0${hashes.get(f)}`;

  const parsed = new Map<string, Parsed>();
  const fresh = new Set<string>();
  const parseFresh = (f: string): void => {
    const result = f.endsWith(".cs") ? parseCSharp(f, text(f), { receivers: true }) : parseTypeScript(f, text(f), f.endsWith(".tsx"));
    parsed.set(f, result);
    store.put(keyOf(f), result);
    fresh.add(f);
  };

  let mode: BuildGraphResult["mode"] = "full";
  let reparsed = sources.length;
  if (prev) {
    const changed = [...hashes].filter(([f, h]) => prev.hashes.get(f) !== h).map(([f]) => f);
    const deleted = [...prev.hashes.keys()].filter((f) => !hashes.has(f));
    const roots = new Set([...changed, ...deleted]);
    // files the source passes resolve against: the current ones plus the deleted ones (an import of a deleted file is stale)
    const known = new Set([...hashes.keys(), ...deleted]);
    const dirsWithProject = new Set([...known].filter((f) => f.endsWith(".csproj")).map((f) => dirname(f)));

    const rootSources = [...roots].filter((f) => SOURCE.test(f));
    for (const f of sources) {
      const hit = roots.has(f) ? undefined : store.get(keyOf(f));
      if (hit) parsed.set(f, hit);
      else if (roots.has(f)) parseFresh(f);
    }
    const missing = sources.filter((f) => !parsed.has(f));

    if (roots.size === 0 && missing.length === 0) {
      return { graph: prev.graph, mode: "incremental", reparsed: 0, warnings: warningsOf(parsed), hashes };
    }
    for (const f of missing) parseFresh(f);

    const affected = new Set(rootSources.filter((f) => hashes.has(f)));
    const rootProjects = new Set(rootSources.filter((f) => f.endsWith(".cs")).map((f) => projectOf(f, dirsWithProject)));
    for (const f of sources) {
      if (f.endsWith(".cs")) {
        if (rootProjects.has(projectOf(f, dirsWithProject))) affected.add(f);
      } else {
        for (const imp of importsOf(parsed.get(f)!)) {
          const target = resolveSpec(f, imp.spec, known);
          if (target && roots.has(target)) affected.add(f);
        }
      }
    }
    if (all.length >= FULL_MIN_FILES && affected.size > all.length / 2) {
      for (const f of sources) if (!fresh.has(f)) parseFresh(f);
    } else {
      mode = "incremental";
      reparsed = affected.size;
    }
  } else {
    for (const f of sources) parseFresh(f);
  }

  const graph = assemble(repoRoot, all, sources, hashes, parsed, text);
  return { graph, mode, reparsed, warnings: warningsOf(parsed), hashes };
}

function warningsOf(parsed: Map<string, Parsed>): Warning[] {
  const out: Warning[] = [];
  for (const [file, p] of parsed) if (p.warning) out.push({ file, reason: p.warning.reason });
  return out.sort((a, b) => cmp(a.file, b.file) || cmp(a.reason, b.reason));
}

function assemble(
  repoRoot: string,
  allFiles: string[],
  sources: string[],
  hashes: Map<string, string>,
  parsed: Map<string, Parsed>,
  text: (file: string) => string,
): Graph {
  const symbols: GSymbol[] = [];
  const supertypes = new Map<string, string[]>();
  const usings = new Map<string, string[]>();
  const imports: TsImport[] = [];
  const rawCalls: ParseResult["rawCalls"] = [];
  for (const file of sources) {
    const result = parsed.get(file)!;
    const csharp = file.endsWith(".cs");
    rawCalls.push(...result.rawCalls);
    imports.push(...importsOf(result));
    const body = csharp ? text(file) : "";
    const module = moduleOf(file, csharp ? /namespace\s+([\w.]+)/.exec(body)?.[1] : undefined);
    if (csharp) usings.set(file, [...body.matchAll(/^\s*using\s+([\w.]+)\s*;/gm)].map((m) => m[1]!));
    for (const s of result.symbols) {
      const qualified = s.container ? `${s.container}.${s.name}` : s.name;
      symbols.push({ id: s.id, kind: s.kind, name: s.name, qualified, file, line: s.loc.line, end_line: s.loc.end_line ?? s.loc.line, module });
      if (s.kind === "class" || s.kind === "interface") {
        const supers = supertypesOf(s.signature, csharp);
        if (supers.length) supertypes.set(s.id, supers);
      }
    }
  }

  const ctx: EntryCtx = { symbols, parsed, files: allFiles, read: text, cfg: loadConfig(repoRoot) };
  const routes: GRoute[] = [];
  for (const e of ENTRY_EXTRACTORS) if (e.detect(allFiles, text)) routes.push(...e.routes(ctx));
  const calls = resolveEdges({ symbols, rawCalls, imports, usings, supertypes });
  const { entities, edges: entityEdges } = entityGraph(ctx);
  // MediatR hops must be in the graph before flows are walked, or a handler's flow stops at the Send call
  const edgeList: GEdge[] = [
    ...calls.edges,
    ...mediatrEdges({ symbols, rawCalls, read: text }),
    ...routeEdges(routes),
    ...diEdges(ctx),
    ...entityEdges,
  ];
  const seen = new Set<string>();
  const edges = edgeList.filter((e) => {
    const key = `${e.src}\0${e.dst}\0${e.kind}\0${e.confidence}\0${e.reason}`;
    return seen.has(key) ? false : (seen.add(key), true);
  });

  const sortedSymbols = symbols.sort((a, b) => cmp(a.file, b.file) || a.line - b.line || cmp(a.id, b.id));
  edges.sort((a, b) => cmp(a.src, b.src) || cmp(a.dst, b.dst) || cmp(a.kind, b.kind) || cmp(a.reason, b.reason));
  routes.sort((a, b) => cmp(a.path, b.path) || cmp(a.verb, b.verb) || cmp(a.handler, b.handler));
  const sortedEntities = [...entities].sort((a: GEntity, b: GEntity) => cmp(a.id, b.id));
  const flows = computeFlows({ symbols: sortedSymbols, edges, routes, entities: sortedEntities, rawCalls });
  const contracts = extractContracts({ routes, symbols: sortedSymbols, parsed, read: text })
    .sort((a, b) => cmp(a.symbol, b.symbol) || cmp(a.role, b.role) || cmp(a.verb, b.verb) || cmp(a.path, b.path));
  const unresolved = [...calls.unresolved].sort((a, b) => cmp(a.symbol, b.symbol) || cmp(a.cause, b.cause));

  return {
    files: sources.map((path) => ({ path, language: languageOf(path), hash: hashes.get(path)! })),
    symbols: sortedSymbols,
    edges,
    routes,
    entities: sortedEntities,
    flows,
    unresolved,
    contracts,
  };
}
