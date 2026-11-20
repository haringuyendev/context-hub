import type { Database } from "bun:sqlite";
import { type RepoState, type Row, type Scope } from "./queries/common.ts";
import { tableLinks } from "./queries/links.ts";
import { foldText, ftsTerms, splitIdentifier } from "./text.ts";

/** Repo-states a project's features are read from: every repo and branch the hub holds. */
function projectScope(db: Database, projectId: number): Scope | null {
  const project = db.query("SELECT id, slug, name, default_branch FROM projects WHERE id = ?").get(projectId) as Scope["project"] | null;
  if (!project) return null;
  const rows = db.query(`SELECT repo, branch, submission_id, "commit" AS "commit" FROM repo_state WHERE project_id = ?`)
    .all(projectId) as Omit<RepoState, "rsk">[];
  const states = rows.map((r) => ({ ...r, rsk: `${projectId}|${r.repo}|${r.branch}` }));
  return { project, states, byRsk: new Map(states.map((s) => [s.rsk, s])), rsks: JSON.stringify(states.map((s) => s.rsk)) };
}

type Words = Map<string, Set<string>>;

/** Adds the folded words of `identifiers` to the feature `code`. */
function addWords(words: Words, code: string | null, ...identifiers: (string | null | undefined)[]): void {
  if (!code || !words.has(code)) return;
  const set = words.get(code)!;
  for (const id of identifiers) if (id) for (const w of splitIdentifier(id)) set.add(foldText(w));
}

/**
 * Search text of the features of one project (only `codes` when given), written to `feature_search`:
 * code, module, controller, method, route segments, handler, request, entity tables, document headings and the
 * titles of the active knowledge items that reference the feature. `codes` match case-insensitively.
 * Features that no longer exist lose their row.
 */
export function rebuildFeatureSearch(db: Database, projectId: number, codes?: string[]): void {
  const scope = projectScope(db, projectId);
  const only = codes ? JSON.stringify(codes) : null;
  db.transaction(() => {
    const words: Words = new Map();
    if (scope && scope.states.length) {
      const read = (table: string, cols: string, codeCol: string) =>
        db.query(
          `SELECT ${cols} FROM ${table} WHERE repo_state_key IN (SELECT value FROM json_each(?1))
           AND (?2 IS NULL OR upper(${codeCol}) IN (SELECT upper(value) FROM json_each(?2)))`,
        ).all(scope.rsks, only) as Row[];
      const features = read("features", "code, module", "code");
      for (const f of features) if (!words.has(f.code)) words.set(f.code, new Set());
      for (const f of features) addWords(words, f.code, f.code, f.module);
      for (const e of read("endpoints", "feature, controller, method, route", "feature")) addWords(words, e.feature, e.controller, e.method, e.route);
      for (const h of read("handlers", "feature, handler, request", "feature")) addWords(words, h.feature, h.handler, h.request);
      const links = tableLinks(db, scope);
      for (const state of scope.states) for (const code of words.keys()) addWords(words, code, ...links.tables(state, code));
    }

    const texts = new Map<string, string>();
    const headings = db.query(
      `SELECT DISTINCT j.value AS code, c.heading FROM chunks c, json_each(c.features_json) j
       WHERE c.project_id = ?1 AND c.origin IN ('document', 'repo-doc') AND c.heading != '' AND (?2 IS NULL OR upper(j.value) IN (SELECT upper(value) FROM json_each(?2)))
       ORDER BY c.id`,
    ).all(projectId, only) as Row[];
    const headingOf = new Map<string, string[]>();
    for (const h of headings) headingOf.set(h.code, [...(headingOf.get(h.code) ?? []), foldText(h.heading)]);
    const titleOf = new Map<string, string[]>();
    const byUpper = new Map([...words.keys()].map((c) => [c.toUpperCase(), c]));
    for (const n of activeNames(db, projectId)) {
      const code = byUpper.get(n.ref.toUpperCase());
      if (code) titleOf.set(code, [...(titleOf.get(code) ?? []), foldText(n.title)]);
    }
    for (const [code, set] of words) texts.set(code, [...set, ...(headingOf.get(code) ?? []), ...(titleOf.get(code) ?? [])].join(" "));

    const stale = db.query("SELECT id, code FROM feature_search WHERE project_id = ?1 AND (?2 IS NULL OR upper(code) IN (SELECT upper(value) FROM json_each(?2)))")
      .all(projectId, only) as { id: number; code: string }[];
    const dropRow = db.prepare("DELETE FROM feature_search WHERE id = ?");
    const dropFts = db.prepare("DELETE FROM feature_search_fts WHERE rowid = ?");
    for (const s of stale) {
      if (texts.has(s.code)) continue;
      dropFts.run(s.id);
      dropRow.run(s.id);
    }
    const existing = new Map(stale.map((s) => [s.code, s.id]));
    const insert = db.prepare("INSERT INTO feature_search(project_id, code, text) VALUES (?, ?, ?)");
    const update = db.prepare("UPDATE feature_search SET text = ? WHERE id = ?");
    const addFts = db.prepare("INSERT INTO feature_search_fts(rowid, text) VALUES (?, ?)");
    for (const [code, text] of texts) {
      const id = existing.get(code);
      if (id === undefined) {
        addFts.run(insert.run(projectId, code, text).lastInsertRowid, text);
      } else {
        dropFts.run(id);
        update.run(text, id);
        addFts.run(id, text);
      }
    }
  })();
}

const GAP_SQL = `
  SELECT DISTINCT rs.project_id AS project_id, f.code AS code FROM features f
  JOIN repo_state rs ON f.repo_state_key = rs.project_id || '|' || rs.repo || '|' || rs.branch
  WHERE NOT EXISTS (SELECT 1 FROM feature_search s WHERE s.project_id = rs.project_id AND s.code = f.code)`;

/**
 * Gives every feature without search text its row: hubs indexed before the table existed.
 * A hub that is up to date returns without taking the write lock.
 */
export function ensureFeatureSearch(db: Database): void {
  if (!db.query(`${GAP_SQL} LIMIT 1`).get()) return;
  // Read again under the write lock: another process opening the database now may have filled the gap already.
  db.transaction(() => {
    const byProject = new Map<number, string[]>();
    for (const g of db.query(GAP_SQL).all() as { project_id: number; code: string }[]) {
      byProject.set(g.project_id, [...(byProject.get(g.project_id) ?? []), g.code]);
    }
    for (const [projectId, codes] of byProject) rebuildFeatureSearch(db, projectId, codes);
  }).immediate();
}

/** Feature codes of a project matching any word of `query`, best first. */
export function searchFeatureCodes(db: Database, projectId: number, query: string): { code: string; score: number }[] {
  const terms = ftsTerms(query);
  if (!terms) return [];
  const rows = db.query(
    `SELECT s.code AS code, bm25(feature_search_fts) AS rank FROM feature_search_fts
     JOIN feature_search s ON s.id = feature_search_fts.rowid
     WHERE feature_search_fts MATCH ? AND s.project_id = ? ORDER BY rank, s.code`,
  ).all(terms, projectId) as { code: string; rank: number }[];
  return rows.map((r) => ({ code: r.code, score: -r.rank }));
}

/** Newest version of every knowledge item of a project that is active, once for each feature code in its refs (as written). */
function activeNames(db: Database, projectId: number, code?: string): { ref: string; title: string; agent: string | null; updated_at: string }[] {
  return db.query(
    `SELECT j.value AS ref, k.title AS title, k.agent AS agent, s.created_at AS updated_at
     FROM knowledge k JOIN submissions s ON s.id = k.submission_id, json_each(k.refs_json, '$.features') j
     WHERE k.project_id = ?1 AND k.status = 'active' AND (?2 IS NULL OR upper(j.value) = upper(?2))
       AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
     ORDER BY s.created_at, k.submission_id`,
  ).all(projectId, code ?? null) as { ref: string; title: string; agent: string | null; updated_at: string }[];
}

/** The names knowledge items give a feature: title, the agent that wrote it (when known) and when, oldest first. */
export function featureNames(db: Database, projectId: number, code: string): { title: string; agent?: string; updated_at: string }[] {
  return activeNames(db, projectId, code).map((n) => ({ title: n.title, ...(n.agent ? { agent: n.agent } : {}), updated_at: n.updated_at }));
}
