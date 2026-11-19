import type { Database } from "bun:sqlite";
import type { EdgeKind } from "../../engine/graph/types.ts";
import { hasGraph } from "../ingest-graph.ts";
import { empty, findProject, selectStates, type Empty, type RepoState, type Row } from "./common.ts";
import { stepOf, type FlowStep } from "./flows.ts";

export type Risk = "critical" | "high" | "medium" | "low";
export type Reached = FlowStep & { via: EdgeKind };
export type GraphImpact = {
  target: FlowStep;
  counts: number[];
  levels: { depth: number; symbols: Reached[]; truncated: number }[];
  flows: string[];
  modules: string[];
  routes: { verb: string; path: string; repo: string }[];
  cross_repo: { repo: string; route: string; consumer: string }[];
  risk: Risk;
  epistemic: { bound: "exact" | "lower"; reasons: string[] };
  staleness: "current" | "behind" | "diverged" | "unknown";
};
export type GraphAmbiguous = { candidates: FlowStep[]; reason: "ambiguous"; items?: undefined };

/** Edge kinds a change travels backwards along. `uses_entity` is a guess and is never followed. */
const KINDS = ["calls", "imports", "extends", "implements", "injects"] as const;
const MAX_PER_LEVEL = 30;
const DEFAULT_DEPTH = 3;

/** Risk band from the size of the blast radius; the thresholds are inclusive. */
export function riskOf(n: { direct: number; flows: number; modules: number; total: number }): Risk {
  if (n.direct >= 30 || n.flows >= 5 || n.modules >= 5 || n.total >= 200) return "critical";
  if (n.direct >= 15 || n.flows >= 3 || n.modules >= 3 || n.total >= 100) return "high";
  if (n.direct >= 5 || n.total >= 30) return "medium";
  return "low";
}

const json = (xs: string[]) => JSON.stringify(xs);

export function staleness(db: Database, projectId: number, state: RepoState, head?: string): GraphImpact["staleness"] {
  if (!head) return "unknown";
  if (head === state.commit) return "current";
  // A head the hub never received (local commits) says nothing: unknown. A known head is behind-of when its ancestors hold the indexed commit.
  const known = db.query(`SELECT ancestors_json FROM submissions WHERE project_id = ? AND repo = ? AND "commit" = ?`)
    .all(projectId, state.repo, head) as { ancestors_json: string }[];
  if (!known.length) return "unknown";
  return known.some((k) => (JSON.parse(k.ancestors_json) as string[]).includes(state.commit)) ? "behind" : "diverged";
}

/**
 * Who is affected if `target` changes, read from the code graph of the latest submission of each repo:
 * callers, importers, subclasses, implementers and injectors level by level (visited set, 30 symbols per
 * level), the flows, modules and routes they touch, and the consumers in other repos linked to a
 * provider route that was reached. Returns null when the target does not resolve in a submission with a graph,
 * so the caller can give the old answer; repos in scope without a graph make the answer a lower bound. A class or interface stands for itself and its members.
 */
export function graphImpact(
  db: Database, project: string, target: string, opts: { branch?: string; depth?: number; head?: string } = {},
): GraphImpact | GraphAmbiguous | Empty | null {
  const p = findProject(db, project);
  if (!p) return empty("project_not_found");
  const all = selectStates(db, p, opts.branch);
  const states = all.filter((s) => hasGraph(db, s.submission_id));
  const bare = all.filter((s) => !states.includes(s)).map((s) => s.repo);
  if (!states.length) return null;

  const hits: { state: RepoState; row: Row }[] = [];
  const dot = target.lastIndexOf(".");
  for (const state of states) {
    const rows = db.query(
      `SELECT * FROM g_symbol WHERE submission_id = ?1 AND kind != 'ctor' AND (qualified = ?2 OR substr(qualified, -(length(?2) + 1)) = '.' || ?2 OR (?3 = 1 AND name = ?2))
       ORDER BY file, line`,
    ).all(state.submission_id, target, dot < 0 ? 1 : 0) as Row[];
    for (const row of rows) hits.push({ state, row });
  }
  const exactHits = hits.filter((h) => h.row.qualified === target);
  const found = exactHits.length ? exactHits : hits;
  if (!found.length) return null;
  if (found.length > 1) return { candidates: found.map((h) => stepOf(h.state, h.row)), reason: "ambiguous" };
  const { state, row: root } = found[0]!;
  const sub = state.submission_id;

  // Seeds: the target and, for a type, its members.
  const seeds = (db.query(
    `SELECT sym_id FROM g_symbol WHERE submission_id = ?1 AND (sym_id = ?2 OR (file = ?3 AND substr(qualified, 1, length(?4) + 1) = ?4 || '.'))`,
  ).all(sub, root.sym_id, root.file, root.qualified) as Row[]).map((r) => r.sym_id as string);
  const visited = new Set<string>(seeds);
  const reachedQuery = db.query(
    `SELECT e.src, e.kind FROM g_edge e WHERE e.submission_id = ?1 AND e.dst IN (SELECT value FROM json_each(?2))
       AND e.kind IN (SELECT value FROM json_each(?3)) ORDER BY e.id`,
  );
  const symbolQuery = db.query(`SELECT * FROM g_symbol WHERE submission_id = ?1 AND sym_id IN (SELECT value FROM json_each(?2))`);

  const maxDepth = Math.max(1, opts.depth ?? DEFAULT_DEPTH);
  const levels: GraphImpact["levels"] = [];
  const counts: number[] = [];
  const affected: Row[] = [];
  let frontier = seeds;
  for (let depth = 1; depth <= maxDepth && frontier.length; depth++) {
    const via = new Map<string, EdgeKind>();
    for (const e of reachedQuery.all(sub, json(frontier), json([...KINDS])) as Row[]) {
      if (!visited.has(e.src) && !via.has(e.src)) via.set(e.src, e.kind);
    }
    const rows = (symbolQuery.all(sub, json([...via.keys()])) as Row[])
      .sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line || a.sym_id.localeCompare(b.sym_id));
    for (const r of rows) visited.add(r.sym_id);
    if (!rows.length) break;
    affected.push(...rows);
    counts.push(rows.length);
    levels.push({
      depth,
      symbols: rows.slice(0, MAX_PER_LEVEL).map((r) => ({ ...stepOf(state, r), via: via.get(r.sym_id)! })),
      truncated: Math.max(0, rows.length - MAX_PER_LEVEL),
    });
    frontier = rows.map((r) => r.sym_id);
  }
  if (!counts.length) counts.push(0);

  const touched = json([...visited]);
  const flows = (db.query(
    `SELECT DISTINCT f.label FROM g_flow f JOIN g_flow_step st ON st.submission_id = f.submission_id AND st.flow_id = f.flow_id
     WHERE f.submission_id = ?1 AND st.symbol IN (SELECT value FROM json_each(?2)) ORDER BY f.label`,
  ).all(sub, touched) as Row[]).map((r) => r.label as string);
  const modules = [...new Set(affected.map((r) => r.module as string))].sort();
  const routes = (db.query(
    `SELECT DISTINCT verb, path FROM g_route WHERE submission_id = ?1 AND handler IN (SELECT value FROM json_each(?2)) ORDER BY path, verb`,
  ).all(sub, touched) as Row[]).map((r) => ({ verb: r.verb as string, path: r.path as string, repo: state.repo }));

  // One boundary: consumers in other repos linked to a provider route that was reached.
  const linked = db.query(
    `SELECT p.verb, p.path, cs.repo, cs.branch, cs.id AS sub, cc.symbol FROM g_contract p
       JOIN g_link l ON l.provider_contract_id = p.id JOIN g_contract cc ON cc.id = l.consumer_contract_id
       JOIN submissions cs ON cs.id = cc.submission_id JOIN repo_state crs ON crs.submission_id = cs.id
     WHERE p.submission_id = ?1 AND p.role = 'provider' AND p.symbol IN (SELECT value FROM json_each(?2))`,
  ).all(sub, touched) as Row[];
  const best = new Map<string, Row>();
  for (const l of linked) {
    const key = `${l.repo}|${l.verb} ${l.path}|${l.symbol}`;
    const cur = best.get(key);
    const rank = (r: Row) => (r.branch === p.default_branch ? 1_000_000_000 : 0) + r.sub;
    if (!cur || rank(l) > rank(cur)) best.set(key, l);
  }
  const nameOf = db.query("SELECT qualified FROM g_symbol WHERE submission_id = ? AND sym_id = ?");
  const cross_repo = [...best.values()]
    .map((l) => ({ repo: l.repo as string, route: `${l.verb} ${l.path}`, consumer: ((nameOf.get(l.sub, l.symbol) as Row | null)?.qualified ?? l.symbol) as string }))
    .sort((a, b) => a.repo.localeCompare(b.repo) || a.route.localeCompare(b.route) || a.consumer.localeCompare(b.consumer));

  const reasons: string[] = [];
  if (root.kind === "interface") reasons.push("đích là interface: nơi dùng qua kiểu cài đặt có thể thiếu");
  const seedJson = json(seeds);
  if (db.query(
    `SELECT 1 FROM g_edge WHERE submission_id = ?1 AND kind = 'injects' AND (dst IN (SELECT value FROM json_each(?2)) OR src IN (SELECT value FROM json_each(?2))) LIMIT 1`,
  ).get(sub, seedJson)) reasons.push("đích có cạnh injects: nơi dùng qua DI có thể thiếu");
  // g_unresolved keeps (symbol, cause, count) and no call name, so a row cannot be tied to this target: the reason is repo-wide.
  const unresolved = states.some((s) => db.query("SELECT 1 FROM g_unresolved WHERE submission_id = ? LIMIT 1").get(s.submission_id));
  if (unresolved) reasons.push("repo có lời gọi chưa phân giải (g_unresolved): có thể còn nơi gọi chưa thấy");

  if (bare.length) reasons.push(`repo chưa có đồ thị: ${bare.join(", ")}; nơi dùng ở đó chưa được tính`);

  const total = counts.reduce((a, b) => a + b, 0);
  return {
    target: stepOf(state, root), counts, levels, flows, modules, routes, cross_repo,
    risk: riskOf({ direct: counts[0]!, flows: flows.length, modules: modules.length, total }),
    epistemic: { bound: reasons.length ? "lower" : "exact", reasons },
    staleness: staleness(db, p.id, state, opts.head),
  };
}

/** Marks of the by-name answer given when graphImpact returned null: no graph behind it, so it is a lower bound. */
export function noGraphMarks(db: Database, project: string, branch?: string, head?: string) {
  const p = findProject(db, project);
  if (!p) return null;
  const all = selectStates(db, p, branch);
  const bare = all.filter((s) => !hasGraph(db, s.submission_id)).map((s) => s.repo);
  const values = [...new Set(all.map((s) => staleness(db, p.id, s, head)))];
  return {
    graph: "absent" as const,
    reason: "chưa có đồ thị",
    epistemic: {
      bound: "lower" as const,
      reasons: [bare.length ? `repo chưa có đồ thị: ${bare.join(", ")}` : "đích không có trong đồ thị của repo nào"],
    },
    staleness: (values.length === 1 ? values[0]! : "unknown") as GraphImpact["staleness"],
  };
}
