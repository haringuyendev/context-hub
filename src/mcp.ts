/**
 * The hub's MCP server: one per authenticated request (see server.ts). Read tools map 1:1 onto
 * the queries in queries.ts; write tools onto ingest.ts. Every call writes one `tool_log` row.
 */
import type { Database } from "bun:sqlite";
import { impactReply } from "./queries/impact-reply.ts";
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { HttpError, requireRole, type AuthUser, type Role } from "./auth.ts";
import { acceptCandidate } from "./candidates.ts";
import { putKnowledge, type KnowledgeInput, type KnowledgeKind, type KnowledgeRefs } from "./knowledge.ts";
import { ingestCodeIndex, ingestDocument, ingestSessionNote } from "./ingest.ts";
import { ingestStandaloneDiscovery } from "./ingest-fast-search.ts";
import { featureNames } from "./feature-search.ts";
import { ingestWorkNote } from "./notes.ts";
import {
  featureSection, featureSummary, fileHistory, getSourceLines, getSymbol, impact, isEmpty, isFeatureSection, listFeatures, listProjects, logTool, repoState, search, timeline,
} from "./queries.ts";
import { FAST_SEARCH_DESCRIPTION, fastSearch } from "./queries/fast-search.ts";
import { empty, findProject, type Source } from "./queries/common.ts";
import { hubTool, HUB_DESCRIPTION, modeOf } from "./hub-tool.ts";
import { cutText, decodeCursor, pageItems, pageObject } from "./reply.ts";
import { cappedQuery } from "./queries/code.ts";
import { recordUsage, sourceBytesOf } from "./usage.ts";
import { atOf, decodeRef, encodeRef, withRef } from "./ref.ts";

export const INSTRUCTIONS = [
  "Với câu hỏi về code hay việc cũ của repo đã ghi danh, gọi `hub` trước khi tự tìm. Khám phá diện rộng/cộng đồng/đa nguồn: `fast_search`; chi tiết tính năng/tác động: mode feature, mode overview; gọi một lần, đừng tự nối mode hay grep.",
  "Dẫn nguồn (repo, file, dòng, commit) từ kết quả hub; có more thì gọi lại đúng cursor; hub_get mở ref; branch bỏ trống là nhánh mặc định.",
  "Rỗng thì nói \"hub chưa có thông tin này\", không đoán.",
  "Nêu index lấy từ commit nào, ngày nào (xem hub_state).",
  "Gọi hub_features trước khi đoán mã tính năng.",
  "BA hoặc PO: kết thúc bằng mục \"Gợi ý task cho dev\".",
  "resolution: by-name nghĩa là \"có thể\", không phải \"chắc chắn\".",
  "Trả lời tiếng Việt; BA/PO dùng ngôn ngữ nghiệp vụ, tên file và hàm chỉ ghi ở phần nguồn; dev được nêu trực tiếp.",
  "Vào repo: hub_state (ghi chú làm dở, tri thức đang hiệu lực).",
  "Trước khi sửa file: `hub` mode find với đường dẫn file (hoặc hub_file).",
  "Cuối phiên có thay đổi: hub_note; quyết định lâu dài: hub_submit kind \"knowledge\".",
].join("\n");

/** The shared instructions plus the caller's role, so the BA/PO-only rules can be applied. */
export function instructionsFor(role: Role): string {
  return INSTRUCTIONS + "\nNgười đang hỏi có vai: " + role + ".";
}

/** Appended to every read tool's description. */
const EMPTY_HINT = " Rỗng: \"hub chưa có thông tin này\".";

export const DOCUMENT_MAX_BYTES = 10 * 1024 * 1024;
/** Payload arguments logged as their size only, for every tool: free text (queries included) and files, never the content. */
export const PAYLOAD_ARGS = ["content", "index_gz_base64", "text", "summary", "note", "q", "query", "error_line", "message", "discovery_graph_json"];
/** Object arguments logged as their size only (the knowledge item of `hub_submit`, the sections of `hub_note`). */
export const PAYLOAD_OBJECT_ARGS = ["knowledge", "sections"];

/** The longest `query` hub_search accepts (hub_features cuts it instead): it is echoed in `more.args`, which must not push a page over the cap. */
const MAX_QUERY_CHARS = 500;
/** A query for `more.args`: as sent if short, else the part of it the keyword search reads (hub_features accepts any length). */
function echoQuery(query: string | undefined): string | undefined {
  return query !== undefined && query.length > MAX_QUERY_CHARS ? cutText(cappedQuery(query), MAX_QUERY_CHARS) : query;
}
function checkQuery(query: string | undefined): void {
  if (query !== undefined && query.length > MAX_QUERY_CHARS) throw new HttpError(422, "invalid_field:query");
}

type ToolOutput = { content: { type: "text"; text: string }[]; isError?: boolean };

const json = (value: unknown, isError = false): ToolOutput => ({
  content: [{ type: "text", text: JSON.stringify(value) }],
  ...(isError ? { isError: true } : {}),
});

/** An error as the `{ error, reason }` body the HTTP routes also answer with. */
export function errorBody(e: unknown): { error: number; reason: string } {
  if (e instanceof HttpError) return { error: e.status, reason: e.message };
  console.error(e);
  return { error: 500, reason: "internal" };
}

/** The source size to record: the pre-paging size on a first page, 0 on a later page, else what was served. */
function sourceFor(served: number, noted: number | undefined): number {
  return noted === undefined ? served : noted === 0 ? 0 : Math.max(served, noted);
}

export function resultCount(result: unknown): number {
  if (Array.isArray(result)) return result.length;
  if (isEmpty(result)) return 0;
  const items = (result as { items?: unknown } | null)?.items;
  if (Array.isArray(items)) return items.length;
  return 1;
}

export function loggedArgs(args: Record<string, unknown>): Record<string, unknown> {
  const out = { ...args };
  // Free text, whether sent as a string or as an object/array, is logged as its size only; structural fields (mode, project, repo, ref, cursor...) stay.
  for (const key of new Set([...PAYLOAD_ARGS, ...PAYLOAD_OBJECT_ARGS])) {
    const v = out[key];
    if (typeof v === "string") out[key] = { bytes: Buffer.byteLength(v) };
    else if (v !== null && typeof v === "object") out[key] = { bytes: Buffer.byteLength(JSON.stringify(v)) };
  }
  return out;
}

/** Arguments of `hub_submit_document`; kept next to the tool and checked against its schema by tests/data-format.test.ts. */
export const DOCUMENT_FIELD_NAMES = ["project", "filename", "content", "encoding", "note"] as const;
/** What `hub_submit` with `kind: "session-note"` needs; every one is required. */
export const SESSION_NOTE_FIELD_NAMES = ["project", "repo", "branch", "commit", "text"] as const;

function requireField<T>(args: Record<string, unknown>, name: string): T {
  const v = args[name];
  if (v === undefined || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v as T;
}

const branch = z.string().optional();
const project = z.string();
const cursor = z.string().optional();
const sourceSchema = z.object({
  submission_id: z.number().int(),
  repo: z.string().optional(),
  branch: z.string().optional(),
  file: z.string(),
  line: z.number().int().optional(),
  end_line: z.number().int().optional(),
  commit: z.string().optional(),
  kind: z.enum(["code", "doc", "note", "commit", "knowledge"]),
});

/** The arguments of `hub_note`. */
const noteShape = {
      project,
      repo: z.string(),
      branch: z.string(),
      commit: z.string(),
      dirty: z.boolean().optional(),
      session_id: z.string().optional(),
      agent: z.string().optional(),
      refs: z.object({
        files: z.array(z.string()).default([]), symbols: z.array(z.string()).default([]),
        features: z.array(z.string()).default([]), tickets: z.array(z.string()).default([]),
      }),
      sections: z.object({
        doing: z.string(), done: z.string(), decisions: z.string(), abandoned: z.string(), pointers: z.string(), next: z.string(),
      }),
};

export function createMcpServer(db: Database, dataDir: string, user: AuthUser): McpServer {
  const server = new McpServer({ name: "context-hub", version: "0.2.0" }, { instructions: instructionsFor(user.role) });

  /** Registers a tool whose handler result is returned as JSON; errors become `isError` results. */
  function tool<S extends z.ZodRawShape>(
    name: string, description: string, inputSchema: S,
    run: (args: z.objectOutputType<S, z.ZodTypeAny>) => unknown,
    readOnly = false,
    /** Whether a reply is measured in `usage`, and under which mode; null = not measured (writes). Read tools default to measured. */
    usageOf: (args: z.objectOutputType<S, z.ZodTypeAny>) => { mode?: string } | null = () => (readOnly ? {} : null),
  ): void {
    const handler = async (args: z.objectOutputType<S, z.ZodTypeAny>): Promise<ToolOutput> => {
      const logged = loggedArgs(args as Record<string, unknown>);
      try {
        const result = await run(args);
        logTool(db, user.id, name, logged, resultCount(result));
        const out = json(result);
        try {
          const measured = usageOf(args);
          if (measured) {
            const served = Buffer.byteLength(out.content[0]!.text);
            recordUsage(db, { user: user.id, tool: name, mode: measured.mode, served, source: sourceFor(served, sourceBytesOf(result)) });
          }
        } catch {
          // measuring never fails a reply
        }
        return out;
      } catch (e) {
        const body = errorBody(e);
        try {
          logTool(db, user.id, name, logged, 0);
        } catch (logError) {
          console.error(logError);
        }
        return json(body, true);
      }
    };
    // An agent with nobody at the keyboard refuses a tool that needs approval and lets a read-only one through.
    const annotations = { readOnlyHint: readOnly, destructiveHint: false, openWorldHint: false };
    server.registerTool(name, { description, inputSchema, annotations }, handler as never);
  }

  /** A read tool: its description also says how to answer an empty result. */
  const readTool = <S extends z.ZodRawShape>(
    name: string, description: string, inputSchema: S,
    run: (args: z.objectOutputType<S, z.ZodTypeAny>) => unknown,
    usageOf?: (args: z.objectOutputType<S, z.ZodTypeAny>) => { mode?: string } | null,
  ): void => tool(name, description + EMPTY_HINT, inputSchema, run, true, usageOf);

  readTool(
    "fast_search",
    FAST_SEARCH_DESCRIPTION,
    {
      query: z.string().describe("Từ khóa, khái niệm hoặc triệu chứng cần tra cứu diện rộng (≤500 ký tự)"),
      project: z.string().optional(),
      repo: z.string().optional(),
      branch: z.string().optional(),
      head: z.string().optional().describe("HEAD git hiện tại ở máy người gọi để tính staleness"),
      depth: z.number().int().min(0).max(2).optional().describe("Số bước mở rộng trên đồ thị (0..2, mặc định 1)"),
      limit: z.number().int().min(1).max(30).optional().describe("Số seed tối đa mỗi lượt (mặc định 12)"),
      include_external: z.boolean().optional().describe("Có gồm node phụ thuộc ngoài hay không (mặc định false)"),
      demote_tests: z.boolean().optional().describe("Hạ bậc file test trong kết quả seed (mặc định true)"),
      cursor: z.string().optional().describe("Lấy từ `more.args.cursor` ở trang trước"),
    },
    (args) => fastSearch(db, args),
    () => ({ mode: "fast_search" }),
  );

  readTool(
    "hub_projects",
    "Project: slug, tên, nhánh mặc định, repo. Gọi đầu tiên. Có repo thì trả các nhánh; commit và ngày index ở hub_state.",
    {
      repo: z.string().optional(),
      cursor: z.string().optional(),
    },
    ({ repo, cursor }) => {
      const start = decodeCursor("hub_projects", cursor);
      const projects = listProjects(db);
      if (repo === undefined) {
        const defaults = new Map((db.query("SELECT slug, default_branch FROM projects").all() as { slug: string; default_branch: string }[])
          .map((r) => [r.slug, r.default_branch]));
        const rows = projects.map((p) => ({
          slug: p.slug, name: p.name, default_branch: defaults.get(p.slug) ?? "main", repos: [...new Set(p.repos.map((r) => r.repo))],
        }));
        return pageItems(rows, { tool: "hub_projects", args: {} }, start);
      }
      const branches = projects.flatMap((p) => p.repos).filter((r) => r.repo === repo).map((r) => ({
        repo: r.repo, branch: r.branch, commit: r.commit, submitted_at: r.submitted_at, divergent: r.divergent, warnings: r.warnings,
      }));
      if (branches.length === 0) return empty("repo_not_found");
      return pageItems(branches, { tool: "hub_projects", args: { repo } }, start);
    },
  );

  readTool(
    "hub_features",
    "Tính năng (mã, module, tên) kèm số endpoint, handler, entity, tài liệu. Gọi trước khi đoán mã.",
    {
      project,
      module: z.string().optional(),
      query: z.string().optional(),
      branch,
      cursor: z.string().optional(),
    },
    ({ project: p, module, query, branch: b, cursor }) => {
      const start = decodeCursor("hub_features", cursor);
      const list = listFeatures(db, p, { module, query, branch: b });
      if (isEmpty(list)) return list;
      const projectId = (db.query("SELECT id FROM projects WHERE slug = ?").get(p) as { id: number }).id;
      const items = list.map(({ code, module: m, name, counts }) => {
        const names = [...new Set(featureNames(db, projectId, code).map((n) => n.title))];
        return { code, module: m, name, ...(names.length ? { names } : {}), counts };
      });
      return pageItems(items, { tool: "hub_features", args: { project: p, module, query: echoQuery(query), branch: b } }, start);
    },
  );

  readTool(
    "hub_search",
    "Tìm toàn văn tài liệu, tính năng, symbol, commit, ghi chú, tri thức; mỗi kết quả có ref (đọc bằng hub_get), at.",
    {
      query: z.string(),
      project: z.string().optional().describe("trống = mọi project"),
      kinds: z.array(z.enum(["doc", "feature", "symbol", "commit", "note", "file", "knowledge"])).optional().describe("thu hẹp loại kết quả; knowledge có status, kể cả đã nghỉ"),
      limit: z.number().int().positive().optional().describe("tối đa 20"),
      branch,
      cursor: z.string().optional(),
    },
    ({ query, project: p, kinds, limit, branch: b, cursor }) => {
      const start = decodeCursor("hub_search", cursor);
      checkQuery(query);
      const hits = search(db, query, { project: p, kinds, limit, branch: b });
      if (isEmpty(hits)) return hits;
      const items = hits.map(({ source, status, ...hit }) => ({ ...hit, ref: encodeRef(source), at: atOf(source), ...(status ? { status } : {}) }));
      return pageItems(items, { tool: "hub_search", args: { query, project: p, kinds, limit, branch: b } }, start);
    },
  );

  readTool(
    "hub_feature",
    "Tóm tắt một tính năng; gọi lại với section để xem chi tiết, mỗi dòng có ref, at.",
    {
      project,
      code: z.string(),
      branch: z.string().optional().describe("nhánh đã đọc; other_branches trong kết quả là nhánh khác"),
      section: z.string().optional().describe("endpoints, handlers, services, entities, migrations, tests, reports, docs, commits; trống = tóm tắt"),
      cursor: z.string().optional(),
    },
    ({ project: p, code, branch: b, section, cursor }) => {
      const start = decodeCursor("hub_feature", cursor);
      if (section !== undefined && !isFeatureSection(section)) throw new HttpError(422, "invalid_field:section");
      const call = { tool: "hub_feature", args: { project: p, code, branch: b, ...(section ? { section } : {}) } };
      if (section === undefined) {
        const summary = featureSummary(db, p, code, b);
        if (isEmpty(summary)) return summary;
        const { endpoints, ...rest } = summary;
        return pageObject(rest, { endpoints }, call, start);
      }
      const rows = featureSection(db, p, code, section, b);
      if (isEmpty(rows)) return rows;
      return pageItems(rows, call, start);
    },
  );

  readTool(
    "hub_symbol",
    "Một class/hàm: vị trí, callers, callees, notes; reason \"ambiguous\" thì gọi lại bằng tên từ candidates.",
    {
      project,
      name: z.string().describe("Container.Name, hoặc tên đầy đủ (qualified) từ candidates"),
      branch,
      cursor: z.string().optional(),
    },
    ({ project: p, name, branch: b, cursor }) => {
      const start = decodeCursor("hub_symbol", cursor);
      const answer = getSymbol(db, p, name, b);
      if (isEmpty(answer)) return answer;
      const call = { tool: "hub_symbol", args: { project: p, name, branch: b } };
      if ("reason" in answer) {
        return pageObject({ reason: answer.reason }, { candidates: answer.candidates.map(withRef) }, call, start);
      }
      const { symbol, callers, callees, notes, feature } = answer;
      return pageObject(
        { symbol: withRef(symbol), ...(feature ? { feature } : {}) },
        { callers: callers.map(withRef), callees: callees.map(withRef), notes: notes.map(withRef) },
        call, start,
      );
    },
  );

  readTool(
    "hub_impact",
    "Ảnh hưởng khi sửa class/hàm; resolution: by-name nghĩa là \"có thể\".",
    {
      project,
      target: z.string().describe("Container.Name"),
      branch,
      depth: z.number().int().min(0).max(10).optional().describe("mặc định 3"),
      head: z.string().optional().describe("commit đang làm"),
      cursor: z.string().optional(),
    },
    ({ project: p, target, branch: b, depth, head, cursor }) => {
      const start = decodeCursor("hub_impact", cursor);
      return impactReply(db, p, target, { branch: b, depth, head }, { tool: "hub_impact", args: { project: p, target, branch: b, depth, head } }, start);
    },
  );

  readTool(
    "hub_timeline",
    "Lịch sử: các lần nộp và commit, mới nhất trước.",
    {
      project,
      author: z.string().optional(),
      feature: z.string().optional(),
      since: z.string().optional().describe("vd 2026-10-01"),
      cursor,
    },
    ({ project: p, author, feature, since, cursor: c }) => {
      const start = decodeCursor("hub_timeline", c);
      const result = timeline(db, p, { author, feature, since });
      if (isEmpty(result)) return result;
      return pageObject({}, { submissions: result.submissions, commits: result.commits }, { tool: "hub_timeline", args: { project: p, author, feature, since } }, start);
    },
  );

  readTool(
    "hub_get",
    "Đọc nội dung gốc sau một ref (hoặc source); còn more thì gọi lại đúng more.",
    {
      ref: z.string().optional(),
      source: sourceSchema.optional(),
      from_line: z.number().int().min(1).optional().describe("đọc từ dòng này"),
      cursor,
    },
    ({ ref, source, from_line, cursor: c }) => {
      if ((ref === undefined) === (source === undefined)) throw new HttpError(422, "invalid_field:ref");
      const src = source === undefined ? undefined : sourceSchema.safeParse(source);
      if (src && !src.success) throw new HttpError(422, "invalid_field:source");
      const from = c === undefined ? from_line ?? 1 : Math.max(1, decodeCursor("hub_get", c));
      return getSourceLines(db, dataDir, src?.data ?? decodeRef(ref!), from, { tool: "hub_get", args: ref === undefined ? { source } : { ref } });
    },
  );

  readTool(
    "hub_state",
    "Tình trạng một repo: index, ghi chú làm dở, tri thức. Gọi khi bắt đầu làm việc.",
    { project, repo: z.string(), branch, cursor },
    ({ project: p, repo, branch: b, cursor: c }) => {
      const start = decodeCursor("hub_state", c);
      const result = repoState(db, p, repo, b ?? findProject(db, p)?.default_branch ?? "");
      if (isEmpty(result)) return result;
      const { notes, knowledge, unwritten, ...base } = result;
      return pageObject(base, { notes, ...(knowledge ? { knowledge } : {}), unwritten }, { tool: "hub_state", args: { project: p, repo, branch: b } }, start);
    },
  );

  readTool(
    "hub_file",
    "Hub biết gì về file: ghi chú, tri thức, commit, tính năng. Gọi trước khi sửa file.",
    { project, repo: z.string(), path: z.string().describe("mục knowledge của file có dấu stale"), cursor },
    ({ project: p, repo, path, cursor: c }) => {
      const start = decodeCursor("hub_file", c);
      const result = fileHistory(db, p, repo, path);
      if (isEmpty(result)) return result;
      const { notes, knowledge, commits, features, symbols, ...base } = result;
      return pageObject(base, { notes, ...(knowledge ? { knowledge } : {}), commits, features, symbols }, { tool: "hub_file", args: { project: p, repo, path } }, start);
    },
  );

  tool(
    "hub",
    HUB_DESCRIPTION,
    {
      mode: z.string().describe("find | symbol | impact | changes | recall | get"),
      q: z.string().optional(),
      ref: z.string().optional(),
      head: z.string().optional().describe("commit đang làm"),
      project: z.string().optional(),
      repo: z.string().optional(),
      branch: z.string().optional(),
      cursor: z.string().optional(),
    },
    (a) => hubTool(db, dataDir, user, a),
    true,
    (a) => {
      try {
        return { mode: modeOf(a.mode) };
      } catch {
        return null;
      }
    },
  );

  tool(
    "hub_note",
    "Chỉ dev/admin. Ghi chú cuối phiên làm việc. Không dán nguyên văn hội thoại; mật khẩu, khóa API bị che.",
    noteShape,
    (a) => ingestWorkNote(db, dataDir, user, {
      project: a.project, repo: a.repo, branch: a.branch, commit: a.commit, dirty: a.dirty ?? false,
      session_id: a.session_id ?? `mcp-${new Date().toISOString()}`, auto: false, refs: a.refs, sections: a.sections,
      ...(a.agent === undefined ? {} : { agent: a.agent }),
    }),
  );

  tool(
    "hub_submit_document",
    "Nộp tài liệu đặc tả (.md, .txt, .docx, .pdf) ≤10MB; nhị phân gửi encoding \"base64\". Mọi vai.",
    {
      project,
      filename: z.string(),
      content: z.string(),
      encoding: z.enum(["text", "base64"]).default("text"),
      note: z.string().optional(),
    },
    async ({ project: p, filename, content, encoding, note }) => {
      const bytes = encoding === "base64" ? new Uint8Array(Buffer.from(content, "base64")) : new TextEncoder().encode(content);
      if (bytes.length > DOCUMENT_MAX_BYTES) throw new HttpError(413, "too_large");
      return ingestDocument(db, dataDir, { user, project: p, filename, bytes, note });
    },
  );

  tool(
    "hub_submit",
    "Chỉ dev/admin. Nộp kind \"code-index\", \"session-note\", \"knowledge\" hoặc \"discovery-graph\"; mật khẩu, khóa API bị che.",
    {
      kind: z.enum(["code-index", "session-note", "knowledge", "discovery-graph"]),
      project,
      index_gz_base64: z.string().optional(),
      summary: z.string().optional(),
      repo: z.string().optional(),
      branch: z.string().optional(),
      commit: z.string().optional(),
      text: z.string().optional(),
      ancestors: z.array(z.string()).optional(),
      discovery_graph_json: z.string().optional().describe("kind discovery-graph: JSON DiscoveryGraph v1 hoặc Graphify graph.json"),
      from_candidate: z.number().int().optional().describe("kind knowledge: id ứng viên được nhận (accept)"),
      knowledge: z.object({
        repo: z.string().optional(),
        key: z.string().optional().describe("trống = từ tiêu đề; cùng key = phiên bản mới; lỗi key_exists thì đặt key rõ ràng"),
        kind: z.enum(["decision", "convention", "fact", "guide"]).describe("decision, convention, fact hoặc guide"),
        title: z.string().describe("≤200 ký tự"),
        body: z.string().describe("≤2.000 ký tự"),
        refs: z.object({
          files: z.array(z.string()).optional(), features: z.array(z.string()).optional(), tickets: z.array(z.string()).optional(),
        }).optional(),
        supersedes: z.string().optional(),
        status: z.enum(["active", "retired", "rejected"]).optional(),
        agent: z.string().optional(),
      }).optional(),
    },
    (args) => {
      requireRole(user, "dev", "admin");
      const a = args as Record<string, unknown>;
      if (args.kind === "discovery-graph") {
        const repo = requireField<string>(a, "repo");
        const raw = requireField<string>(a, "discovery_graph_json");
        let parsed: unknown;
        try {
          parsed = JSON.parse(raw);
        } catch {
          throw new HttpError(422, "invalid_discovery_graph");
        }
        return ingestStandaloneDiscovery(db, user, {
          project: args.project,
          repo,
          branch: args.branch,
          commit: args.commit,
          ancestors: args.ancestors,
          graph: parsed,
        });
      }
      if (args.kind === "knowledge") {
        const item = requireField<Record<string, unknown>>(a, "knowledge");
        if (args.from_candidate !== undefined) {
          const key = acceptCandidate(db, dataDir, user, args.project, args.from_candidate, item.kind as KnowledgeKind, item.title as string, {
            body: item.body as string, key: item.key as string | undefined, status: item.status as "active" | "retired" | "rejected" | undefined,
            refs: item.refs as Partial<KnowledgeRefs> | undefined, agent: item.agent as string | undefined,
          });
          return { key, from_candidate: args.from_candidate };
        }
        return putKnowledge(db, dataDir, user, { ...item, project: args.project } as KnowledgeInput);
      }
      if (args.kind === "code-index") {
        const indexB64 = requireField<string>(a, "index_gz_base64");
        const summary = requireField<string>(a, "summary");
        const indexGz = new Uint8Array(Buffer.from(indexB64, "base64"));
        return ingestCodeIndex(db, dataDir, { user, project: args.project, indexGz, summary });
      }
      const [repo, b, commit, text] = SESSION_NOTE_FIELD_NAMES.filter((f) => f !== "project").map((f) => requireField<string>(a, f));
      return ingestSessionNote(db, dataDir, { user, project: args.project, repo, branch: b, commit, text });
    },
  );

  return server;
}
