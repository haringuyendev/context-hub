import type { Database } from "bun:sqlite";
import { featureOfPath } from "../../engine/features.ts";
import {
  at, CONFIG, codeScope, empty, IN_JSON, isEmpty, opt, rowsOf, toSymbol,
  type Empty, type Item, type RepoState, type Row, type Scope, type Source, type SymbolInfo,
} from "./common.ts";
import { notesForSymbol, type NoteView } from "./memory.ts";

const inContainer = (row: Row, owner: string) => row.container === owner || (row.container ?? "").endsWith(`.${owner}`);

/** Symbols named like `Method`, `Class.Method` or `Outer.Inner.Method` (container suffix). */
function findSymbols(db: Database, scope: Scope, name: string): Item[] {
  const parts = name.split(".");
  const last = parts.pop()!;
  const owner = parts.join(".");
  return rowsOf(db, scope, "symbols", "name = ?", last)
    .filter(({ row }) => !owner || inContainer(row, owner))
    .sort((a, b) => a.row.repo_state_key.localeCompare(b.row.repo_state_key) || a.row.loc_file.localeCompare(b.row.loc_file) || a.row.loc_line - b.row.loc_line);
}

/** Symbols on the other end of `calls` edges: `dir = "callers"` reads edges into `symId`. */
function linked(db: Database, state: RepoState, symId: string, dir: "callers" | "callees"): Row[] {
  const [mine, other] = dir === "callers" ? ["to_sym", "from_sym"] : ["from_sym", "to_sym"];
  return db.query(
    `SELECT s.* FROM calls c JOIN symbols s ON s.repo_state_key = c.repo_state_key AND s.sym_id = c.${other}
     WHERE c.repo_state_key = ? AND c.${mine} = ? ORDER BY s.loc_file, s.loc_line, s.id`,
  ).all(state.rsk, symId) as Row[];
}

const featureOf = (row: Row): string | undefined => row.feature ?? featureOfPath(row.loc_file, CONFIG).feature;
const symKey = (row: Row) => `${row.repo_state_key}|${row.sym_id}`;

export type SymbolAnswer = {
  symbol: SymbolInfo; callers: SymbolInfo[]; callees: SymbolInfo[]; notes: NoteView[]; feature?: string; source: Source;
};
export type Ambiguous = { candidates: SymbolInfo[]; reason: "ambiguous" };

/** One symbol with its callers and callees; several matches return candidates instead. */
export function getSymbol(db: Database, project: string, name: string, branch?: string): SymbolAnswer | Ambiguous | Empty {
  const scope = codeScope(db, project, branch);
  if (isEmpty(scope)) return scope;
  const found = findSymbols(db, scope, name);
  if (!found.length) return empty("symbol_not_found");
  if (found.length > 1) return { candidates: found.map(({ row, state }) => toSymbol(row, state)), reason: "ambiguous" };
  const [{ row, state }] = found;
  const symbol = toSymbol(row, state);
  return {
    symbol,
    callers: linked(db, state, row.sym_id, "callers").map((r) => toSymbol(r, state)),
    callees: linked(db, state, row.sym_id, "callees").map((r) => toSymbol(r, state)),
    notes: notesForSymbol(db, scope.project, state.repo, state.branch, row.name, row.container ? `${row.container}.${row.name}` : row.name),
    feature: featureOf(row),
    source: symbol.source,
  };
}

/**
 * Reverse edges MediatR hides from `calls`, built once per call: a handler's `Handle` is "called"
 * by its request (same feature), and a request by every controller method whose endpoint sends it.
 */
function dispatchCallers(db: Database, scope: Scope): Map<string, Item[]> {
  const handlers = rowsOf(db, scope, "handlers", "request IS NOT NULL AND handler IS NOT NULL");
  const endpoints = rowsOf(db, scope, "endpoints", "sends IS NOT NULL AND method IS NOT NULL");
  const lastPart = (s: string) => s.slice(s.lastIndexOf(".") + 1);
  const names = new Set<string>(["Handle"]);
  for (const h of handlers) names.add(h.row.request);
  for (const e of endpoints) names.add(e.row.method).add(lastPart(e.row.sends));
  const byName = new Map<string, Item[]>(); // "<rsk>|<name>"
  for (const item of rowsOf(db, scope, "symbols", `name ${IN_JSON}`, JSON.stringify([...names]))) {
    const k = `${item.row.repo_state_key}|${item.row.name}`;
    byName.set(k, [...(byName.get(k) ?? []), item]);
  }
  const named = (state: RepoState, name: string) => byName.get(`${state.rsk}|${name}`) ?? [];
  const isType = (row: Row) => row.kind === "class" || row.kind === "interface";

  const callers = new Map<string, Item[]>();
  const link = (callees: Item[], from: Item[]) => {
    for (const c of callees) callers.set(symKey(c.row), [...(callers.get(symKey(c.row)) ?? []), ...from]);
  };
  for (const { row: h, state } of handlers) {
    const handles = named(state, "Handle").filter(({ row }) => row.kind === "method" && inContainer(row, h.handler));
    const requests = named(state, h.request).filter(({ row }) => isType(row) && (!h.feature || row.feature === h.feature));
    link(handles, requests);
  }
  for (const { row: e, state } of endpoints) {
    const dot = e.sends.lastIndexOf(".");
    const owner = dot < 0 ? "" : e.sends.slice(0, dot);
    const requests = named(state, lastPart(e.sends)).filter(({ row }) => isType(row) && (!owner || inContainer(row, owner)));
    const methods = named(state, e.method).filter(({ row }) => row.kind === "method" && row.container === e.controller);
    link(requests, methods);
  }
  return callers;
}

export type ImpactLevel = {
  depth: number;
  symbols: SymbolInfo[];
  endpoints: { verb: string; route: string; controller: string; method: string; repo: string; branch: string; source: Source }[];
  features: string[];
};

/**
 * Who is affected if `target` changes: level 0 is every symbol matching it (a class matches its
 * members), each next level the not-yet-seen callers of the previous one, up to `depth`.
 * Callers come from `calls` plus the MediatR dispatch edges.
 */
export function impact(db: Database, project: string, target: string, branch?: string, depth = 3) {
  const scope = codeScope(db, project, branch);
  if (isEmpty(scope)) return scope;
  const start = findSymbols(db, scope, target);
  if (!start.length) return empty("symbol_not_found");
  for (const { row, state } of [...start]) {
    if (row.kind !== "class" && row.kind !== "interface") continue;
    const full = row.container ? `${row.container}.${row.name}` : row.name;
    const members = db.query(
      "SELECT * FROM symbols WHERE repo_state_key = ?1 AND (container = ?2 OR instr(container, ?2 || '.') = 1) ORDER BY loc_file, loc_line, id",
    ).all(state.rsk, full) as Row[];
    start.push(...members.map((m) => ({ row: m, state })));
  }

  const dispatch = dispatchCallers(db, scope);
  const seen = new Set<string>();
  const fresh = (items: Item[]): Item[] => {
    const out: Item[] = [];
    for (const item of items) {
      if (seen.has(symKey(item.row))) continue;
      seen.add(symKey(item.row));
      out.push(item);
    }
    return out;
  };
  let frontier = fresh(start);
  const levels: ImpactLevel[] = [];
  for (let d = 0; d <= depth && frontier.length; d++) {
    levels.push(level(db, d, frontier));
    frontier = fresh(frontier.flatMap(({ row, state }) => [
      ...linked(db, state, row.sym_id, "callers").map((r) => ({ row: r, state })),
      ...(dispatch.get(symKey(row)) ?? []),
    ]));
  }
  return { target, levels, resolution: "by-name" as const };
}

function level(db: Database, depth: number, items: Item[]): ImpactLevel {
  const endpoints = items.flatMap(({ row, state }) =>
    (db.query("SELECT * FROM endpoints WHERE repo_state_key = ? AND controller = ? AND method = ? ORDER BY id")
      .all(state.rsk, row.container ?? "", row.name) as Row[])
      .map((e) => ({ verb: e.verb, route: e.route, controller: e.controller, method: e.method, feature: opt(e.feature), ...at(state, e) })));
  const features = new Set<string>();
  for (const { row } of items) {
    const f = featureOf(row);
    if (f) features.add(f);
  }
  for (const e of endpoints) if (e.feature) features.add(e.feature);
  return { depth, symbols: items.map(({ row, state }) => toSymbol(row, state)), endpoints, features: [...features] };
}

/** The callees of one already-chosen symbol (an ambiguous candidate picked by the caller), read in its own repo and branch. */
export function calleesOf(db: Database, project: string, pick: SymbolInfo): SymbolInfo[] {
  const scope = codeScope(db, project, pick.branch);
  if (isEmpty(scope)) return [];
  const state = scope.states.find((s) => s.repo === pick.repo && s.branch === pick.branch);
  return state ? linked(db, state, pick.id, "callees").map((r) => toSymbol(r, state)) : [];
}

/**
 * The callees of many named symbols in one scope, without notes, features or flows (the light path of `hub` mode feature).
 * A name that matches one symbol gives its callees; one that matches several is resolved by the target's repo, then its file;
 * when that still leaves none or several, the target counts in `skipped` (a name with no match counts in neither).
 */
export function calleesOfNamed(
  db: Database, project: string, targets: { name: string; repo: string; file: string }[], branch?: string,
): { callees: SymbolInfo[]; skipped: number } {
  const scope = codeScope(db, project, branch);
  if (isEmpty(scope)) return { callees: [], skipped: 0 };
  const callees: SymbolInfo[] = [];
  let skipped = 0;
  for (const t of targets) {
    const found = findSymbols(db, scope, t.name);
    if (!found.length) continue;
    let pick = found;
    if (pick.length > 1) {
      pick = pick.filter(({ state }) => state.repo === t.repo);
      if (pick.length > 1) pick = pick.filter(({ row }) => row.loc_file === t.file);
    }
    if (pick.length !== 1) { skipped++; continue; }
    const { row, state } = pick[0]!;
    for (const r of linked(db, state, row.sym_id, "callees")) callees.push(toSymbol(r, state));
  }
  return { callees, skipped };
}
