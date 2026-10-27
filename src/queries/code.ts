import type { Database } from "bun:sqlite";
import { featureOfPath } from "../../engine/features.ts";
import {
  CONFIG, codeScope, codeSource, empty, fold, IN_JSON, isEmpty, opt, toSymbol,
  type Empty, type RepoState, type Row, type Scope, type Source, type SymbolInfo,
} from "./common.ts";

type Located = { repo: string; branch: string; source: Source };
const parse = (json: string | null): any[] => (json ? JSON.parse(json) : []);

/** Rows of `table` in scope matching `where` (which may use `?` for `params`), each with its repo_state. */
function rowsOf(db: Database, scope: Scope, table: string, where: string, ...params: (string | number)[]) {
  const rows = db.query(`SELECT * FROM ${table} WHERE repo_state_key ${IN_JSON} AND (${where}) ORDER BY repo_state_key, id`)
    .all(scope.rsks, ...params) as Row[];
  return rows.map((row) => ({ row, state: scope.byRsk.get(row.repo_state_key)! }));
}

const at = (state: RepoState, row: Row, kind: Source["kind"] = "code"): Located =>
  ({ repo: state.repo, branch: state.branch, source: codeSource(state, row, kind) });

/** Entities whose table name appears in the body of a symbol of the feature. */
function entitiesOf(db: Database, scope: Scope, code: string) {
  return rowsOf(db, scope, "entities",
    `EXISTS (SELECT 1 FROM symbols s WHERE s.repo_state_key = entities.repo_state_key AND s.feature = ?
       AND instr(s.body, entities.table_name) > 0)`, code);
}

/** Document chunks and the current repo-doc chunks that carry the feature code. */
function docsOf(db: Database, scope: Scope, code: string) {
  const rows = db.query(
    `SELECT c.*, s.repo, s.branch, s."commit" AS "commit" FROM chunks c JOIN submissions s ON s.id = c.submission_id
     WHERE c.project_id = ? AND (c.origin = 'document' OR (c.origin = 'repo-doc' AND c.submission_id ${IN_JSON}))
       AND EXISTS (SELECT 1 FROM json_each(c.features_json) WHERE value = ?)
     ORDER BY c.id`,
  ).all(scope.project.id, JSON.stringify(scope.states.map((s) => s.submission_id)), code) as Row[];
  return rows.map((r) => ({
    file: r.file as string, heading: r.heading as string, text: r.text as string,
    source: {
      submission_id: r.submission_id, repo: r.repo || undefined, branch: r.branch || undefined, commit: r.commit || undefined,
      file: r.file, line: opt(r.line), kind: "doc",
    } as Source,
  }));
}

export type FeatureSummary = {
  code: string; module?: string; name?: string;
  counts: { endpoints: number; handlers: number; entities: number; docs: number };
  source: Source;
};

/** Features of the project, merged across repos, optionally filtered by module or name/code text. */
export function listFeatures(
  db: Database, project: string, opts: { module?: string; query?: string; branch?: string } = {},
): FeatureSummary[] | Empty {
  const scope = codeScope(db, project, opts.branch);
  if (isEmpty(scope)) return scope;
  const byCode = new Map<string, { row: Row; state: RepoState }>();
  for (const f of rowsOf(db, scope, "features", "1")) if (!byCode.has(f.row.code)) byCode.set(f.row.code, f);
  const q = opts.query && fold(opts.query);
  const out: FeatureSummary[] = [];
  for (const [code, { row, state }] of [...byCode].sort(([a], [b]) => a.localeCompare(b))) {
    if (opts.module && row.module?.toUpperCase() !== opts.module.toUpperCase()) continue;
    if (q && !fold(code).includes(q) && !fold(row.name ?? "").includes(q)) continue;
    const count = (table: string) => rowsOf(db, scope, table, "feature = ?", code).length;
    out.push({
      code, module: opt(row.module), name: opt(row.name),
      counts: { endpoints: count("endpoints"), handlers: count("handlers"), entities: entitiesOf(db, scope, code).length, docs: docsOf(db, scope, code).length },
      source: codeSource(state, { file: parse(row.files_json)[0] }),
    });
  }
  return out.length ? out : empty("no_match");
}

/** Everything the hub knows about one feature code on the chosen branch. */
export function getFeature(db: Database, project: string, rawCode: string, branch?: string) {
  const scope = codeScope(db, project, branch);
  if (isEmpty(scope)) return scope;
  const code = rawCode.toUpperCase();
  const defs = rowsOf(db, scope, "features", "code = ?", code);
  if (!defs.length) return empty("feature_not_found");

  const files = [...new Set(defs.flatMap((d) => parse(d.row.files_json) as string[]))];
  const feature = {
    code, module: opt(defs[0].row.module), name: opt(defs.find((d) => d.row.name)?.row.name), files,
    repos: defs.map((d) => ({ repo: d.state.repo, branch: d.state.branch })),
  };
  const endpoints = rowsOf(db, scope, "endpoints", "feature = ?", code).map(({ row, state }) => ({
    verb: row.verb, route: row.route, controller: row.controller, method: row.method, sends: opt(row.sends), ...at(state, row),
  }));
  const handlers = rowsOf(db, scope, "handlers", "feature = ?", code).map(({ row, state }) => ({
    request: row.request, handler: row.handler, kind: row.kind, ...at(state, row),
  }));
  const services = rowsOf(db, scope, "services", "feature = ?", code).map(({ row, state }) => ({
    interface: opt(row.interface), class: row.class, deps: parse(row.deps_json), methods: parse(row.methods_json), ...at(state, row),
  }));
  const entityRows = entitiesOf(db, scope, code);
  const entities = entityRows.map(({ row, state }) => ({ table: row.table_name, module: row.module, props: parse(row.props_json), ...at(state, row) }));
  const tables = entityRows.map((e) => e.row.table_name as string);
  const migrations = rowsOf(db, scope, "migrations", "1")
    .filter(({ row }) => row.feature === code || tables.some((t) => row.statements_json.includes(t)))
    .map(({ row, state }) => ({ date: row.date, name: row.name, statements: parse(row.statements_json), ...at(state, row) }));
  const tests = rowsOf(db, scope, "tests", "feature = ?", code).map(({ row, state }) => ({ file: row.file, ...at(state, row) }));
  const reports = rowsOf(db, scope, "reports", `code = ? OR file ${IN_JSON}`, code, JSON.stringify(files))
    .map(({ row, state }) => ({ code: row.code, file: row.file, ...at(state, row) }));
  const docs = docsOf(db, scope, code);
  const commits = commitsOf(db, scope, code);

  const all = [endpoints, handlers, services, entities, migrations, tests, reports, docs, commits].flat();
  const sources = [...new Map(all.map((x) => [JSON.stringify(x.source), x.source])).values()];
  return { feature, endpoints, handlers, services, entities, migrations, tests, reports, docs, commits, sources };
}

/** The 20 newest commits whose features include `code`. */
function commitsOf(db: Database, scope: Scope, code: string) {
  return rowsOf(db, scope, "commits", "EXISTS (SELECT 1 FROM json_each(features_json) WHERE value = ?)", code)
    .sort((a, b) => String(b.row.date).localeCompare(String(a.row.date)))
    .slice(0, 20)
    .map(({ row, state }) => ({
      hash: row.hash, date: row.date, author: row.author, message: row.message, features: parse(row.features_json),
      ...at(state, { file: row.hash }, "commit"),
    }));
}

/** Symbols named like `Method`, `Class.Method` or `Outer.Inner.Method` (container suffix). */
function findSymbols(db: Database, scope: Scope, name: string) {
  const parts = name.split(".");
  const last = parts.pop()!;
  const owner = parts.join(".");
  return rowsOf(db, scope, "symbols", "name = ?", last)
    .filter(({ row }) => !owner || row.container === owner || (row.container ?? "").endsWith(`.${owner}`))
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

export type SymbolAnswer = { symbol: SymbolInfo; callers: SymbolInfo[]; callees: SymbolInfo[]; feature?: string; source: Source };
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
    feature: featureOf(row),
    source: symbol.source,
  };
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

  const seen = new Set<string>();
  const key = (row: Row) => `${row.repo_state_key}|${row.sym_id}`;
  let frontier: typeof start = [];
  for (const item of start) {
    if (seen.has(key(item.row))) continue;
    seen.add(key(item.row));
    frontier.push(item);
  }
  const levels: ImpactLevel[] = [];
  for (let d = 0; d <= depth && frontier.length; d++) {
    levels.push(level(db, d, frontier));
    const next: typeof frontier = [];
    for (const { row, state } of frontier) {
      for (const caller of linked(db, state, row.sym_id, "callers")) {
        if (!seen.has(key(caller))) {
          seen.add(key(caller));
          next.push({ row: caller, state });
        }
      }
    }
    frontier = next;
  }
  return { target, levels, resolution: "by-name" as const };
}

function level(db: Database, depth: number, items: { row: Row; state: RepoState }[]): ImpactLevel {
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
