import type { Database } from "bun:sqlite";
import { extractFeatureCodes } from "../../engine/features.ts";
import type { KnowledgeStatus } from "../knowledge.ts";
import {
  CONFIG, empty, findProject, IN_JSON, opt, selectStates, codeSource,
  type Empty, type Project, type RepoState, type Row, type Source,
} from "./common.ts";

export type SearchKind = "doc" | "feature" | "symbol" | "commit" | "note" | "file" | "knowledge";
/** `status` is set on knowledge hits only: a superseded or retired item is found too, and says so. */
export type SearchHit = { kind: SearchKind; title: string; snippet: string; score: number; source: Source; status?: KnowledgeStatus };
export type SearchOptions = { project?: string; kinds?: SearchKind[]; limit?: number; branch?: string };

const ALL_KINDS: SearchKind[] = ["doc", "feature", "symbol", "commit", "note", "file", "knowledge"];
/** Bonus for a hit whose feature codes include one named in the query. */
const CODE_BOOST = 10;

/**
 * Most hits one search returns, and the default. Twenty hits are about 9 KB of JSON; an agent that asked for a hundred
 * got about 45 KB per call and spent its turn reading them. A caller narrows with `kinds`, `project` or better words.
 */
export const SEARCH_MAX = 20;
export const searchLimit = (asked: number | undefined): number => Math.min(asked ?? SEARCH_MAX, SEARCH_MAX);

type Hit = SearchHit & { key: string; features: string[] };
type Query = { match: string; codes: string[]; trigram: string | null };
/** FTS5 trigram matches only terms of at least this many characters. */
const TRIGRAM_MIN = 3;

/**
 * Full-text search over docs, notes, knowledge items, features, symbols and commits. Each whitespace-separated
 * word becomes a quoted FTS token, OR-ed; score is `-bm25`, +10 when the hit carries a feature
 * code from the query. Terms of 3+ characters also match file paths and symbol names by any part.
 */
export function search(db: Database, query: string, opts: SearchOptions = {}): SearchHit[] | Empty {
  const projects = opts.project === undefined
    ? db.query("SELECT id, slug, name, default_branch FROM projects ORDER BY id").all() as Project[]
    : [findProject(db, opts.project)];
  if (projects.some((p) => !p)) return empty("project_not_found");
  const q = ftsQuery(query);
  if (!q) return empty("no_match");

  const kinds = new Set(opts.kinds?.length ? opts.kinds : ALL_KINDS);
  const hits: Hit[] = [];
  for (const project of projects as Project[]) hits.push(...searchProject(db, project, q, kinds, opts.branch));
  for (const h of hits) if (h.features.some((f) => q.codes.includes(f))) h.score += CODE_BOOST;
  hits.sort((a, b) => b.score - a.score || a.key.localeCompare(b.key));
  const top = hits.slice(0, searchLimit(opts.limit)).map(({ kind, title, snippet, score, source, status }) => ({ kind, title, snippet, score, source, ...(status ? { status } : {}) }));
  return top.length ? top : empty("no_match");
}

function ftsQuery(query: string): Query | null {
  const codes = extractFeatureCodes(query.toUpperCase(), CONFIG);
  const tokens = query.split(/\s+/).filter((t) => /[\p{L}\p{N}]/u.test(t));
  if (!tokens.length) return null;
  const quoted = tokens.map((t) => (codes.includes(t.toUpperCase()) ? t.toUpperCase() : t)).map((t) => `"${t.replaceAll('"', '""')}"`);
  const long = quoted.filter((t) => [...t].length - 2 >= TRIGRAM_MIN);
  return { match: quoted.join(" OR "), codes, trigram: long.length ? long.join(" OR ") : null };
}

const parse = (json: string | null): string[] => (json ? JSON.parse(json) : []);
const firstLine = (s: string | null) => (s ?? "").split("\n")[0];

function searchProject(db: Database, project: Project, q: Query, kinds: Set<SearchKind>, branch?: string): Hit[] {
  const states = selectStates(db, project, branch);
  const byRsk = new Map(states.map((s) => [s.rsk, s]));
  const rsks = JSON.stringify(states.map((s) => s.rsk));
  const hits: Hit[] = [];

  const origins = [...(kinds.has("doc") ? ["document", "repo-doc"] : []), ...(kinds.has("note") ? ["note", "summary"] : []), ...(kinds.has("knowledge") ? ["knowledge"] : [])];
  if (origins.length) {
    const rows = db.query(
      `SELECT c.id, c.submission_id, c.file, c.heading, c.line, c.origin, c.features_json, s.repo, s.branch, s."commit" AS "commit",
         -bm25(chunks_fts) AS score, snippet(chunks_fts, 0, '', '', '…', 16) AS snip, k.status AS status
       FROM chunks_fts JOIN chunks c ON c.id = chunks_fts.rowid JOIN submissions s ON s.id = c.submission_id
         LEFT JOIN knowledge k ON k.submission_id = c.submission_id
       WHERE chunks_fts MATCH ? AND c.project_id = ? AND c.origin ${IN_JSON}
         AND (c.origin != 'repo-doc' OR c.submission_id ${IN_JSON})`,
    ).all(q.match, project.id, JSON.stringify(origins), JSON.stringify(states.map((s) => s.submission_id))) as Row[];
    for (const r of rows) {
      if (r.origin === "knowledge") {
        hits.push({
          key: `chunk:${String(r.id).padStart(12, "0")}`, kind: "knowledge", title: r.heading, snippet: r.snip, score: r.score,
          features: [], status: r.status, source: { submission_id: r.submission_id, repo: r.repo || undefined, file: r.file, kind: "knowledge" },
        });
        continue;
      }
      const kind = r.origin === "document" || r.origin === "repo-doc" ? "doc" : "note";
      hits.push({
        key: `chunk:${String(r.id).padStart(12, "0")}`, kind, title: r.heading ? `${r.file} › ${r.heading}` : r.file,
        snippet: r.snip, score: r.score, features: parse(r.features_json),
        source: {
          submission_id: r.submission_id, repo: r.repo || undefined, branch: r.branch || undefined, commit: r.commit || undefined,
          file: r.file, line: opt(r.line), kind,
        },
      });
    }
  }
  /** Matching rows of an index table; `column` is the FTS column for the snippet (-1: best). */
  const index = (fts: string, table: string, column: number) =>
    db.query(
      `SELECT t.*, -bm25(${fts}) AS score, snippet(${fts}, ${column}, '', '', '…', 16) AS snip
       FROM ${fts} JOIN ${table} t ON t.id = ${fts}.rowid WHERE ${fts} MATCH ? AND t.repo_state_key ${IN_JSON}`,
    ).all(q.match, rsks) as Row[];

  if (kinds.has("feature")) {
    for (const r of index("features_fts", "features", -1)) {
      const files = parse(r.files_json);
      hits.push({
        key: `feature:${String(r.id).padStart(12, "0")}`, kind: "feature", title: r.name ? `${r.code} ${r.name}` : r.code,
        snippet: r.snip, score: r.score, features: [r.code], source: codeSource(byRsk.get(r.repo_state_key)!, { file: files[0] }),
      });
    }
  }
  if (kinds.has("symbol")) {
    for (const r of index("symbols_fts", "symbols", -1)) {
      hits.push({
        key: `symbol:${String(r.id).padStart(12, "0")}`, kind: "symbol", title: r.container ? `${r.container}.${r.name}` : r.name,
        snippet: r.snip, score: r.score, features: r.feature ? [r.feature] : [], source: codeSource(byRsk.get(r.repo_state_key)!, r),
      });
    }
  }
  if (kinds.has("commit")) {
    for (const r of index("commits_fts", "commits", 0)) {
      hits.push({
        key: `commit:${String(r.id).padStart(12, "0")}`, kind: "commit", title: firstLine(r.message), snippet: r.snip,
        score: r.score, features: parse(r.features_json),
        source: codeSource(byRsk.get(r.repo_state_key)!, { file: r.hash }, "commit"),
      });
    }
  }
  if (q.trigram && (kinds.has("file") || kinds.has("symbol"))) {
    const seen = new Set(hits.map((h) => h.key));
    for (const h of pathHits(db, q.trigram, rsks, byRsk)) if (kinds.has(h.kind) && !seen.has(h.key)) hits.push(h);
  }
  return hits;
}

/** File and symbol hits from the trigram table: any part of a path or a name matches. */
function pathHits(db: Database, match: string, rsks: string, byRsk: Map<string, RepoState>): Hit[] {
  const rows = db.query(
    `SELECT paths_fts.kind AS kind, paths_fts.ref AS ref, paths_fts.text AS text, -bm25(paths_fts) AS score,
       f.path AS path, s.container AS container, s.name AS name, s.feature AS feature, s.loc_file, s.loc_line, s.loc_end_line,
       paths_fts.repo_state_key AS repo_state_key
     FROM paths_fts
       LEFT JOIN files f ON paths_fts.kind = 'file' AND f.id = paths_fts.ref
       LEFT JOIN symbols s ON paths_fts.kind = 'symbol' AND s.id = paths_fts.ref
     WHERE paths_fts MATCH ? AND paths_fts.repo_state_key ${IN_JSON}`,
  ).all(match, rsks) as Row[];
  return rows.map((r): Hit => {
    const state = byRsk.get(r.repo_state_key)!;
    const key = `${r.kind}:${String(r.ref).padStart(12, "0")}`;
    if (r.kind === "file") {
      return { key, kind: "file", title: r.path, snippet: r.path, score: r.score, features: [], source: codeSource(state, { file: r.path }) };
    }
    return {
      key, kind: "symbol", title: r.container ? `${r.container}.${r.name}` : r.name, snippet: r.text, score: r.score,
      features: r.feature ? [r.feature] : [], source: codeSource(state, r),
    };
  });
}
