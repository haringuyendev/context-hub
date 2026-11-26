/**
 * The `hub` entry tool: one call with a `mode` that wraps the queries behind the 13 older tools, so an agent
 * needs to know one tool. Each mode answers within its own byte cap (MODE_BYTES) and every code answer carries
 * `staleness` against the caller's `head`.
 */
import type { Database } from "bun:sqlite";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { featureNames } from "./feature-search.ts";
import { buildHandoff, latestHandoff, renderHandoff } from "./handoff.ts";
import { empty, findProject, selectStates } from "./queries/common.ts";
import { featureView } from "./queries/feature-overview.ts";
import { overviewParts, symbolOverview } from "./queries/symbol-overview.ts";
import { findFlows, type FlowAnswer } from "./queries/flows.ts";
import { impactReply } from "./queries/impact-reply.ts";
import { staleness as stalenessOf, type GraphImpact } from "./queries/graph-impact.ts";
import { fileHistory, getSourceLines, getSymbol, isEmpty, listFeatures, search, timeline } from "./queries.ts";
import { decodeRef, withRef } from "./ref.ts";
import { cutText, decodeCursor, pageObject } from "./reply.ts";
import { canReadSessions, purgeIfDue } from "./sessions.ts";
import { ftsTerms } from "./text.ts";

/** When to call it, in the user's words; every mode only reads (notes go to hub_note). */
export const HUB_DESCRIPTION =
  "Dành cho lập kế hoạch, phân tích tác động và triển khai chi tiết (tra cứu diện rộng dùng `fast_search`). "
  + "Câu về một tính năng → mode feature; \"sửa X ảnh hưởng gì / X dùng ở đâu\" → mode overview; gọi một lần trước khi tự nối nhiều mode hay grep. Bảng của tính năng là \"có thể\". "
  + "Gọi trước lần sửa đầu tiên, trước khi lập kế hoạch, trước khi nói X không tồn tại, trước khi gỡ lại một lỗi cũ. Không gọi cho câu hỏi lập trình chung. "
  + "mode: find (q), symbol (q), impact (q, head), changes (q), recall (q hoặc id phiên), get (ref), feature (q), overview (q). Chỉ đọc; ghi chú dùng hub_note. Có more thì gọi lại đúng more.";

export type HubMode = "find" | "symbol" | "impact" | "changes" | "recall" | "get" | "feature" | "overview";
export const HUB_MODES: readonly HubMode[] = ["find", "symbol", "impact", "changes", "recall", "get", "feature", "overview"];
export const MODE_BYTES: Record<HubMode, number> = {
  find: 4096, symbol: 4096, impact: 4096, changes: 4096, recall: 8192, get: 8192, feature: 4096, overview: 4096,
};
/** Other names an agent may use for a mode. */
export const MODE_ALIASES: Record<string, HubMode> = { search: "find", read: "get", history: "changes" };

export type HubArgs = {
  mode?: string; q?: string; ref?: string; head?: string; project?: string; repo?: string; branch?: string; cursor?: string;
};

/** The longest `q` a find or symbol call accepts: it is echoed in `more.args`, which must not push a page over its cap. */
const MAX_Q_CHARS = 500;
/** Room kept in a page for the `staleness` key added to a `get` reply. */
const STALENESS_ROOM = 32;

export function modeOf(raw: unknown): HubMode {
  if (raw === undefined || raw === "") throw new HttpError(422, "missing_field:mode");
  const mode = MODE_ALIASES[String(raw)] ?? String(raw);
  if (!(HUB_MODES as readonly string[]).includes(mode)) throw new HttpError(422, "invalid_field:mode");
  return mode as HubMode;
}

function need(args: HubArgs, name: "q" | "ref"): string {
  const v = args[name];
  if (v === undefined || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v as string;
}

/** The project a call is about: as named, else the one that holds `repo`, else the hub's only project. */
function projectOf(db: Database, args: HubArgs): string {
  if (args.project) return args.project;
  const rows = (args.repo
    ? db.query("SELECT DISTINCT p.slug FROM projects p JOIN submissions s ON s.project_id = p.id WHERE s.repo = ? ORDER BY p.slug").all(args.repo)
    : db.query("SELECT slug FROM projects ORDER BY slug").all()) as { slug: string }[];
  if (rows.length !== 1) throw new HttpError(422, "missing_field:project");
  return rows[0]!.slug;
}

const dropUndefined = (o: Record<string, unknown>): Record<string, unknown> => Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined));

/** How current the index behind a code answer is against `head`; "unknown" without a head, without an index, or when repos disagree. */
export function stalenessFor(db: Database, project: string, scope: { repo?: string; branch?: string; head?: string }): GraphImpact["staleness"] {
  if (!scope.head) return "unknown";
  const p = findProject(db, project);
  if (!p) return "unknown";
  const states = selectStates(db, p, scope.branch).filter((s) => scope.repo === undefined || s.repo === scope.repo);
  const values = [...new Set(states.map((s) => stalenessOf(db, p.id, s, scope.head)))];
  return values.length === 1 ? values[0]! : "unknown";
}

/** Marks an empty answer with `staleness` too, so every code answer from `hub` has it. */
function marked(reply: unknown, staleness: GraphImpact["staleness"]): unknown {
  return reply && typeof reply === "object" && !Array.isArray(reply) && !("staleness" in reply) ? { ...reply, staleness } : reply;
}

function checkQ(q: string): void {
  if (q.length > MAX_Q_CHARS) throw new HttpError(422, "invalid_field:q");
}

export function hubTool(db: Database, dataDir: string, user: AuthUser, args: HubArgs): unknown {
  const mode = modeOf(args.mode);
  const cap = MODE_BYTES[mode];
  const key = `hub:${mode}`;
  const start = mode === "get" ? 0 : decodeCursor(key, args.cursor);
  /** The call `more` points at: this tool, this mode, the arguments that make the answer. */
  const callOf = (extra: Record<string, unknown>) => ({
    tool: "hub", key, args: dropUndefined({ mode, ...extra, head: args.head }) as Record<string, unknown>,
  });

  if (mode === "recall") return recall(db, user, args, start, callOf, cap);

  if (mode === "get") {
    const ref = need(args, "ref");
    const src = decodeRef(ref);
    const from = args.cursor === undefined ? 1 : Math.max(1, decodeCursor(key, args.cursor));
    const row = db.query("SELECT s.repo, s.branch, p.slug FROM submissions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?").get(src.submission_id) as
      { repo: string; branch: string; slug: string } | null;
    const staleness = row ? stalenessFor(db, row.slug, { repo: row.repo, branch: row.branch, head: args.head }) : "unknown";
    const reply = getSourceLines(db, dataDir, src, from, callOf({ ref }), cap - STALENESS_ROOM);
    return marked(reply, staleness);
  }

  const project = projectOf(db, args);
  const staleness = stalenessFor(db, project, { repo: args.repo, branch: args.branch, head: args.head });
  const scope = dropUndefined({ project, repo: args.repo, branch: args.branch });

  if (mode === "find") {
    const q = need(args, "q");
    checkQ(q);
    const flowCall = callOf({ q, ...scope });
    // A repo file path answers what hub_file answers (notes, knowledge incl. "tránh:", commits), so "find before you edit" works.
    const file = looksLikePath(q) ? fileFor(db, project, args.repo, q) : null;
    if (file) {
      const { notes, knowledge, commits, features, symbols, path } = file.view;
      return pageObject({ staleness, file: { repo: file.repo, path } }, { notes, ...(knowledge ? { knowledge } : {}), commits, features, symbols }, flowCall, start, cap);
    }
    const flowsAnswer = findFlows(db, project, q, { repo: args.repo, branch: args.branch, call: flowCall, maxBytes: Number.MAX_SAFE_INTEGER });
    const f: Partial<FlowAnswer> = isEmpty(flowsAnswer) ? {} : (flowsAnswer as FlowAnswer);
    const projectId = findProject(db, project)?.id;
    const listed = listFeatures(db, project, { query: q, branch: args.branch });
    const features = isEmpty(listed) || projectId === undefined ? [] : listed.map(({ code, module, name, counts }) => {
      const names = [...new Set(featureNames(db, projectId, code).map((n) => n.title))];
      return { code, module, name, ...(names.length ? { names } : {}), counts };
    });
    const found = search(db, q, { project, branch: args.branch, limit: 10 });
    const hits = isEmpty(found) ? [] : found.filter((h) => h.kind !== "feature").map(({ source, status, ...hit }) => ({ ...withRef({ ...hit, source }), ...(status ? { status } : {}) }));
    if (!(f.flows?.length || f.symbols?.length || features.length || hits.length)) return { ...empty("no_match"), staleness };
    const base = { staleness, ...(f.graph ? { graph: f.graph } : {}), ...(f.without_graph ? { without_graph: f.without_graph } : {}) };
    // One run, one part after another in turn, so a page holds a flow, a feature and a hit before any part gets a second item.
    const items = interleave<{ type: string }>([
      (f.flows ?? []).map((x) => ({ type: "flow" as const, ...x })), features.map((x) => ({ type: "feature" as const, ...x })),
      hits.map((x) => ({ type: "hit" as const, ...x })), (f.symbols ?? []).map((x) => ({ type: "symbol" as const, ...x })),
    ]);
    return pageObject(base, { items }, flowCall, start, cap);
  }

  if (mode === "feature") {
    const q = need(args, "q");
    checkQ(q);
    const view = featureView(db, project, q, args.branch, args.repo);
    if (isEmpty(view)) return { ...view, staleness };
    const call = callOf({ q, ...scope });
    if ("reason" in view) return pageObject({ staleness, reason: view.reason }, { candidates: view.candidates }, call, start, cap);
    const { feature, graph, endpoints, callees, flows, tables, files, callees_skipped, epistemic } = view;
    return pageObject({ staleness, feature, ...(graph ? { graph } : {}), ...(callees_skipped ? { callees_skipped, epistemic } : {}) }, { endpoints, callees, flows, tables, files }, call, start, cap);
  }

  if (mode === "overview") {
    const q = need(args, "q");
    checkQ(q);
    const view = symbolOverview(db, project, q, { repo: args.repo, branch: args.branch, head: args.head });
    if (isEmpty(view)) return { ...view, staleness };
    const call = callOf({ q, ...scope });
    if ("candidates" in view) return pageObject({ staleness, reason: view.reason }, { candidates: view.candidates }, call, start, cap);
    const { base, lists } = overviewParts(view);
    return pageObject({ staleness, ...base }, lists, call, start, cap);
  }

  if (mode === "symbol") {
    const q = need(args, "q");
    checkQ(q);
    const answer = getSymbol(db, project, q, args.branch);
    if (isEmpty(answer)) return marked(answer, staleness);
    const call = callOf({ q, ...scope });
    if ("reason" in answer) return pageObject({ staleness, reason: answer.reason }, { candidates: answer.candidates.map(withRef) }, call, start, cap);
    const { symbol, callers, callees, notes, feature } = answer;
    return pageObject(
      { staleness, symbol: withRef(symbol), ...(feature ? { feature } : {}) },
      { callers: callers.map(withRef), callees: callees.map(withRef), notes: notes.map(withRef) },
      call, start, cap,
    );
  }

  if (mode === "impact") {
    const q = need(args, "q");
    checkQ(q);
    const reply = impactReply(db, project, q, { branch: args.branch, head: args.head }, callOf({ q, ...scope }), start, cap);
    return marked(reply, staleness);
  }

  // changes: the submissions and commits of the project, newest first; q narrows to a feature code.
  const result = timeline(db, project, { feature: args.q || undefined });
  if (isEmpty(result)) return marked(result, staleness);
  const inRepo = <T extends { repo: string }>(xs: T[]): T[] => (args.repo === undefined ? xs : xs.filter((x) => x.repo === args.repo));
  return pageObject(
    { staleness }, { submissions: inRepo(result.submissions), commits: inRepo(result.commits) },
    callOf({ q: args.q || undefined, ...scope }), start, cap,
  );
}

const SOURCE_EXT = /\.(cs|ts|tsx|js|jsx|mjs|cjs|json|sql|md|cshtml|razor|csproj|sln|xml|yml|yaml|config|py|go|java|vue|html|css|scss)$/i;
/** A `q` that reads as a repo file path: one word with a slash, or ending in a known source extension. */
function looksLikePath(q: string): boolean {
  const t = q.trim();
  return t !== "" && !/\s/.test(t) && (t.includes("/") || SOURCE_EXT.test(t));
}

/** The hub_file view of `path` in the named repo, else in the first repo of the project that knows it; null when none does. */
function fileFor(db: Database, project: string, repo: string | undefined, path: string) {
  const clean = path.trim().replace(/^\.\//, "");
  const repos = repo !== undefined ? [repo]
    : (db.query("SELECT DISTINCT s.repo FROM submissions s JOIN projects p ON p.id = s.project_id WHERE p.slug = ? AND s.repo IS NOT NULL AND s.repo != '' ORDER BY s.repo").all(project) as { repo: string }[]).map((r) => r.repo);
  for (const r of repos) {
    const view = fileHistory(db, project, r, clean);
    if (!isEmpty(view)) return { repo: r, view };
  }
  return null;
}

/** The items of several lists taken in turn: first of each, second of each, and so on. */
function interleave<T>(lists: T[][]): T[] {
  const out: T[] = [];
  for (let i = 0; lists.some((l) => i < l.length); i++) for (const l of lists) if (i < l.length) out.push(l[i]!);
  return out;
}

const DIGITS = /^\d+$/;

function recall(
  db: Database, user: AuthUser, args: HubArgs, start: number,
  callOf: (extra: Record<string, unknown>) => { tool: string; key: string; args: Record<string, unknown> }, cap: number,
): unknown {
  requireRole(user, "dev", "admin");
  if (!canReadSessions(user)) throw new HttpError(403, `role ${user.role} không được phép`);
  purgeIfDue(db);
  // The packet shares the reply with a page of records or hits, so it gets all but a fixed room for them.
  const packetBytes = cap - 2048;
  const q = (args.q ?? "").trim();

  if (DIGITS.test(q)) {
    const id = Number(q);
    const s = db.query("SELECT s.id, s.agent, s.repo, s.branch, s.head, s.started_at, s.last_at, p.slug FROM session s JOIN projects p ON p.id = s.project_id WHERE s.id = ?")
      .get(id) as { id: number; agent: string; repo: string; branch: string; head: string; started_at: string; last_at: string; slug: string } | null;
    if (!s || (args.project !== undefined && args.project !== s.slug)) return empty("session_not_found");
    const handoff = buildHandoff(db, id, args.head);
    const records = db
      .query("SELECT seq, kind, label, text, file, line, end_line, exit_code, at FROM session_record WHERE session_id = ? ORDER BY id")
      .all(id) as { text: string | null }[];
    const cut = records.map((r) => ({ ...r, text: r.text === null ? r.text : cutText(r.text, 300) }));
    return pageObject(
      {
        session: { id: s.id, agent: s.agent, repo: s.repo, branch: s.branch, started_at: s.started_at, last_at: s.last_at },
        ...(handoff ? { handoff: renderHandoff(handoff, packetBytes) } : {}),
      },
      { records: cut }, callOf({ q }), start, cap,
    );
  }

  const project = projectOf(db, args);
  const branch = args.branch ?? findProject(db, project)?.default_branch;
  const handoff = args.repo && branch ? latestHandoff(db, user, { project, repo: args.repo, branch, head: args.head }) : null;
  const match = q ? ftsTerms(q) : null;
  const hits = match
    ? (db.query(
      `SELECT r.session_id, r.seq, r.kind, r.label, r.text, r.at FROM session_record_fts f
         JOIN session_record r ON r.id = f.rowid JOIN session s ON s.id = r.session_id JOIN projects p ON p.id = s.project_id
       WHERE session_record_fts MATCH ?1 AND p.slug = ?2 AND (?3 IS NULL OR s.repo = ?3)
       ORDER BY bm25(session_record_fts), r.id DESC LIMIT 20`,
    ).all(match, project, args.repo ?? null) as { text: string | null }[]).map((h) => ({ ...h, text: h.text === null ? h.text : cutText(h.text, 300) }))
    : [];
  if (!handoff && !hits.length) return empty("no_session");
  return pageObject(
    handoff ? { handoff: renderHandoff(handoff, packetBytes) } : {}, { hits },
    callOf(dropUndefined({ q: q || undefined, project, repo: args.repo, branch: args.branch })), start, cap,
  );
}
