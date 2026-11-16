import type { Database } from "bun:sqlite";
import {
  at, codeScope, codeSource, empty, fold, IN_JSON, isEmpty, opt, parseJson as parse, rowsOf,
  type Empty, type RepoState, type Row, type Scope, type Source,
} from "./common.ts";
import { docCounts, docsOf, tableLinks } from "./links.ts";

export type FeatureSummary = {
  code: string; module?: string; name?: string;
  counts: { endpoints: number; handlers: number; entities: number; docs: number };
  source: Source;
};

/** `feature -> row count` of an index table in scope. */
function countByFeature(db: Database, scope: Scope, table: string): Map<string, number> {
  const rows = db.query(
    `SELECT feature, COUNT(*) AS n FROM ${table} WHERE repo_state_key ${IN_JSON} AND feature IS NOT NULL GROUP BY feature`,
  ).all(scope.rsks) as { feature: string; n: number }[];
  return new Map(rows.map((r) => [r.feature, r.n]));
}

/** Features of the project, merged across repos, optionally filtered by module or name/code text. */
export function listFeatures(
  db: Database, project: string, opts: { module?: string; query?: string; branch?: string } = {},
): FeatureSummary[] | Empty {
  const scope = codeScope(db, project, opts.branch);
  if (isEmpty(scope)) return scope;
  const defs = new Map<string, { row: Row; states: RepoState[] }>();
  for (const { row, state } of rowsOf(db, scope, "features", "1")) {
    const d = defs.get(row.code);
    if (d) d.states.push(state);
    else defs.set(row.code, { row, states: [state] });
  }
  const q = opts.query && fold(opts.query);
  const picked = [...defs].sort(([a], [b]) => a.localeCompare(b)).filter(([code, { row }]) =>
    (!opts.module || row.module?.toUpperCase() === opts.module.toUpperCase())
    && (!q || fold(code).includes(q) || fold(row.name ?? "").includes(q)));
  if (!picked.length) return empty("no_match");

  const endpoints = countByFeature(db, scope, "endpoints");
  const handlers = countByFeature(db, scope, "handlers");
  const docs = docCounts(db, scope);
  const links = tableLinks(db, scope);
  const entityCount = (code: string, states: RepoState[]) =>
    states.reduce((n, s) => n + [...links.tables(s, code)].reduce((m, t) => m + links.entityCount(s, t), 0), 0);
  return picked.map(([code, { row, states }]) => ({
    code, module: opt(row.module), name: opt(row.name),
    counts: {
      endpoints: endpoints.get(code) ?? 0, handlers: handlers.get(code) ?? 0,
      entities: entityCount(code, states), docs: docs.get(code) ?? 0,
    },
    source: codeSource(states[0], { file: parse(row.files_json)[0] }),
  }));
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
  const links = tableLinks(db, scope, code);
  const entities = rowsOf(db, scope, "entities", "1")
    .filter(({ row, state }) => links.tables(state, code).has(row.table_name))
    .map(({ row, state }) => ({ table: row.table_name, module: row.module, props: parse(row.props_json), ...at(state, row) }));
  const migrations = rowsOf(db, scope, "migrations", "1")
    .filter(({ row, state }) => row.feature === code || links.mentioned(row.statements_json).some((t) => links.tables(state, code).has(t)))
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
