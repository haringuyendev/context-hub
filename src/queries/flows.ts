import type { Database } from "bun:sqlite";
import type { GFlow } from "../../engine/graph/types.ts";
import { hasGraph } from "../ingest-graph.ts";
import { atOf, encodeRef } from "../ref.ts";
import { decodeCursor, MAX_REPLY_BYTES, pageObject, type More } from "../reply.ts";
import { ftsTerms } from "../text.ts";
import { empty, findProject, selectStates, type Empty, type RepoState, type Row, type Source } from "./common.ts";

/** A step of a flow; `confidence`/`reason` appear only on a step that is a guess (an entity reached by a low-confidence edge). */
export type FlowStep = { name: string; at: string; ref: string; confidence?: string; reason?: string };
export type FlowHit = { id: string; label: string; kind: GFlow["kind"]; repo: string; steps: FlowStep[]; hits: number };
export type FlowAnswer = {
  flows: FlowHit[]; symbols: FlowStep[]; graph: "present" | "absent"; without_graph?: string[]; reason?: string; more?: More; truncated?: true;
};

/** Symbols one keyword query may match in one repo before flows are gathered. */
const MATCH_LIMIT = 200;

export const stepOf = (state: RepoState, s: Row, guess?: Row): FlowStep => {
  const source: Source = {
    submission_id: state.submission_id, repo: state.repo, branch: state.branch, commit: state.commit,
    file: s.file, line: s.line, kind: "code",
  };
  return { name: s.name, at: atOf(source), ref: encodeRef(source), ...(guess ? { confidence: guess.confidence, reason: guess.reason } : {}) };
};

/**
 * Flows whose steps hold a symbol matching `query` (FTS over name, qualified name, summary and routes),
 * best total match first, plus matching symbols that lie on no flow. Reads the latest submission of each
 * repo-branch in scope; a submission without a graph yields `graph: "absent"` and a reason.
 */
export function findFlows(
  db: Database, project: string, query: string, opts: {
    repo?: string; branch?: string; cursor?: string; limit?: number;
    /** The call `more` points at, and the byte cap of a page: the caller says which tool and arguments return the next page. */
    call?: { tool: string; args: Record<string, unknown>; key?: string }; maxBytes?: number;
  } = {},
): FlowAnswer | Empty {
  const p = findProject(db, project);
  if (!p) return empty("project_not_found");
  const call = opts.call ?? {
    tool: "hub", key: "hub:find",
    args: { mode: "find", q: query, project, ...(opts.repo ? { repo: opts.repo } : {}), ...(opts.branch ? { branch: opts.branch } : {}) },
  };
  const start = decodeCursor(call.key ?? call.tool, opts.cursor);
  const states = selectStates(db, p, opts.branch).filter((s) => opts.repo === undefined || s.repo === opts.repo);
  if (!states.length) return empty("no_index");
  const graphed = states.filter((s) => hasGraph(db, s.submission_id));
  if (!graphed.length) return { flows: [], symbols: [], graph: "absent", reason: "chưa có đồ thị" };
  const withoutGraph = states.filter((s) => !graphed.includes(s)).map((s) => s.repo);
  const limit = opts.limit ?? MATCH_LIMIT;
  let capped = false;
  const match = ftsTerms(query);
  if (!match) return empty("no_match");

  const found: { flow: FlowHit; score: number }[] = [];
  const loose: { step: FlowStep; score: number }[] = [];
  for (const state of graphed) {
    const hits = db.query(
      `SELECT s.sym_id, s.name, s.file, s.line, -bm25(g_symbol_fts) AS score
       FROM g_symbol_fts JOIN g_symbol s ON s.id = g_symbol_fts.rowid
       WHERE g_symbol_fts MATCH ?1 AND s.submission_id = ?2 ORDER BY bm25(g_symbol_fts), s.id LIMIT ?3`,
    ).all(match, state.submission_id, limit + 1) as Row[];
    if (hits.length > limit) {
      capped = true;
      hits.length = limit;
    }
    if (!hits.length) continue;
    const scoreOf = new Map(hits.map((h) => [h.sym_id as string, h.score as number]));
    const onFlow = new Set<string>();
    const matched = JSON.stringify([...scoreOf.keys()]);
    // A flow holds a match when a step is the symbol, or a step uses the matched entity (the flow ends at the data it touches).
    const flowRows = db.query(
      `SELECT DISTINCT f.flow_id, f.label, f.kind FROM g_flow f JOIN g_flow_step st
         ON st.submission_id = f.submission_id AND st.flow_id = f.flow_id
       WHERE f.submission_id = ?1 AND (st.symbol IN (SELECT value FROM json_each(?2)) OR st.symbol IN
         (SELECT src FROM g_edge WHERE submission_id = ?1 AND kind = 'uses_entity' AND dst IN (SELECT value FROM json_each(?2))))
       ORDER BY f.flow_id`,
    ).all(state.submission_id, matched) as Row[];
    for (const f of flowRows) {
      const steps = db.query(
        `SELECT st.symbol, s.name, s.file, s.line FROM g_flow_step st JOIN g_symbol s
           ON s.submission_id = st.submission_id AND s.sym_id = st.symbol
         WHERE st.submission_id = ? AND st.flow_id = ? ORDER BY st.idx`,
      ).all(state.submission_id, f.flow_id) as Row[];
      const inFlow = new Set(steps.map((st) => st.symbol as string));
      const entities = db.query(
        `SELECT DISTINCT s.sym_id AS symbol, s.name, s.file, s.line, e.confidence, e.reason FROM g_edge e
           JOIN g_symbol s ON s.submission_id = e.submission_id AND s.sym_id = e.dst
         WHERE e.submission_id = ?1 AND e.kind = 'uses_entity' AND e.dst IN (SELECT value FROM json_each(?2))
           AND e.src IN (SELECT symbol FROM g_flow_step WHERE submission_id = ?1 AND flow_id = ?3) ORDER BY e.dst`,
      ).all(state.submission_id, matched, f.flow_id) as Row[];
      const guessed = new Map<string, Row>();
      for (const e of entities) if (!inFlow.has(e.symbol) && !guessed.has(e.symbol)) guessed.set(e.symbol, e);
      // Only real matches on the call steps count; an entity reached by a guessed edge may qualify a flow but never ranks it.
      let score = 0;
      let count = 0;
      for (const st of steps) {
        const sc = scoreOf.get(st.symbol);
        if (sc === undefined) continue;
        score += sc;
        count++;
        onFlow.add(st.symbol);
      }
      for (const id of guessed.keys()) onFlow.add(id);
      if (!count && !guessed.size) continue;
      found.push({
        score,
        flow: {
          id: f.flow_id, label: f.label, kind: f.kind, repo: state.repo, hits: count,
          steps: [...steps.map((st) => stepOf(state, st)), ...[...guessed.values()].map((e) => stepOf(state, e, e))],
        },
      });
    }
    for (const h of hits) if (!onFlow.has(h.sym_id)) loose.push({ step: stepOf(state, h), score: h.score });
  }
  found.sort((a, b) => b.score - a.score || a.flow.id.localeCompare(b.flow.id));
  loose.sort((a, b) => b.score - a.score);
  if (!found.length && !loose.length) return empty("no_match");

  return pageObject({ graph: "present" as const, ...(withoutGraph.length ? { without_graph: withoutGraph } : {}), ...(capped ? { truncated: true as const } : {}) }, { flows: found.map((f) => f.flow), symbols: loose.map((l) => l.step) }, call, start, opts.maxBytes ?? MAX_REPLY_BYTES) as FlowAnswer;
}
