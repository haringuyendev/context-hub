import type { Database } from "bun:sqlite";
import { IN_JSON, opt, parseJson, type RepoState, type Row, type Scope, type Source } from "./common.ts";

/**
 * Which entity tables each feature touches, computed once per call: a table belongs to a feature
 * when its name appears as a whole word in the body of one of the feature's symbols.
 */
export type TableLinks = {
  /** Tables of `code` in this repo_state. */
  tables(state: RepoState, code: string): Set<string>;
  /** Entity table names mentioned (whole word) in `text`. */
  mentioned(text: string): string[];
  /** Number of entity rows per table name in this repo_state. */
  entityCount(state: RepoState, table: string): number;
};

const WORD = /^[A-Za-z0-9_]+$/;
const TOKEN = /[A-Za-z0-9_]+/g;
const escapeRe =(s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export function tableLinks(db: Database, scope: Scope, code?: string): TableLinks {
  const entities = db.query(
    `SELECT repo_state_key, table_name, COUNT(*) AS n FROM entities
     WHERE repo_state_key ${IN_JSON} AND table_name IS NOT NULL AND table_name != '' GROUP BY repo_state_key, table_name`,
  ).all(scope.rsks) as Row[];
  const counts = new Map<string, Map<string, number>>();
  for (const e of entities) {
    if (!counts.has(e.repo_state_key)) counts.set(e.repo_state_key, new Map());
    counts.get(e.repo_state_key)!.set(e.table_name, e.n);
  }
  // Whole-word match. Identifier-like names (the usual case) are looked up per token; any other
  // name goes through one regex, longest first so a table never matches as a prefix of a longer one.
  const names = [...new Set(entities.map((e) => e.table_name as string))];
  const words = new Set(names.filter((n) => WORD.test(n)));
  const others = names.filter((n) => !WORD.test(n)).sort((a, b) => b.length - a.length);
  const re = others.length ? new RegExp(`(?<![A-Za-z0-9_])(?:${others.map(escapeRe).join("|")})(?![A-Za-z0-9_])`, "g") : null;
  const mentioned = (text: string) => {
    const found = new Set<string>();
    for (const token of text.match(TOKEN) ?? []) if (words.has(token)) found.add(token);
    if (re) for (const m of text.match(re) ?? []) found.add(m);
    return [...found];
  };

  const links = new Map<string, Set<string>>(); // "<rsk>\n<feature>" -> tables
  const symbols = db.query(
    `SELECT repo_state_key, feature, body FROM symbols
     WHERE repo_state_key ${IN_JSON} AND feature IS NOT NULL AND body IS NOT NULL AND (?2 IS NULL OR feature = ?2)`,
  ).all(scope.rsks, code ?? null) as Row[];
  for (const s of symbols) {
    const own = counts.get(s.repo_state_key);
    if (!own) continue;
    for (const t of mentioned(s.body)) {
      if (!own.has(t)) continue;
      const key = `${s.repo_state_key}\n${s.feature}`;
      if (!links.has(key)) links.set(key, new Set());
      links.get(key)!.add(t);
    }
  }
  return {
    tables: (state, c) => links.get(`${state.rsk}\n${c}`) ?? new Set(),
    mentioned,
    entityCount: (state, t) => counts.get(state.rsk)?.get(t) ?? 0,
  };
}

/** Chunks a feature can cite: documents of the project and the current repo-docs of the scope. */
function docRows(db: Database, scope: Scope, cols: string): Row[] {
  return db.query(
    `SELECT ${cols} FROM chunks c JOIN submissions s ON s.id = c.submission_id
     WHERE c.project_id = ? AND (c.origin = 'document' OR (c.origin = 'repo-doc' AND c.submission_id ${IN_JSON}))
     ORDER BY c.id`,
  ).all(scope.project.id, JSON.stringify(scope.states.map((s) => s.submission_id))) as Row[];
}

/** Doc chunks carrying `code` in their features. */
export function docsOf(db: Database, scope: Scope, code: string) {
  return docRows(db, scope, `c.*, s.repo, s.branch, s."commit" AS "commit"`)
    .filter((r) => parseJson(r.features_json).includes(code))
    .map((r) => ({
      file: r.file as string, heading: r.heading as string, text: r.text as string,
      source: {
        submission_id: r.submission_id, repo: r.repo || undefined, branch: r.branch || undefined, commit: r.commit || undefined,
        file: r.file, line: opt(r.line), kind: "doc",
      } as Source,
    }));
}

/** Number of doc chunks per feature code, in one pass. */
export function docCounts(db: Database, scope: Scope): Map<string, number> {
  const counts = new Map<string, number>();
  for (const r of docRows(db, scope, "c.features_json")) {
    for (const code of new Set(parseJson(r.features_json) as string[])) counts.set(code, (counts.get(code) ?? 0) + 1);
  }
  return counts;
}
