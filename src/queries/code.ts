import type { Database } from "bun:sqlite";
import {
  at, codeScope, codeSource, empty, fold, IN_JSON, isEmpty, opt, parseJson as parse, rowsOf,
  type Empty, type RepoState, type Row, type Scope, type Source,
} from "./common.ts";
import { cutText } from "../reply.ts";
import { featureNames, searchFeatureCodes } from "../feature-search.ts";
import { atOf, encodeRef } from "../ref.ts";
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

/** Most distinct words of a query that reach the keyword search; the rest of a long query is ignored. */
const MAX_QUERY_TERMS = 32;

export function cappedQuery(query: string): string {
  const seen = new Set<string>();
  for (const word of query.split(/\s+/)) if (word) seen.add(word.toLowerCase());
  return [...seen].slice(0, MAX_QUERY_TERMS).join(" ");
}

/**
 * Features of the project, merged across repos, optionally filtered by module and a query. A query keeps every
 * feature whose code or name contains it (by code) and adds those the keyword search finds (best score first, ahead of the rest).
 */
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
  const inModule = ([, { row }]: [string, { row: Row }]) => !opts.module || row.module?.toUpperCase() === opts.module.toUpperCase();
  const byCode = [...defs].sort(([a], [b]) => a.localeCompare(b)).filter(inModule);
  let picked = byCode;
  if (q) {
    // Stale search rows can outlive their feature (a deleted code index), so only codes still in `defs` count.
    const upper = new Map([...defs.keys()].map((c) => [c.toUpperCase(), c]));
    const ranked = new Map<string, number>();
    for (const hit of searchFeatureCodes(db, scope.project.id, cappedQuery(opts.query!))) {
      const code = upper.get(hit.code.toUpperCase());
      if (code && !ranked.has(code)) ranked.set(code, ranked.size);
    }
    const textual = ([code, { row }]: [string, { row: Row }]) => fold(code).includes(q) || fold(row.name ?? "").includes(q);
    picked = [
      ...byCode.filter(([code]) => ranked.has(code)).sort(([a], [b]) => ranked.get(a)! - ranked.get(b)!),
      ...byCode.filter((d) => !ranked.has(d[0]) && textual(d)),
    ];
  }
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
  return featureIn(db, scope, rawCode);
}

function featureIn(db: Database, scope: Scope, rawCode: string) {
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

export const FEATURE_SECTIONS = ["endpoints", "handlers", "services", "entities", "migrations", "tests", "reports", "docs", "commits"] as const;
export type FeatureSection = (typeof FEATURE_SECTIONS)[number];
export const isFeatureSection = (s: string): s is FeatureSection => (FEATURE_SECTIONS as readonly string[]).includes(s);

type FeatureFull = Exclude<ReturnType<typeof featureIn>, Empty>;

/** Branches of `repo` other than `branch` that also hold feature `code`. */
function otherBranches(db: Database, scope: Scope, code: string, repo: string, branch: string): string[] {
  const keys = new Set((db.query("SELECT DISTINCT repo_state_key AS k FROM features WHERE code = ?").all(code) as { k: string }[]).map((r) => r.k));
  const branches = db.query("SELECT branch FROM repo_state WHERE project_id = ? AND repo = ? AND branch <> ? ORDER BY branch")
    .all(scope.project.id, repo, branch) as { branch: string }[];
  return branches.map((b) => b.branch).filter((b) => keys.has(`${scope.project.id}|${repo}|${b}`));
}

/** The summary lists names and other branches without limit in the data; the reply keeps this many (names: the newest). */
const SUMMARY_LIST_MAX = 5;

/**
 * What a reader needs first about a feature: its names, the branch each repo was read from, every endpoint
 * as verb and route, and how many rows each other section holds. The rows come from `featureSection`.
 */
export function featureSummary(db: Database, project: string, rawCode: string, branch?: string) {
  const scope = codeScope(db, project, branch);
  if (isEmpty(scope)) return scope;
  const full = featureIn(db, scope, rawCode);
  if (isEmpty(full)) return full;
  const { feature } = full;
  const names = [...new Set(featureNames(db, scope.project.id, feature.code).map((n) => n.title))];
  return {
    feature: {
      code: feature.code, module: feature.module, name: feature.name,
      ...(names.length ? { names: names.slice(-SUMMARY_LIST_MAX) } : {}), ...(names.length > SUMMARY_LIST_MAX ? { names_total: names.length } : {}),
    },
    repos: feature.repos.map((r) => {
      const other = otherBranches(db, scope, feature.code, r.repo, r.branch);
      return { ...r, other_branches: other.slice(0, SUMMARY_LIST_MAX), ...(other.length > SUMMARY_LIST_MAX ? { other_branches_total: other.length } : {}) };
    }),
    endpoints: full.endpoints.map((e) => ({ verb: e.verb as string, route: e.route as string })),
    counts: {
      handlers: full.handlers.length, services: full.services.length, entities: full.entities.length, migrations: full.migrations.length,
      tests: full.tests.length, reports: full.reports.length, docs: full.docs.length, commits: full.commits.length,
    },
    sections: FEATURE_SECTIONS.filter((s) => full[s].length > 0),
  };
}

/** Longest preview of a row's body; the full text is behind its ref. */
const PREVIEW_BYTES = 300;

type SectionRow = { ref: string; at: string; title: string; text?: string };

const row = (source: Source, title: string, text?: string): SectionRow =>
  ({ ref: encodeRef(source), at: atOf(source), title, ...(text ? { text: cutText(text, PREVIEW_BYTES) } : {}) });

/** The rows of one section of a feature, each with a ref to read it and an `at` to cite it. */
export function featureSection(db: Database, project: string, rawCode: string, section: FeatureSection, branch?: string): SectionRow[] | Empty {
  const full = getFeature(db, project, rawCode, branch);
  if (isEmpty(full)) return full;
  switch (section) {
    case "endpoints":
      return full.endpoints.map((e) => row(e.source, `${e.verb} ${e.route}`, `${e.controller}.${e.method}${e.sends ? ` sends ${e.sends}` : ""}`));
    case "handlers":
      return full.handlers.map((h) => row(h.source, `${h.request} -> ${h.handler}`, h.kind));
    case "services":
      return full.services.map((v) => row(v.source, v.interface ? `${v.class} : ${v.interface}` : v.class, (v.methods as string[]).join(", ")));
    case "entities":
      return full.entities.map((e) => row(e.source, e.table, (e.props as { name: string; type: string }[]).map((p) => `${p.name}: ${p.type}`).join(", ")));
    case "migrations":
      return full.migrations.map((m) => row(m.source, `${m.date} ${m.name}`, (m.statements as string[]).join("; ")));
    case "tests":
      return full.tests.map((t) => row(t.source, t.file));
    case "reports":
      return full.reports.map((r) => row(r.source, r.file, r.code));
    case "docs":
      return full.docs.map((d) => row(d.source, d.heading ? `${d.file} - ${d.heading}` : d.file, d.text));
    case "commits":
      return full.commits.map((c) => row(c.source, `${String(c.hash).slice(0, 7)} ${c.message}`, `${c.author}, ${c.date}`));
  }
}
