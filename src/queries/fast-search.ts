import type { Database } from "bun:sqlite";
import { HttpError } from "../auth.ts";
import { stalenessFor } from "../hub-tool.ts";
import { atOf, encodeRef, withRef } from "../ref.ts";
import { cutText, decodeCursor, pageObject } from "../reply.ts";
import { foldText, ftsTerms, splitIdentifier } from "../text.ts";
import { empty, findProject, IN_JSON, selectStates, type Empty, type RepoState } from "./common.ts";
import { search } from "./search.ts";

export const FAST_SEARCH_BYTES = 6144;
export const FAST_SEARCH_MAX_QUERY_CHARS = 500;
const DEFAULT_DEPTH = 1;
const MAX_DEPTH = 2;
const DEFAULT_LIMIT = 12;
const MAX_LIMIT = 30;
const TRIGRAM_MIN = 3;

export const FAST_SEARCH_DESCRIPTION =
  "Tra cứu khám phá diện rộng trên đồ thị cộng đồng (code + docs) kết hợp FTS/trigram, knowledge, work notes, features và commits. "
  + "Dùng khi tìm tổng quan, khái niệm, ngữ cảnh rộng hoặc repo đa ngôn ngữ; lập kế hoạch/tác động chi tiết dùng `hub`. "
  + "Hỗ trợ mở rộng depth 0..2 hop, trả trong 6.144 byte (có `more` thì gọi lại đúng `more`).";

const STOP_WORDS = new Set([
  // Vietnamese
  "anh", "chi", "em", "toi", "minh", "ban", "va", "la", "cua", "cho", "voi", "trong", "tren", "duoi",
  "mot", "nhung", "cac", "nhieu", "khong", "chua", "co", "duoc", "bi", "boi", "tai", "theo", "ve",
  "nay", "kia", "do", "day", "thi", "ma", "de", "neu", "khi", "cung", "van", "con", "lai", "nua",
  "roi", "da", "dang", "se", "can", "muon", "giup", "lam", "hay", "the", "nao", "gi", "sao", "nhu",
  "tu", "den", "ra", "vao", "len", "xuong", "rat", "hon", "qua", "xem", "tim", "tong", "quan",
  // English
  "the", "and", "for", "with", "this", "that", "from", "are", "was", "were", "have", "has", "had",
  "not", "but", "you", "your", "can", "could", "should", "would", "will", "please", "how", "what",
  "why", "when", "where", "which", "who", "there", "their", "then", "than", "into", "out", "about",
  "just", "also", "some", "any", "all", "get", "got", "let", "need", "want", "help", "show", "find",
]);

const RELATIONAL_TERMS = new Set([
  "call", "calls", "caller", "callers", "callee", "callees", "link", "links", "linked",
  "connect", "connects", "connected", "related", "relation", "depend", "depends", "dependency",
  "dependencies", "import", "imports", "extend", "extends", "implement", "implements",
  "use", "uses", "used", "flow", "flows", "hub", "community", "cluster",
  "goi", "lien", "ket", "noi", "phu", "thuoc", "cum",
]);

const TEST_PATH = /(^|\/)(test|tests|spec|specs|__tests__|HIS\.Tests)\/|\.(test|spec)\.[a-z0-9]+$/i;
const CONFIDENCE_RANK: Record<string, number> = { EXTRACTED: 0, INFERRED: 1, AMBIGUOUS: 2 };

export type FastSearchArgs = {
  query?: string;
  project?: string;
  repo?: string;
  branch?: string;
  head?: string;
  depth?: number;
  limit?: number;
  include_external?: boolean;
  demote_tests?: boolean;
  cursor?: string;
};

type NodeRow = {
  submission_id: number;
  node_id: string;
  label: string;
  file: string;
  line: number;
  kind: string;
  community_id: number;
  degree: number;
  search_text: string;
};

type EdgeRow = {
  submission_id: number;
  src: string;
  dst: string;
  relation: string;
  confidence: string;
  weight: number;
};

type CommunityRow = {
  submission_id: number;
  community_id: number;
  label: string;
  cohesion: number;
  node_count: number;
};

type SeedItem = {
  repo: string;
  id: string;
  label: string;
  kind: string;
  file?: string;
  line?: number;
  community: number | null;
  degree?: number;
  score: number;
  ref?: string;
  at?: string;
};

type NeighborItem = {
  repo: string;
  id: string;
  label: string;
  kind: string;
  file?: string;
  line?: number;
  community: number | null;
  hop: number;
  via: string;
  relation: string;
  confidence?: string;
  ref?: string;
  at?: string;
};

type EdgeItem = {
  repo: string;
  src: string;
  dst: string;
  relation: string;
  confidence: string;
};

type NoteRefItem = {
  repo: string;
  matched: string;
  session_id: string;
  summary: string;
  ref: string;
  at: string;
};

const dVariants = (token: string): string[] => {
  const folded = foldText(token);
  const replaced = foldText(token.replace(/[đĐ]/g, "d"));
  return folded === replaced ? [folded] : [folded, replaced];
};

function tokenizeFastQuery(raw: string): string[] {
  const tokens: string[] = [];
  const rawParts = raw.match(/[\p{L}\p{N}_./-]+/gu) ?? [];
  for (const part of rawParts) {
    const pieces = [part, ...splitIdentifier(part)];
    for (const p of pieces) {
      for (const v of dVariants(p)) {
        const clean = v.replace(/^[^a-z0-9]+|[^a-z0-9]+$/g, "");
        if (clean.length < 2) continue;
        tokens.push(clean);
      }
    }
  }
  const filtered = tokens.filter((t) => !STOP_WORDS.has(t) && !RELATIONAL_TERMS.has(t));
  const chosen = filtered.length ? filtered : tokens.filter((t) => !STOP_WORDS.has(t));
  const finalList = chosen.length ? chosen : tokens;
  return [...new Set(finalList)].slice(0, 16);
}

function projectOf(db: Database, args: { project?: string; repo?: string }): string {
  if (args.project) return args.project;
  const rows = (args.repo
    ? db.query("SELECT DISTINCT p.slug FROM projects p JOIN submissions s ON s.project_id = p.id WHERE s.repo = ? ORDER BY p.slug").all(args.repo)
    : db.query("SELECT slug FROM projects ORDER BY slug").all()) as { slug: string }[];
  if (rows.length !== 1) throw new HttpError(422, "missing_field:project");
  return rows[0]!.slug;
}

function buildRef(state: RepoState, file: string, line?: number): { ref: string; at: string } | undefined {
  if (!file) return undefined;
  const kind = /\.(md|mdx|txt)$/i.test(file) ? "doc" : "code";
  const src = { submission_id: state.submission_id, repo: state.repo, branch: state.branch, commit: state.commit, file, line: line && line > 0 ? line : 1, kind } as const;
  return { ref: encodeRef(src), at: atOf(src) };
}

function safeFtsMatch(terms: string[]): string | null {
  const parts: string[] = [];
  for (const t of terms) {
    const safe = ftsTerms(t);
    if (safe) parts.push(`${safe}*`);
  }
  return parts.length ? parts.join(" OR ") : null;
}

function safeTrigramMatch(terms: string[]): string | null {
  const parts: string[] = [];
  for (const t of terms) {
    if (t.length < TRIGRAM_MIN) continue;
    const escaped = t.replace(/"/g, "\"\"");
    parts.push(`"${escaped}"`);
  }
  return parts.length ? parts.join(" OR ") : null;
}

function scoreSeedNode(
  node: { label: string; file: string; kind: string; degree: number; search_text: string },
  terms: string[],
  demoteTests: boolean,
): { score: number; matchedTerms: string[] } {
  const foldedLabel = foldText(node.label.replace(/[đĐ]/g, "d"));
  const foldedFile = foldText(node.file.replace(/[đĐ]/g, "d"));
  const matchedTerms: string[] = [];
  let bonus = 0;

  for (const term of terms) {
    if (node.search_text.includes(term) || foldedLabel.includes(term) || foldedFile.includes(term)) {
      matchedTerms.push(term);
      if (foldedLabel === term) bonus += 5;
      else if (foldedLabel.startsWith(term)) bonus += 2.5;
      else if (foldedLabel.includes(term)) bonus += 1.5;
      if (foldedFile.includes(term)) bonus += 1;
    }
  }

  if (matchedTerms.length === 0) return { score: 0, matchedTerms: [] };
  const coverage = matchedTerms.length / Math.max(1, terms.length);
  let score = coverage * coverage * 10 + bonus + Math.min(1, Math.log1p(Math.max(0, node.degree)) / 5);
  if (node.kind === "endpoint" || node.kind === "document" || node.kind === "entity") score += 0.5;
  if (demoteTests && node.file && TEST_PATH.test(node.file)) score *= 0.25;
  return { score: Math.round(score * 1000) / 1000, matchedTerms };
}

/**
 * Broad multi-source discovery search across community-clustered discovery graphs,
 * graph-hop neighborhood expansion, and unified Hub search hits (docs, knowledge, notes, features, commits).
 */
export function fastSearch(db: Database, rawArgs: FastSearchArgs): Record<string, unknown> | Empty {
  const start = decodeCursor("fast_search", rawArgs.cursor);
  const query = typeof rawArgs.query === "string" ? rawArgs.query.trim() : "";
  if (!query) throw new HttpError(422, "missing_field:query");
  if (query.length > FAST_SEARCH_MAX_QUERY_CHARS) throw new HttpError(422, "invalid_field:query");

  const depth = rawArgs.depth ?? DEFAULT_DEPTH;
  if (!Number.isInteger(depth) || depth < 0 || depth > MAX_DEPTH) throw new HttpError(422, "invalid_field:depth");

  const limit = rawArgs.limit ?? DEFAULT_LIMIT;
  if (!Number.isInteger(limit) || limit < 1 || limit > MAX_LIMIT) throw new HttpError(422, "invalid_field:limit");

  const includeExternal = rawArgs.include_external === true;
  const demoteTests = rawArgs.demote_tests !== false;

  const projectSlug = projectOf(db, rawArgs);
  const project = findProject(db, projectSlug);
  if (!project) return empty("project_not_found");

  const allStates = selectStates(db, project, rawArgs.branch);
  const states = rawArgs.repo ? allStates.filter((s) => s.repo === rawArgs.repo) : allStates;
  if (rawArgs.repo && states.length === 0) {
    const repoExists = db.query("SELECT 1 FROM submissions WHERE project_id = ? AND repo = ? LIMIT 1").get(project.id, rawArgs.repo);
    if (!repoExists) return empty("repo_not_found");
  }

  const terms = tokenizeFastQuery(query);
  const ftsExpr = safeFtsMatch(terms);
  const trigramExpr = safeTrigramMatch(terms);

  const seedItems: SeedItem[] = [];
  const neighborItems: NeighborItem[] = [];
  const edgeItems: EdgeItem[] = [];
  const touchedFiles = new Set<string>();
  const touchedSymbols = new Set<string>();
  const communityHitCounts = new Map<string, { submission_id: number; repo: string; community_id: number; matched: number }>();
  const seenSeedKeys = new Set<string>();

  for (const state of states) {
    const meta = db.query("SELECT hub_threshold FROM fs_meta WHERE submission_id = ?").get(state.submission_id) as { hub_threshold: number } | null;

    if (meta) {
      const candidateMap = new Map<string, NodeRow>();

      if (ftsExpr) {
        const rows = db.query(
          `SELECT n.submission_id, n.node_id, n.label, n.file, n.line, n.kind, n.community_id, n.degree, n.search_text
           FROM fs_node_fts f JOIN fs_node n ON n.id = f.rowid
           WHERE n.submission_id = ? AND fs_node_fts MATCH ?
           LIMIT 80`,
        ).all(state.submission_id, ftsExpr) as NodeRow[];
        for (const r of rows) candidateMap.set(r.node_id, r);
      }

      if (trigramExpr && candidateMap.size < limit * 3) {
        const rows = db.query(
          `SELECT n.submission_id, n.node_id, n.label, n.file, n.line, n.kind, n.community_id, n.degree, n.search_text
           FROM fs_node_trigram f JOIN fs_node n ON n.id = f.rowid
           WHERE n.submission_id = ? AND fs_node_trigram MATCH ?
           LIMIT 60`,
        ).all(state.submission_id, trigramExpr) as NodeRow[];
        for (const r of rows) if (!candidateMap.has(r.node_id)) candidateMap.set(r.node_id, r);
      }

      if (candidateMap.size === 0 && terms.length > 0) {
        const rows = db.query(
          `SELECT submission_id, node_id, label, file, line, kind, community_id, degree, search_text
           FROM fs_node
           WHERE submission_id = ? AND (${terms.map(() => "search_text LIKE ?").join(" OR ")})
           LIMIT 60`,
        ).all(state.submission_id, ...terms.map((t) => `%${t}%`)) as NodeRow[];
        for (const r of rows) candidateMap.set(r.node_id, r);
      }

      const scored = [...candidateMap.values()]
        .filter((n) => includeExternal || n.kind !== "external")
        .map((n) => ({ node: n, ...scoreSeedNode(n, terms, demoteTests) }))
        .filter((x) => x.score > 0)
        .sort((a, b) => b.score - a.score || b.node.degree - a.node.degree || a.node.node_id.localeCompare(b.node.node_id));

      // Keep top `limit` plus ensure per-term representation so one prolific term does not starve other query terms
      const selected: typeof scored = [];
      const pickedIds = new Set<string>();
      for (const item of scored.slice(0, limit)) {
        selected.push(item);
        pickedIds.add(item.node.node_id);
      }
      for (const term of terms) {
        if (selected.length >= limit + terms.length) break;
        const already = selected.some((s) => s.matchedTerms.includes(term));
        if (!already) {
          const extra = scored.find((s) => !pickedIds.has(s.node.node_id) && s.matchedTerms.includes(term));
          if (extra) {
            selected.push(extra);
            pickedIds.add(extra.node.node_id);
          }
        }
      }

      const nodeCache = new Map<string, NodeRow>();
      const loadNodesById = (ids: string[]) => {
        const missing = ids.filter((id) => !nodeCache.has(id));
        if (!missing.length) return;
        const rows = db.query(
          `SELECT submission_id, node_id, label, file, line, kind, community_id, degree, search_text
           FROM fs_node WHERE submission_id = ?1 AND node_id ${IN_JSON}`,
        ).all(state.submission_id, JSON.stringify(missing)) as NodeRow[];
        for (const r of rows) nodeCache.set(r.node_id, r);
      };

      for (const { node, score } of selected) {
        nodeCache.set(node.node_id, node);
        const refInfo = buildRef(state, node.file, node.line);
        seedItems.push({
          repo: state.repo,
          id: node.node_id,
          label: cutText(node.label, 160),
          kind: node.kind,
          ...(node.file ? { file: node.file, line: node.line } : {}),
          community: node.community_id,
          degree: node.degree,
          score,
          ...(refInfo ?? {}),
        });
        seenSeedKeys.add(`${state.repo}:${node.label}`);
        if (node.file) touchedFiles.add(node.file);
        touchedSymbols.add(node.label);
        const cKey = `${state.submission_id}:${node.community_id}`;
        const prevComm = communityHitCounts.get(cKey);
        communityHitCounts.set(cKey, { submission_id: state.submission_id, repo: state.repo, community_id: node.community_id, matched: (prevComm?.matched ?? 0) + 1 });
      }

      if (depth > 0 && selected.length > 0) {
        const visited = new Set<string>(selected.map((s) => s.node.node_id));
        let frontier = selected.map((s) => s.node);
        const stateNeighbors: Array<{ node: NodeRow; hop: number; via: string; relation: string; confidence: string; weight: number }> = [];
        const inducedEdges = new Map<string, EdgeRow>();

        for (let hop = 1; hop <= depth; hop++) {
          if (frontier.length === 0) break;
          // Guard against exploding through god nodes beyond hop 1
          const expandable = hop === 1 ? frontier : frontier.filter((n) => n.degree < meta.hub_threshold);
          if (expandable.length === 0) break;

          const fIds = JSON.stringify(expandable.map((n) => n.node_id));
          const edges = db.query(
            `SELECT submission_id, src, dst, relation, confidence, weight
             FROM fs_edge
             WHERE submission_id = ?1 AND (src ${IN_JSON.replace("?", "?2")} OR dst ${IN_JSON.replace("?", "?2")})`,
          ).all(state.submission_id, fIds) as EdgeRow[];

          const neighborIds = new Set<string>();
          const frontierSet = new Set(expandable.map((n) => n.node_id));
          for (const e of edges) {
            if (frontierSet.has(e.src) && !visited.has(e.dst)) neighborIds.add(e.dst);
            if (frontierSet.has(e.dst) && !visited.has(e.src)) neighborIds.add(e.src);
          }

          loadNodesById([...neighborIds]);
          const nextFrontier: NodeRow[] = [];
          const stepCandidates: typeof stateNeighbors = [];

          for (const e of edges) {
            const fromSrc = frontierSet.has(e.src) && !visited.has(e.dst);
            const fromDst = frontierSet.has(e.dst) && !visited.has(e.src);
            for (const [via, targetId] of [...(fromSrc ? [[e.src, e.dst] as const] : []), ...(fromDst ? [[e.dst, e.src] as const] : [])]) {
              const target = nodeCache.get(targetId);
              if (!target) continue;
              if (!includeExternal && target.kind === "external") continue;
              if (visited.has(targetId)) continue;
              visited.add(targetId);
              nextFrontier.push(target);
              stepCandidates.push({ node: target, hop, via, relation: e.relation, confidence: e.confidence, weight: e.weight });
              inducedEdges.set(`${e.src}\0${e.dst}\0${e.relation}`, e);
            }
          }

          stepCandidates.sort(
            (a, b) => (CONFIDENCE_RANK[a.confidence] ?? 9) - (CONFIDENCE_RANK[b.confidence] ?? 9) || b.weight - a.weight || b.node.degree - a.node.degree,
          );
          for (const item of stepCandidates.slice(0, limit * 2)) stateNeighbors.push(item);
          frontier = nextFrontier.slice(0, limit * 2);
        }

        // Also capture direct induced edges among kept nodes (seeds + kept neighbors)
        const keptSet = new Set<string>([...selected.map((s) => s.node.node_id), ...stateNeighbors.slice(0, limit * 3).map((n) => n.node.node_id)]);
        const keptJson = JSON.stringify([...keptSet]);
        if (keptSet.size > 1) {
          const between = db.query(
            `SELECT submission_id, src, dst, relation, confidence, weight
             FROM fs_edge
             WHERE submission_id = ?1 AND src ${IN_JSON.replace("?", "?2")} AND dst ${IN_JSON.replace("?", "?2")}`,
          ).all(state.submission_id, keptJson) as EdgeRow[];
          for (const e of between) inducedEdges.set(`${e.src}\0${e.dst}\0${e.relation}`, e);
        }

        for (const n of stateNeighbors.slice(0, limit * 3)) {
          const refInfo = buildRef(state, n.node.file, n.node.line);
          neighborItems.push({
            repo: state.repo,
            id: n.node.node_id,
            label: cutText(n.node.label, 160),
            kind: n.node.kind,
            ...(n.node.file ? { file: n.node.file, line: n.node.line } : {}),
            community: n.node.community_id,
            hop: n.hop,
            via: n.via,
            relation: n.relation,
            confidence: n.confidence,
            ...(refInfo ?? {}),
          });
          if (n.node.file) touchedFiles.add(n.node.file);
          touchedSymbols.add(n.node.label);
          const cKey = `${state.submission_id}:${n.node.community_id}`;
          const prevComm = communityHitCounts.get(cKey);
          communityHitCounts.set(cKey, { submission_id: state.submission_id, repo: state.repo, community_id: n.node.community_id, matched: (prevComm?.matched ?? 0) + 1 });
        }

        for (const e of [...inducedEdges.values()].slice(0, limit * 4)) {
          edgeItems.push({ repo: state.repo, src: e.src, dst: e.dst, relation: e.relation, confidence: e.confidence });
        }
      }
    } else if (ftsExpr) {
      // Fallback for repos indexed without `discovery_graph`: search `g_symbol_fts` or `symbols_fts`
      const gRows = db.query(
        `SELECT s.sym_id AS id, s.name AS label, s.file AS file, s.line AS line, s.kind AS kind
         FROM g_symbol_fts f JOIN g_symbol s ON s.id = f.rowid
         WHERE s.submission_id = ? AND g_symbol_fts MATCH ?
         LIMIT ?`,
      ).all(state.submission_id, ftsExpr, limit) as { id: string; label: string; file: string; line: number; kind: string }[];

      if (gRows.length) {
        for (const r of gRows) {
          const refInfo = buildRef(state, r.file, r.line);
          seedItems.push({
            repo: state.repo, id: r.id, label: cutText(r.label, 160), kind: r.kind, file: r.file, line: r.line,
            community: null, score: 1, ...(refInfo ?? {}),
          });
          seenSeedKeys.add(`${state.repo}:${r.label}`);
          if (r.file) touchedFiles.add(r.file);
          touchedSymbols.add(r.label);
        }
        if (depth > 0) {
          const gIds = JSON.stringify(gRows.map((r) => r.id));
          const gEdges = db.query(
            `SELECT DISTINCT e.src, e.dst, e.kind AS relation, e.confidence,
                    COALESCE(s2.name, e.dst) AS target_label, COALESCE(s2.file, '') AS target_file, COALESCE(s2.line, 1) AS target_line
             FROM g_edge e LEFT JOIN g_symbol s2 ON s2.submission_id = e.submission_id AND s2.sym_id = e.dst
             WHERE e.submission_id = ?1 AND e.src ${IN_JSON.replace("?", "?2")}
             LIMIT ?3`,
          ).all(state.submission_id, gIds, limit * 2) as {
            src: string; dst: string; relation: string; confidence: string; target_label: string; target_file: string; target_line: number;
          }[];
          const seenN = new Set(gRows.map((r) => r.id));
          for (const ge of gEdges) {
            edgeItems.push({ repo: state.repo, src: ge.src, dst: ge.dst, relation: ge.relation, confidence: ge.confidence === "high" ? "EXTRACTED" : "INFERRED" });
            if (!seenN.has(ge.dst) && ge.target_file) {
              seenN.add(ge.dst);
              const refInfo = buildRef(state, ge.target_file, ge.target_line);
              neighborItems.push({
                repo: state.repo, id: ge.dst, label: cutText(ge.target_label, 160), kind: "code",
                file: ge.target_file, line: ge.target_line, community: null, hop: 1, via: ge.src,
                relation: ge.relation, confidence: ge.confidence === "high" ? "EXTRACTED" : "INFERRED", ...(refInfo ?? {}),
              });
              touchedFiles.add(ge.target_file);
            }
          }
        }
      } else {
        const sRows = db.query(
          `SELECT s.sym_id AS id, s.name AS label, COALESCE(s.loc_file, '') AS file, COALESCE(s.loc_line, 1) AS line, s.kind AS kind
           FROM symbols_fts f JOIN symbols s ON s.id = f.rowid
           WHERE s.repo_state_key = ? AND symbols_fts MATCH ?
           LIMIT ?`,
        ).all(state.rsk, ftsExpr, limit) as { id: string; label: string; file: string; line: number; kind: string }[];
        for (const r of sRows) {
          const refInfo = buildRef(state, r.file, r.line);
          seedItems.push({
            repo: state.repo, id: r.id, label: cutText(r.label, 160), kind: r.kind,
            ...(r.file ? { file: r.file, line: r.line } : {}), community: null, score: 1, ...(refInfo ?? {}),
          });
          seenSeedKeys.add(`${state.repo}:${r.label}`);
          if (r.file) touchedFiles.add(r.file);
          touchedSymbols.add(r.label);
        }
      }
    }
  }

  seedItems.sort((a, b) => b.score - a.score || (b.degree ?? 0) - (a.degree ?? 0));
  const topSeeds = seedItems.slice(0, limit);

  // Unified enrichment across docs, knowledge, work notes, features, and commits (plus files/symbols only when seeds are empty)
  const searchQuery = terms.length ? terms.join(" ") : query;
  const searchKinds = topSeeds.length
    ? (["knowledge", "doc", "note", "feature", "commit"] as const)
    : (["knowledge", "doc", "note", "feature", "commit", "file", "symbol"] as const);
  const rawUnified = search(db, searchQuery, {
    project: projectSlug,
    branch: rawArgs.branch,
    kinds: [...searchKinds],
    limit: Math.min(10, limit),
  });
  const unifiedHits = (Array.isArray(rawUnified) ? rawUnified : [])
    .filter((h) => (!rawArgs.repo || h.source.repo === rawArgs.repo))
    .filter((h) => !(h.kind === "symbol" && seenSeedKeys.has(`${h.source.repo}:${h.title}`)))
    .slice(0, 8)
    .map((h) => withRef({ ...h, snippet: cutText(h.snippet, 180) }));

  // Related work notes linked via `note_refs` on touched files / symbols
  const noteRefs: NoteRefItem[] = [];
  const fileList = [...touchedFiles].slice(0, 20);
  const symList = [...touchedSymbols].slice(0, 20);
  if (fileList.length || symList.length) {
    const clauses: string[] = [];
    const params: (string | number)[] = [project.id];
    if (fileList.length) {
      params.push(JSON.stringify(fileList));
      clauses.push(`(r.kind = 'file' AND r.value ${IN_JSON.replace("?", `?${params.length}`)})`);
    }
    if (symList.length) {
      params.push(JSON.stringify(symList));
      clauses.push(`(r.kind = 'symbol' AND r.value ${IN_JSON.replace("?", `?${params.length}`)})`);
    }
    const repoClause = rawArgs.repo ? `AND s.repo = ?${params.push(rawArgs.repo)}` : "";
    const noteRows = db.query(
      `SELECT DISTINCT s.id AS submission_id, r.value AS matched, s.repo, s.branch, s."commit" AS "commit",
              COALESCE(w.session_id, 'note') AS session_id, COALESCE(w.sections_json, '{}') AS sections_json
       FROM note_refs r
       JOIN submissions s ON s.id = r.submission_id
       LEFT JOIN work_notes w ON w.submission_id = s.id
       WHERE s.project_id = ?1 ${repoClause} AND (${clauses.join(" OR ")})
       ORDER BY s.created_at DESC, s.id DESC
       LIMIT 6`,
    ).all(...params) as {
      submission_id: number; matched: string; repo: string; branch: string; commit: string; session_id: string; sections_json: string;
    }[];

    const seenSubNotes = new Set<number>();
    for (const nr of noteRows) {
      if (seenSubNotes.has(nr.submission_id)) continue;
      seenSubNotes.add(nr.submission_id);
      let summary = "";
      try {
        const secs = JSON.parse(nr.sections_json) as Record<string, string>;
        summary = [secs.doing, secs.done, secs.decisions, secs.next].filter(Boolean).join(" · ");
      } catch {
        summary = "";
      }
      const src = { submission_id: nr.submission_id, repo: nr.repo, branch: nr.branch, commit: nr.commit, file: "note.md", line: 1, kind: "note" as const };
      noteRefs.push({
        repo: nr.repo,
        matched: nr.matched,
        session_id: nr.session_id,
        summary: cutText(summary || nr.session_id, 180),
        ref: encodeRef(src),
        at: atOf(src),
      });
    }
  }

  if (!topSeeds.length && !neighborItems.length && !unifiedHits.length && !noteRefs.length) {
    return empty("no_match");
  }

  // Load matched community summaries
  const communities: Array<{ repo: string; id: number; label: string; cohesion: number; node_count: number; matched: number }> = [];
  const commEntries = [...communityHitCounts.values()].sort((a, b) => b.matched - a.matched).slice(0, 6);
  for (const c of commEntries) {
    const row = db.query(
      "SELECT submission_id, community_id, label, cohesion, node_count FROM fs_community WHERE submission_id = ? AND community_id = ?",
    ).get(c.submission_id, c.community_id) as CommunityRow | null;
    if (row) {
      communities.push({
        repo: c.repo,
        id: row.community_id,
        label: cutText(row.label, 80),
        cohesion: row.cohesion,
        node_count: row.node_count,
        matched: c.matched,
      });
    }
  }

  const repos = states.map((s) => ({
    repo: s.repo,
    branch: s.branch,
    commit: s.commit,
    staleness: stalenessFor(db, projectSlug, { repo: s.repo, branch: s.branch, head: rawArgs.head }),
  }));

  const cursorArgs = Object.fromEntries(
    Object.entries({
      query,
      project: projectSlug,
      repo: rawArgs.repo,
      branch: rawArgs.branch,
      head: rawArgs.head,
      depth,
      limit,
      include_external: rawArgs.include_external,
      demote_tests: rawArgs.demote_tests,
    }).filter(([, v]) => v !== undefined),
  );

  return pageObject(
    { query, depth, repos, communities },
    { seeds: topSeeds, hits: unifiedHits, note_refs: noteRefs, neighbors: neighborItems, edges: edgeItems },
    { tool: "fast_search", args: cursorArgs },
    start,
    FAST_SEARCH_BYTES,
  );
}
