import type { Database, SQLQueryBindings } from "bun:sqlite";
import type { IndexJson, Loc } from "../engine/types.ts";
import { isValidDiscoveryGraph } from "./ingest-fast-search.ts";

type Value = SQLQueryBindings;
type Row = Record<string, any>;

/** How one IndexJson list maps onto its table (after `repo_state_key`) and optional FTS table. */
export type TableSpec = {
  key: keyof IndexJson;
  table: string;
  cols: string[];
  values: (r: Row) => Value[];
  /** String fields a row must carry to be valid. */
  required: string[];
  hasLoc: boolean;
  fts?: { table: string; cols: string[]; values: (r: Row) => Value[] };
};

const v = (x: unknown): Value => (x === undefined ? null : (x as Value));
const json = (x: unknown, fallback: unknown = []) => JSON.stringify(x ?? fallback);
const LOC_COLS = ["loc_file", "loc_line", "loc_end_line"];
const loc = (l: Loc) => [l.file, l.line, v(l.end_line)];

export const TABLES: TableSpec[] = [
  {
    key: "features", table: "features", cols: ["code", "module", "name", "files_json"], required: ["code"], hasLoc: false,
    values: (r) => [r.code, v(r.module), v(r.name), json(r.files)],
    fts: { table: "features_fts", cols: ["code", "name"], values: (r) => [r.code, v(r.name)] },
  },
  {
    key: "endpoints", table: "endpoints", cols: ["verb", "route", "controller", "method", "sends", "feature", ...LOC_COLS],
    required: [], hasLoc: true,
    values: (r) => [v(r.verb), v(r.route), v(r.controller), v(r.method), v(r.sends), v(r.feature), ...loc(r.loc)],
  },
  {
    key: "handlers", table: "handlers", cols: ["request", "handler", "kind", "feature", "body", ...LOC_COLS],
    required: [], hasLoc: true,
    values: (r) => [v(r.request), v(r.handler), v(r.kind), v(r.feature), v(r.body), ...loc(r.loc)],
  },
  {
    key: "services", table: "services", cols: ["interface", "class", "deps_json", "methods_json", "module", "feature", ...LOC_COLS],
    required: [], hasLoc: true,
    values: (r) => [v(r.interface), v(r.class), json(r.deps), json(r.methods), v(r.module), v(r.feature), ...loc(r.loc)],
  },
  {
    key: "entities", table: "entities", cols: ["table_name", "module", "props_json", ...LOC_COLS], required: [], hasLoc: true,
    values: (r) => [v(r.table), v(r.module), json(r.props), ...loc(r.loc)],
  },
  {
    key: "migrations", table: "migrations", cols: ["date", "feature", "module", "name", "statements_json", ...LOC_COLS],
    required: [], hasLoc: true,
    values: (r) => [v(r.date), v(r.feature), v(r.module), v(r.name), json(r.statements), ...loc(r.loc)],
  },
  { key: "reports", table: "reports", cols: ["code", "file"], required: [], hasLoc: false, values: (r) => [v(r.code), v(r.file)] },
  {
    key: "tests", table: "tests", cols: ["file", "module", "feature"], required: [], hasLoc: false,
    values: (r) => [v(r.file), v(r.module), v(r.feature)],
  },
  {
    key: "symbols", table: "symbols",
    cols: ["sym_id", "kind", "name", "container", "signature", "body", "attributes_json", "attr_args_json", "feature", "module", ...LOC_COLS],
    required: ["id", "kind", "name"], hasLoc: true,
    values: (r) => [r.id, r.kind, r.name, v(r.container), v(r.signature), v(r.body), json(r.attributes),
      r.attr_args === undefined ? null : json(r.attr_args), v(r.feature), v(r.module), ...loc(r.loc)],
    fts: { table: "symbols_fts", cols: ["name", "signature", "body"], values: (r) => [r.name, v(r.signature), v(r.body)] },
  },
  {
    key: "calls", table: "calls", cols: ["from_sym", "to_sym", "resolution"], required: ["from", "to"], hasLoc: false,
    values: (r) => [r.from, r.to, v(r.resolution)],
  },
  {
    key: "commits", table: "commits",
    cols: ["hash", "date", "author", "message", "features_json", "jira_json", "files_json"], required: ["hash"], hasLoc: false,
    values: (r) => [r.hash, v(r.date), v(r.author), v(r.message), json(r.features), json(r.jira), json(r.files)],
    fts: { table: "commits_fts", cols: ["message"], values: (r) => [v(r.message)] },
  },
];

/**
 * Every top-level field of an index the server reads: `isValidIndex` checks the first ones and the lists in `TABLES`;
 * the ingest reads `indexed_at` and `conventions` into the submission's meta. Checked by tests/data-format.test.ts.
 */
export const INDEX_FIELD_NAMES: readonly string[] = [
  "engine_version", "repo", "branch", "commit", "ancestors", "indexed_at", "conventions", "files",
  ...TABLES.map((spec) => spec.key as string), "docs", "warnings",
];

const isObj = (x: unknown): x is Row => !!x && typeof x === "object" && !Array.isArray(x);
const isLoc = (l: unknown) => isObj(l) && typeof l.file === "string" && typeof l.line === "number";

/**
 * Checks the shape the server relies on: header strings, `ancestors` as strings, every list an
 * array of objects with its required fields and `loc`, `files` an array of strings. Missing lists become `[]`.
 */
export function isValidIndex(x: unknown): x is IndexJson {
  if (!isObj(x)) return false;
  for (const k of ["engine_version", "repo"]) if (typeof x[k] !== "string" || !x[k]) return false;
  for (const k of ["branch", "commit"]) if (typeof x[k] !== "string") return false;
  // Only the index of a folder (no git) has an empty branch and commit: both empty, and no commits.
  if ((x.branch === "" || x.commit === "") && !(x.branch === "" && x.commit === "" && (x.commits === undefined || (Array.isArray(x.commits) && x.commits.length === 0)))) return false;
  if (!Array.isArray(x.ancestors) || !x.ancestors.every((a: unknown) => typeof a === "string")) return false;
  if (x.files === undefined) x.files = []; // indexes from engines before the file list
  if (!Array.isArray(x.files) || !x.files.every((f: unknown) => typeof f === "string")) return false;
  for (const spec of TABLES) if (!validList(x, spec.key, spec.required, spec.hasLoc)) return false;
  if (Object.hasOwn(x, "graph") && x.graph !== undefined && !isValidGraph(x.graph)) return false;
  if (Object.hasOwn(x, "discovery_graph") && x.discovery_graph !== undefined && !isValidDiscoveryGraph(x.discovery_graph)) return false;
  return validList(x, "docs", ["text"], true) && validList(x, "warnings", [], false);
}

const GRAPH_LISTS: Record<string, string[]> = {
  files: ["path", "language", "hash"],
  symbols: ["id", "kind", "name", "qualified", "file", "module"],
  edges: ["src", "dst", "kind", "confidence", "reason"],
  routes: ["verb", "path", "handler", "framework"],
  entities: ["id", "name", "file"],
  flows: ["id", "label", "entry", "terminal", "kind"],
  unresolved: ["symbol", "cause"],
  contracts: ["role", "verb", "path", "symbol"],
};

/** The optional code graph: every list present as an array of objects with its string fields; missing lists become []. */
function isValidGraph(g: unknown): boolean {
  if (!isObj(g)) return false;
  for (const [key, required] of Object.entries(GRAPH_LISTS)) if (!validList(g, key, required, false)) return false;
  const num = (r: Row, ...ks: string[]) => ks.every((k) => typeof r[k] === "number");
  return g.symbols.every((r: Row) => num(r, "line", "end_line")) && g.entities.every((r: Row) => num(r, "line"))
    && g.unresolved.every((r: Row) => num(r, "count"))
    && g.flows.every((r: Row) => Array.isArray(r.steps) && r.steps.every((s: unknown) => typeof s === "string"));
}

function validList(x: Row, key: string, required: string[], hasLoc: boolean): boolean {
  x[key] ??= [];
  const list = x[key];
  if (!Array.isArray(list)) return false;
  return list.every((r) => isObj(r) && required.every((f) => typeof r[f] === "string") && (!hasLoc || isLoc(r.loc)));
}

/** Removes everything an index put into the repo-branch `rsk`: rows, FTS rows, files and paths. */
export function clearIndexRows(db: Database, rsk: string): void {
  for (const spec of TABLES) {
    if (spec.fts) db.query(`DELETE FROM ${spec.fts.table} WHERE rowid IN (SELECT id FROM ${spec.table} WHERE repo_state_key = ?)`).run(rsk);
    db.query(`DELETE FROM ${spec.table} WHERE repo_state_key = ?`).run(rsk);
  }
  db.query("DELETE FROM paths_fts WHERE repo_state_key = ?").run(rsk);
  db.query("DELETE FROM files WHERE repo_state_key = ?").run(rsk);
}

/** Stores the file list and indexes file paths and symbol names (symbols must already be inserted). */
export function insertPaths(db: Database, rsk: string, files: string[]): void {
  const insertFile = db.prepare("INSERT INTO files(repo_state_key, path) VALUES (?, ?)");
  const insertPath = db.prepare("INSERT INTO paths_fts(text, kind, ref, repo_state_key) VALUES (?, 'file', ?, ?)");
  for (const path of files) insertPath.run(path, insertFile.run(rsk, path).lastInsertRowid, rsk);
  db.query(
    "INSERT INTO paths_fts(text, kind, ref, repo_state_key) SELECT name, 'symbol', id, repo_state_key FROM symbols WHERE repo_state_key = ?",
  ).run(rsk);
}
