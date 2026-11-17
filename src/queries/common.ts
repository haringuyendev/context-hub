import type { Database } from "bun:sqlite";
import { loadConfig } from "../../engine/config.ts";

export type SourceKind = "code" | "doc" | "note" | "commit" | "knowledge";
/** Where an answer came from; `getSource` turns it back into text. */
export type Source = {
  submission_id: number;
  repo?: string;
  branch?: string;
  file: string;
  line?: number;
  end_line?: number;
  commit?: string;
  kind: SourceKind;
};
/** Commits of the current index that touched an item's files after it was written; unknown when the hub cannot tell. */
export type Stale = { commits: number; index_commit: string } | { unknown: true };
/** "The hub has no data for this", as opposed to an error. */
export type Empty = { items: []; reason: string };

export const empty = (reason: string): Empty => ({ items: [], reason });
export const isEmpty = (x: unknown): x is Empty =>
  !!x && typeof x === "object" && "reason" in x && Array.isArray((x as Empty).items) && (x as Empty).items.length === 0;

/** Only the feature regex is needed server-side, so the defaults (no ctxhub.json) are enough. */
export const CONFIG = loadConfig("/nonexistent");

export type Row = Record<string, any>;
export type Project = { id: number; slug: string; name: string; default_branch: string };
/** The repo-branch a query reads through; `rsk` is its `repo_state_key`. */
export type RepoState = { repo: string; branch: string; submission_id: number; commit: string; rsk: string };
/** What code queries read: the project and one repo_state per repo. */
export type Scope = { project: Project; states: RepoState[]; byRsk: Map<string, RepoState>; rsks: string };

/** SQL fragment matching a JSON array of strings bound as one parameter. */
export const IN_JSON = "IN (SELECT value FROM json_each(?))";

export const opt = <T>(x: T | null | undefined): T | undefined => (x === null ? undefined : x);

export function findProject(db: Database, slug: string): Project | null {
  return db.query("SELECT id, slug, name, default_branch FROM projects WHERE slug = ?").get(slug) as Project | null;
}

/**
 * One repo_state per repo: the requested branch (default: the project's default branch), else
 * that repo's most recently updated branch. Results carry the branch they were read from.
 */
export function selectStates(db: Database, project: Project, branch?: string): RepoState[] {
  const wanted = branch ?? project.default_branch;
  const rows = db.query(
    `SELECT repo, branch, submission_id, "commit" AS "commit" FROM repo_state WHERE project_id = ?
     ORDER BY repo, updated_at DESC, submission_id DESC`,
  ).all(project.id) as Omit<RepoState, "rsk">[];
  const byRepo = new Map<string, Omit<RepoState, "rsk">>();
  for (const r of rows) {
    const chosen = byRepo.get(r.repo);
    if (!chosen || (r.branch === wanted && chosen.branch !== wanted)) byRepo.set(r.repo, r);
  }
  return [...byRepo.values()].map((r) => ({ ...r, rsk: `${project.id}|${r.repo}|${r.branch}` }));
}

/** Scope for code queries, or why there is none. */
export function codeScope(db: Database, slug: string, branch?: string): Scope | Empty {
  const project = findProject(db, slug);
  if (!project) return empty("project_not_found");
  const states = selectStates(db, project, branch);
  if (!states.length) return empty("no_index");
  return { project, states, byRsk: new Map(states.map((s) => [s.rsk, s])), rsks: JSON.stringify(states.map((s) => s.rsk)) };
}

export const parseJson = (json: string | null): any[] => (json ? JSON.parse(json) : []);

export type Item = { row: Row; state: RepoState };

/** Rows of `table` in scope matching `where` (which may use `?` for `params`), each with its repo_state. */
export function rowsOf(db: Database, scope: Scope, table: string, where: string, ...params: (string | number)[]): Item[] {
  const rows = db.query(`SELECT * FROM ${table} WHERE repo_state_key ${IN_JSON} AND (${where}) ORDER BY repo_state_key, id`)
    .all(scope.rsks, ...params) as Row[];
  return rows.map((row) => ({ row, state: scope.byRsk.get(row.repo_state_key)! }));
}

/** `repo`, `branch` and `source` of an index row read through `state`. */
export const at = (state: RepoState, row: Row, kind: SourceKind = "code") =>
  ({ repo: state.repo, branch: state.branch, source: codeSource(state, row, kind) });

/** Source of an index row read through `state`; `row` has `loc_*` columns or `file`. */
export function codeSource(state: RepoState, row: Row, kind: SourceKind = "code"): Source {
  return {
    submission_id: state.submission_id, repo: state.repo, branch: state.branch, commit: state.commit,
    file: row.loc_file ?? row.file ?? "", line: opt(row.loc_line), end_line: opt(row.loc_end_line), kind,
  };
}

/** Lower-case, no Vietnamese diacritics: for plain substring filters outside FTS. */
export function fold(s: string): string {
  return s.normalize("NFD").replace(/\p{M}/gu, "").replace(/[đĐ]/g, "d").toLowerCase();
}

export type SymbolInfo = {
  id: string; kind: string; name: string; container?: string; signature?: string;
  feature?: string; module?: string; repo: string; branch: string; source: Source;
};

export function toSymbol(row: Row, state: RepoState): SymbolInfo {
  return {
    id: row.sym_id, kind: row.kind, name: row.name, container: opt(row.container), signature: opt(row.signature),
    feature: opt(row.feature), module: opt(row.module), repo: state.repo, branch: state.branch, source: codeSource(state, row),
  };
}
