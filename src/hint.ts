import type { Database } from "bun:sqlite";
import type { AuthUser } from "./auth.ts";
import { hasGraph } from "./ingest-graph.ts";
import { findProject, selectStates, type Row } from "./queries/common.ts";

/** Entries per list. */
export const HINT_LIST_MAX = 5;
/** Longest name the hint looks up. */
export const HINT_NAME_MAX = 200;

export type NameHint = { name: string; callers: string[]; callees: string[]; flows: string[] };

const at = (file: unknown, line: unknown) => `${file}:${line}`;

/**
 * Index lines for one symbol name in the latest submission of `q.repo` (its `repo_state`): who calls it, what it calls
 * and the flows it sits on, each at most 5 as `name (file:line)`. Pointers only, never code. Null for an unknown
 * project, repo or name, a submission without a graph, or a name with nothing around it. Any signed-in user may ask,
 * as for the other read routes.
 */
export function hintForName(db: Database, _user: AuthUser, q: { project: string; repo: string; name: string }): NameHint | null {
  if (!q.name || q.name.length > HINT_NAME_MAX) return null;
  const project = findProject(db, q.project);
  if (!project) return null;
  const state = selectStates(db, project).find((s) => s.repo === q.repo);
  if (!state || !hasGraph(db, state.submission_id)) return null;
  const sub = state.submission_id;

  const matched = db.query("SELECT sym_id FROM g_symbol WHERE submission_id = ? AND name = ? COLLATE NOCASE LIMIT 50").all(sub, q.name) as Row[];
  if (!matched.length) return null;
  const ids = JSON.stringify(matched.map((m) => m.sym_id));

  const label = (r: Row) => `${r.qualified || r.name} (${at(r.file, r.line)})`;
  const neighbours = (from: "src" | "dst", to: "src" | "dst"): string[] => {
    const rows = db.query(
      `SELECT DISTINCT s.qualified, s.name, s.file, s.line FROM g_edge e JOIN g_symbol s ON s.submission_id = e.submission_id AND s.sym_id = e.${to}
       WHERE e.submission_id = ?1 AND e.kind = 'calls' AND e.${from} IN (SELECT value FROM json_each(?2))
         AND e.${to} NOT IN (SELECT value FROM json_each(?2)) ORDER BY s.file, s.line LIMIT ${HINT_LIST_MAX}`,
    ).all(sub, ids) as Row[];
    return rows.map(label);
  };
  const callers = neighbours("dst", "src");
  const callees = neighbours("src", "dst");
  const flowRows = db.query(
    `SELECT DISTINCT f.flow_id, f.label, s.file, s.line FROM g_flow f
       JOIN g_flow_step st ON st.submission_id = f.submission_id AND st.flow_id = f.flow_id
       LEFT JOIN g_symbol s ON s.submission_id = f.submission_id AND s.sym_id = f.entry
     WHERE f.submission_id = ?1 AND st.symbol IN (SELECT value FROM json_each(?2)) ORDER BY f.flow_id LIMIT ${HINT_LIST_MAX}`,
  ).all(sub, ids) as Row[];
  const flows = flowRows.map((f) => (f.file ? `${f.label} (${at(f.file, f.line)})` : String(f.label)));

  if (!callers.length && !callees.length && !flows.length) return null;
  return { name: q.name, callers, callees, flows };
}
