/**
 * The `hub` mode `overview`: what to read before editing one symbol or one file, in one answer. Built from the raw
 * queries behind hub_symbol, hub_impact and hub_file (never from their paged replies): callers and callees, the
 * blast radius one level out, the last changes, notes and knowledge. `q` is a symbol name, a repo file path or `path:line`.
 */
import type { Database } from "bun:sqlite";
import { atOf, encodeRef } from "../ref.ts";
import { cutText } from "../reply.ts";
import { codeScope, empty, isEmpty, type Empty, type Row, type Scope, type Source, type SymbolInfo } from "./common.ts";
import { graphImpact, noGraphMarks, type GraphImpact } from "./graph-impact.ts";
import { fileHistory, type FileView, type NoteView } from "./memory.ts";
import { getSymbol } from "./symbols.ts";

/** Depth-1 symbols kept (the spec fixes it); every other list is paged whole through `more`. */
export const PART_LIMIT = 10;
const CHANGE_LIMIT = 5;
const FILE_IMPACT_LIMIT = 3;
/** Symbols of a file whose impact is computed to pick the top ones. */
const FILE_CANDIDATES = 15;
const MESSAGE_CHARS = 200;

export type Ref = { name: string; container?: string; at: string; ref: string };
export type Depth1 = { name: string; at: string; ref: string; via: string };
export type Impact = {
  risk?: GraphImpact["risk"]; counts: number[]; flows: string[]; routes: GraphImpact["routes"]; cross_repo: GraphImpact["cross_repo"];
  epistemic: GraphImpact["epistemic"]; depth1: Depth1[]; /** Symbols reached at level 1 when `depth1` was cut to PART_LIMIT. */ depth1_total?: number; graph?: "absent";
};
export type Change = { commit: string; date: string; message: string; source: string };
export type FileImpact = { symbol: string; risk: GraphImpact["risk"]; counts: number[]; flows: string[]; routes: GraphImpact["routes"]; cross_repo: GraphImpact["cross_repo"]; epistemic: GraphImpact["epistemic"]; depth1: Depth1[] };
export type SymbolOverview = {
  target: { kind: "symbol" | "file"; at?: string; ref?: string; name?: string; container?: string; file: string; line?: number; repo: string };
  callers: Ref[]; callees: Ref[];
  /** Symbol target: its depth-1 impact. File target: the impact of up to 3 top symbols is in `impacts`. */
  impact: Impact; impacts: FileImpact[];
  changes: Change[]; notes: unknown[]; knowledge: unknown[]; features: string[];
};
export type OverviewAmbiguous = { reason: "ambiguous"; candidates: Ref[] };
/** An empty answer; `no_symbol_at_line` also says which file and line were asked. */
export type OverviewEmpty = Empty & { target?: { kind: "file"; file: string; line: number }; path?: string };

const refOf = (s: SymbolInfo): Ref => ({ name: s.name, ...(s.container ? { container: s.container } : {}), at: atOf(s.source), ref: encodeRef(s.source) });
const qualifiedOf = (s: { name: string; container?: string | null }) => (s.container ? `${s.container}.${s.name}` : s.name);
const cite = (s: Source) => ({ at: atOf(s), ref: encodeRef(s) });
const uniq = (xs: string[]) => [...new Set(xs)];

/** A `path:line` split; null when `q` has no trailing `:digits`. */
function splitLine(q: string): { path: string; line: number } | null {
  const m = /^(.+):(\d+)$/.exec(q);
  return m ? { path: m[1]!, line: Number(m[2]) } : null;
}

const SOURCE_EXT = /\.(cs|ts|tsx|js|jsx|mjs|cjs|json|sql|md|cshtml|razor|csproj|sln|xml|yml|yaml|config|go|java|vue|html|css|scss)$/i;
/** A name that reads as a file path (a slash and an extension, or a known source extension); anything else skips the per-repo file lookup. */
function looksLikePath(q: string): boolean {
  return q !== "" && !/\s/.test(q) && (SOURCE_EXT.test(q) || (q.includes("/") && /\.[A-Za-z0-9]+$/.test(q)));
}

/** The hub_file view of `path` in the named repo, else in the first repo of the scope that knows it. */
function fileIn(db: Database, scope: Scope, repo: string | undefined, path: string): { repo: string; rsk: string | undefined; view: FileView } | null {
  const clean = path.trim().replace(/^\.\//, "");
  const repos = repo !== undefined ? [repo] : scope.states.map((s) => s.repo);
  for (const r of repos) {
    const view = fileHistory(db, scope.project.slug, r, clean);
    if (!isEmpty(view)) return { repo: r, rsk: scope.states.find((s) => s.repo === r)?.rsk, view };
  }
  return null;
}

const changesOf = (view: FileView | null): Change[] =>
  (view?.commits ?? []).slice(0, CHANGE_LIMIT).map((c) => ({ commit: c.hash, date: c.date, message: cutText(c.message, MESSAGE_CHARS), source: atOf(c.source) }));

type Status = "ok" | "absent" | "ambiguous";

function impactOf(
  db: Database, project: string, qualified: string, opts: { branch?: string; head?: string },
): { status: Status; impact: Impact } {
  // Default depth: risk, counts, flows, routes and cross_repo are the same as mode impact; only the symbol list is cut to level 1.
  const g = graphImpact(db, project, qualified, { branch: opts.branch, head: opts.head });
  const none = { counts: [], flows: [], routes: [], cross_repo: [], depth1: [] };
  if (g === null) {
    const marks = noGraphMarks(db, project, opts.branch, opts.head);
    return { status: "absent", impact: { graph: "absent", ...none, epistemic: marks?.epistemic ?? { bound: "lower", reasons: ["chưa có đồ thị"] } } };
  }
  if (isEmpty(g) || "reason" in g) {
    return { status: "ambiguous", impact: { ...none, epistemic: { bound: "lower", reasons: ["ambiguous: đích không phân giải duy nhất trong đồ thị"] } } };
  }
  return { status: "ok", impact: shape(g) };
}

function shape(g: GraphImpact): Impact {
  return {
    risk: g.risk, counts: g.counts, flows: g.flows, routes: g.routes, cross_repo: g.cross_repo,
    epistemic: g.epistemic,
    ...((g.counts[0] ?? 0) > PART_LIMIT ? { depth1_total: g.counts[0]! } : {}),
    depth1: (g.levels[0]?.symbols ?? []).slice(0, PART_LIMIT).map(({ name, at, ref, via }) => ({ name, at, ref, via })),
  };
}

export function symbolOverview(
  db: Database, project: string, q: string, scope: { repo?: string; branch?: string; head?: string } = {},
): SymbolOverview | OverviewAmbiguous | OverviewEmpty {
  const term = q.trim();
  const code = codeScope(db, project, scope.branch);
  if (isEmpty(code)) return code;

  const whole = looksLikePath(term) ? fileIn(db, code, scope.repo, term) : null;
  if (whole) return fileOverview(db, project, whole, scope);

  const at = splitLine(term);
  const inFile = at && looksLikePath(at.path) ? fileIn(db, code, scope.repo, at.path) : null;
  if (at && inFile) {
    const row = symbolAt(db, inFile.rsk, inFile.view.path, at.line);
    if (!row) return { ...empty("no_symbol_at_line"), target: { kind: "file", file: inFile.view.path, line: at.line } };
    return symbolView(db, project, qualifiedOf({ name: row.name as string, container: row.container as string | null }), scope, { file: inFile.view.path, line: row.loc_line });
  }
  // A `path:line` that names a file no repo has is a missing file, not a symbol called "path:18".
  if (at && looksLikePath(at.path)) return { ...empty("file_not_found"), path: at.path };
  return symbolView(db, project, term, scope);
}

/** The innermost symbol whose span holds `line`. */
function symbolAt(db: Database, rsk: string | undefined, file: string, line: number): Row | null {
  if (rsk === undefined) return null;
  return db.query(
    `SELECT * FROM symbols WHERE repo_state_key = ?1 AND loc_file = ?2 AND loc_line <= ?3 AND coalesce(loc_end_line, loc_line) >= ?3
     ORDER BY coalesce(loc_end_line, loc_line) - loc_line, loc_line DESC, id LIMIT 1`,
  ).get(rsk, file, line) as Row | null;
}

function symbolView(
  db: Database, project: string, name: string, scope: { repo?: string; branch?: string; head?: string }, only?: { file: string; line: number },
): SymbolOverview | OverviewAmbiguous | Empty {
  let found = getSymbol(db, project, name, scope.branch);
  if (isEmpty(found)) return found;
  if ("reason" in found) {
    // A `path:line` names one symbol even when its name is shared; otherwise the caller must choose.
    const exact = only ? found.candidates.filter((c) => c.source.file === only.file && c.source.line === only.line) : [];
    if (exact.length !== 1) return { reason: "ambiguous", candidates: found.candidates.map(refOf) };
    const again = getSymbol(db, project, qualifiedOf(exact[0]!), scope.branch);
    if (isEmpty(again) || "reason" in again) return { reason: "ambiguous", candidates: found.candidates.map(refOf) };
    found = again;
  }
  const { symbol, callers, callees, notes, feature } = found;
  const code = codeScope(db, project, scope.branch);
  const hist = isEmpty(code) ? null : fileIn(db, code, symbol.repo, symbol.source.file);
  const { impact } = impactOf(db, project, qualifiedOf(symbol), scope);
  const noteIds = new Set(notes.map((n) => n.id));
  return {
    target: { kind: "symbol", name: symbol.name, ...cite(symbol.source), ...(symbol.container ? { container: symbol.container } : {}), file: symbol.source.file, ...(symbol.source.line !== undefined ? { line: symbol.source.line } : {}), repo: symbol.repo },
    callers: callers.map(refOf), callees: callees.map(refOf),
    impact, impacts: [],
    changes: changesOf(hist?.view ?? null),
    notes: [...notes, ...(hist?.view.notes ?? []).filter((n) => !noteIds.has(n.id))].map(noteRef),
    knowledge: hist?.view.knowledge ?? [],
    features: uniq([...(feature ? [feature] : []), ...(hist?.view.features ?? [])]),
  };
}

const noteRef = ({ source, ...rest }: NoteView) => ({ ...rest, ...cite(source) });

function fileOverview(
  db: Database, project: string, file: { repo: string; rsk: string | undefined; view: FileView }, scope: { branch?: string; head?: string },
): SymbolOverview {
  const { view, repo, rsk } = file;
  const rows = rsk === undefined ? [] : (db.query(
    "SELECT name, container, kind, loc_line FROM symbols WHERE repo_state_key = ? AND loc_file = ? AND kind NOT IN ('ctor', 'property', 'field') ORDER BY loc_line, id LIMIT ?",
  ).all(rsk, view.path, FILE_CANDIDATES) as Row[]);
  let failed: Impact | null = null;
  let absent = false;
  const scored: { impact: FileImpact; score: number; method: boolean; line: number }[] = [];
  for (const r of rows) {
    const { status, impact } = impactOf(db, project, qualifiedOf({ name: r.name as string, container: r.container as string | null }), scope);
    if (status !== "ok") { if (status === "absent") absent = true; failed ??= impact; continue; }
    scored.push({
      impact: { symbol: qualifiedOf({ name: r.name as string, container: r.container as string | null }), risk: impact.risk!, counts: impact.counts, flows: impact.flows, routes: impact.routes, cross_repo: impact.cross_repo, epistemic: impact.epistemic, depth1: impact.depth1 },
      score: impact.counts[0]! + impact.flows.length + impact.routes.length + impact.cross_repo.length, method: r.kind === "method", line: r.loc_line,
    });
  }
  scored.sort((a, b) => b.score - a.score || Number(b.method) - Number(a.method) || a.line - b.line);
  const impacts = scored.slice(0, FILE_IMPACT_LIMIT).map((s) => s.impact);
  return {
    target: { kind: "file", file: view.path, repo },
    callers: [], callees: [],
    impact: !impacts.length && failed ? (absent ? failed : { ...failed, epistemic: { bound: "lower", reasons: ["ambiguous: mọi symbol của file đều không phân giải duy nhất"] } }) : { counts: [], flows: [], routes: [], cross_repo: [], depth1: [], epistemic: { bound: "lower", reasons: [] } },
    impacts,
    changes: changesOf(view), notes: view.notes.map(noteRef), knowledge: view.knowledge ?? [], features: view.features,
  };
}

/** The reply layout for paging: the fixed part, and the lists that share the byte cap in order. */
export function overviewParts(v: SymbolOverview): { base: Record<string, unknown>; lists: Record<string, unknown[]> } {
  const common = { changes: v.changes, notes: v.notes, knowledge: v.knowledge, features: v.features };
  if (v.target.kind === "file") {
    const noted = v.impact.graph === "absent" || v.impact.epistemic.reasons.length > 0;
    return { base: { target: v.target, ...(v.impact.graph ? { graph: "absent" } : {}), ...(noted ? { epistemic: v.impact.epistemic } : {}) }, lists: { impacts: v.impacts, ...common } };
  }
  const { risk, counts, epistemic, graph, depth1, depth1_total, flows, routes, cross_repo } = v.impact;
  return {
    base: { target: v.target, ...(risk ? { risk } : {}), counts, ...(depth1_total ? { depth1_total } : {}), epistemic, ...(graph ? { graph } : {}) },
    lists: { callers: v.callers, callees: v.callees, depth1, flows, routes, cross_repo, ...common },
  };
}
