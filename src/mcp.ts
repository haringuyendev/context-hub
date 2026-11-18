/**
 * The hub's MCP server: one per authenticated request (see server.ts). Read tools map 1:1 onto
 * the queries in queries.ts; write tools onto ingest.ts. Every call writes one `tool_log` row.
 */
import type { Database } from "bun:sqlite";
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { HttpError, requireRole, type AuthUser, type Role } from "./auth.ts";
import { putKnowledge, type KnowledgeInput } from "./knowledge.ts";
import { ingestCodeIndex, ingestDocument, ingestSessionNote } from "./ingest.ts";
import { featureNames } from "./feature-search.ts";
import { ingestWorkNote } from "./notes.ts";
import {
  featureSection, featureSummary, fileHistory, getSourceLines, getSymbol, impact, isEmpty, isFeatureSection, listFeatures, listProjects, logTool, repoState, search, timeline,
} from "./queries.ts";
import { empty, findProject, type Source } from "./queries/common.ts";
import { decodeCursor, pageItems, pageObject } from "./reply.ts";
import { atOf, decodeRef, encodeRef } from "./ref.ts";

export const INSTRUCTIONS = [
  "Mọi khẳng định phải dẫn nguồn (source: repo, file, dòng, commit) lấy từ kết quả tool của hub.",
  "Nếu hub không trả về dữ liệu (items rỗng kèm reason), nói rõ \"hub chưa có thông tin này\", không tự đoán.",
  "Khi dùng dữ liệu code, nêu rõ index được lấy từ commit nào, ngày nào (xem hub_state).",
  "Gọi hub_features trước khi đoán mã tính năng; không tự bịa mã tính năng.",
  "Khi người hỏi là BA hoặc PO, kết thúc câu trả lời bằng mục \"Gợi ý task cho dev\".",
  "Kết quả có resolution: by-name nghĩa là \"có thể\" liên quan hoặc bị ảnh hưởng, không phải \"chắc chắn\".",
  "Trả lời bằng tiếng Việt; khi người hỏi là BA hoặc PO, dùng ngôn ngữ nghiệp vụ dễ hiểu cho người không đọc code.",
  "Khi người hỏi là BA hoặc PO, tên file và tên hàm chỉ ghi trong phần nguồn; với dev có thể nêu trực tiếp.",
  "Khi bắt đầu làm việc ở một repo, gọi hub_state để biết hub đang có gì, các ghi chú làm dở của phiên trước và các mục tri thức (quyết định, quy ước) đang hiệu lực; hub_get mở một mục đầy đủ.",
  "Trước khi sửa một file, gọi hub_file để xem lịch sử, ghi chú, mục tri thức và tính năng liên quan đến file đó.",
  "Trước khi kết thúc một phiên có thay đổi, gọi hub_note để ghi lại việc đang làm, quyết định và bước tiếp theo. Quyết định, quy ước hay sự thật lâu dài về hệ thống (không gắn với phiên) thì ghi bằng hub_submit kind \"knowledge\".",
].join("\n");

/** The shared instructions plus the caller's role, so the BA/PO-only rules can be applied. */
export function instructionsFor(role: Role): string {
  return INSTRUCTIONS + "\nNgười đang hỏi có vai: " + role + ".";
}

/** Appended to every read tool's description. */
const EMPTY_HINT = " Nếu kết quả rỗng (items: [] kèm reason) thì trả lời \"hub chưa có thông tin này\", không đoán.";

export const DOCUMENT_MAX_BYTES = 10 * 1024 * 1024;
/** Payload arguments logged as their size only: free text and files, never the content. */
export const PAYLOAD_ARGS = ["content", "index_gz_base64", "text", "summary", "note"];
/** Object arguments logged as their size only (the knowledge item of `hub_submit`, the sections of `hub_note`). */
export const PAYLOAD_OBJECT_ARGS = ["knowledge", "sections"];

/** An item with its `source` object swapped for the short `ref` (read with hub_get) and the citation `at`. */
function withRef<T extends { source: Source }>({ source, ...rest }: T): Omit<T, "source"> & { ref: string; at: string } {
  return { ...rest, ref: encodeRef(source), at: atOf(source) };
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

export function resultCount(result: unknown): number {
  if (Array.isArray(result)) return result.length;
  if (isEmpty(result)) return 0;
  const items = (result as { items?: unknown } | null)?.items;
  if (Array.isArray(items)) return items.length;
  return 1;
}

export function loggedArgs(args: Record<string, unknown>): Record<string, unknown> {
  const out = { ...args };
  for (const key of PAYLOAD_OBJECT_ARGS) {
    if (out[key] && typeof out[key] === "object") out[key] = { bytes: Buffer.byteLength(JSON.stringify(out[key])) };
  }
  for (const key of PAYLOAD_ARGS) {
    if (typeof out[key] === "string") out[key] = { bytes: Buffer.byteLength(out[key] as string) };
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

const branch = z.string().optional().describe("nhánh git; bỏ trống = nhánh mặc định của project");
const project = z.string().describe("slug của project (xem hub_projects)");
const cursor = z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more");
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

export function createMcpServer(db: Database, dataDir: string, user: AuthUser): McpServer {
  const server = new McpServer({ name: "context-hub", version: "0.2.0" }, { instructions: instructionsFor(user.role) });

  /** Registers a tool whose handler result is returned as JSON; errors become `isError` results. */
  function tool<S extends z.ZodRawShape>(
    name: string, description: string, inputSchema: S,
    run: (args: z.objectOutputType<S, z.ZodTypeAny>) => unknown,
    readOnly = false,
  ): void {
    const handler = async (args: z.objectOutputType<S, z.ZodTypeAny>): Promise<ToolOutput> => {
      const logged = loggedArgs(args as Record<string, unknown>);
      try {
        const result = await run(args);
        logTool(db, user.id, name, logged, resultCount(result));
        return json(result);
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
  const readTool: typeof tool = (name, description, inputSchema, run) => tool(name, description + EMPTY_HINT, inputSchema, run, true);

  readTool(
    "hub_projects",
    "Liệt kê các project trong hub: slug, tên, nhánh mặc định và tên các repo đã có index. Gọi đầu tiên nếu chưa biết slug project. Truyền repo để xem các nhánh của repo đó (commit, thời điểm nộp); commit và ngày của index của project có ở hub_state.",
    {
      repo: z.string().optional().describe("tên repo; có thì trả các nhánh của repo đó"),
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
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
    "Danh sách tính năng (mã tính năng, module, tên) của project kèm số endpoint, handler, entity, tài liệu. Gọi trước khi đoán mã tính năng.",
    {
      project,
      module: z.string().optional().describe("lọc theo module, ví dụ M02"),
      query: z.string().optional().describe("từ khóa: mã, tên, module, endpoint, handler, bảng, tiêu đề tài liệu hoặc tên do ghi chú đặt (không dấu cũng được); kết quả xếp theo độ khớp"),
      branch,
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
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
      return pageItems(items, { tool: "hub_features", args: { project: p, module, query, branch: b } }, start);
    },
  );

  readTool(
    "hub_search",
    "Tìm toàn văn trong hub: tài liệu, tính năng, symbol, commit, ghi chú, mục tri thức (kể cả mục đã bị thay thế hoặc cho nghỉ, có status). Mỗi kết quả có ref (đọc tiếp bằng hub_get) và at (vị trí để dẫn nguồn). Trả tối đa 20 kết quả khớp nhất, chia trang theo cursor; muốn kết quả khác thì thu hẹp bằng kinds, project hoặc đổi từ khóa, không tăng limit.",
    {
      query: z.string().describe("từ khóa, tiếng Việt có dấu hoặc không dấu"),
      project: z.string().optional().describe("slug project; bỏ trống = mọi project"),
      kinds: z.array(z.enum(["doc", "feature", "symbol", "commit", "note", "file", "knowledge"])).optional().describe("chỉ lấy các loại này"),
      limit: z.number().int().positive().optional().describe("số kết quả tối đa, mặc định và trần là 20"),
      branch,
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
    },
    ({ query, project: p, kinds, limit, branch: b, cursor }) => {
      const start = decodeCursor("hub_search", cursor);
      const hits = search(db, query, { project: p, kinds, limit, branch: b });
      if (isEmpty(hits)) return hits;
      const items = hits.map(({ source, status, ...hit }) => ({ ...hit, ref: encodeRef(source), at: atOf(source), ...(status ? { status } : {}) }));
      return pageItems(items, { tool: "hub_search", args: { query, project: p, kinds, limit, branch: b } }, start);
    },
  );

  readTool(
    "hub_feature",
    "Tóm tắt một mã tính năng: tên, repo và nhánh đã đọc (other_branches là nhánh khác cũng có tính năng này), mọi endpoint (verb, route), số lượng từng mục và sections có dữ liệu. "
      + "Muốn xem chi tiết một mục (endpoints, handlers, services, entities, migrations, tests, reports, docs, commits) thì gọi lại với section; mỗi dòng có ref (đọc bằng hub_get) và at (để dẫn nguồn). Kết quả dài chia trang theo cursor.",
    {
      project,
      code: z.string().describe("mã tính năng, ví dụ M02F00720 (lấy từ hub_features)"),
      branch,
      section: z.string().optional().describe("một trong endpoints, handlers, services, entities, migrations, tests, reports, docs, commits; bỏ trống = bản tóm tắt"),
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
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
    "Thông tin một class/hàm: vị trí, nơi gọi nó (callers), nó gọi gì (callees), tính năng liên quan, và các ghi chú làm việc (notes) nhắc tới nó. "
      + "Nếu kết quả có reason: \"ambiguous\" thì tên bị trùng: phải gọi lại hub_symbol với tên đầy đủ (qualified) lấy từ candidates, ví dụ Container.Name. "
      + "Mỗi mục có ref (đọc thân hàm bằng hub_get) và at (để dẫn nguồn); danh sách dài chia trang theo cursor.",
    {
      project,
      name: z.string().describe("tên symbol, nên dùng tên đầy đủ Container.Name"),
      branch,
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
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
    "Phân tích ảnh hưởng khi sửa một class/hàm: các tầng nơi gọi, endpoint và tính năng bị ảnh hưởng. Ghép theo tên (resolution: by-name) nên chỉ là \"có thể\". Mỗi mục có ref (đọc bằng hub_get) và at; danh sách dài chia trang theo cursor.",
    {
      project,
      target: z.string().describe("tên symbol, nên dùng tên đầy đủ Container.Name"),
      branch,
      depth: z.number().int().min(0).max(10).optional().describe("số tầng nơi gọi, mặc định 3"),
      cursor: z.string().optional().describe("con trỏ trang tiếp theo, lấy từ more"),
    },
    ({ project: p, target, branch: b, depth, cursor }) => {
      const start = decodeCursor("hub_impact", cursor);
      const result = impact(db, p, target, b, depth);
      if (isEmpty(result)) return result;
      // Every level's lists join one run, so a page may end inside a level. They are paged under
      // flat keys and put back into `levels` afterwards, which can only shorten the page.
      const lists: Record<string, unknown[]> = {};
      for (const { depth: d, symbols, endpoints, features } of result.levels) {
        lists[`${d}.symbols`] = symbols.map(withRef);
        lists[`${d}.endpoints`] = endpoints.map(withRef);
        lists[`${d}.features`] = features;
      }
      const call = { tool: "hub_impact", args: { project: p, target, branch: b, depth } };
      const { levels: _skeleton, more, truncated, ...page } = pageObject(
        { target: result.target, resolution: result.resolution, levels: result.levels.map(({ depth: d }) => ({ depth: d })) },
        lists, call, start,
      ) as Record<string, any>;
      const levels = result.levels.map(({ depth: d }) => ({
        depth: d, symbols: page[`${d}.symbols`], endpoints: page[`${d}.endpoints`], features: page[`${d}.features`],
      }));
      return { target: result.target, resolution: result.resolution, levels, ...(more ? { more } : {}), ...(truncated ? { truncated } : {}) };
    },
  );

  readTool(
    "hub_timeline",
    "Lịch sử của project: các lần nộp (index code, tài liệu, ghi chú) và commit git, mới nhất trước, lọc theo người, mã tính năng, ngày.",
    {
      project,
      author: z.string().optional().describe("tên user hub hoặc một phần tên tác giả commit"),
      feature: z.string().optional().describe("mã tính năng"),
      since: z.string().optional().describe("từ ngày, ví dụ 2026-10-01"),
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
    "Đọc nội dung gốc phía sau một ref (đoạn code, đoạn tài liệu, ghi chú, commit, mục tri thức kèm các phiên bản) từ tool khác; dài thì from_line. Truyền đúng một trong ref hoặc source.",
    {
      ref: z.string().optional().describe("chuỗi ref trong kết quả của tool khác"),
      source: sourceSchema.optional().describe("nguyên object source trong kết quả của tool khác (cách cũ)"),
      from_line: z.number().int().min(1).optional().describe("dòng bắt đầu, từ 1"),
      cursor,
    },
    ({ ref, source, from_line, cursor: c }) => {
      if ((ref === undefined) === (source === undefined)) throw new HttpError(422, "invalid_field:ref");
      const from = c === undefined ? from_line ?? 1 : Math.max(1, decodeCursor("hub_get", c));
      return getSourceLines(db, dataDir, source ?? decodeRef(ref!), from, { tool: "hub_get", args: ref === undefined ? { source } : { ref } });
    },
  );

  readTool(
    "hub_state",
    "Tình trạng một repo trong hub: index đang có (commit, độ cũ), tối đa ba ghi chú làm dở gần nhất, các phiên chỉ có ghi chú tự động và tối đa năm mục tri thức đang hiệu lực (knowledge, chỉ tiêu đề; đọc đủ bằng hub_get). Gọi khi bắt đầu làm việc ở một repo.",
    { project, repo: z.string().describe("tên repo trong project"), branch, cursor },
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
    "Hub biết gì về một file của repo: ghi chú nhắc tới file, mục tri thức tham chiếu file (knowledge, có dấu stale), commit đã sửa file, tính năng và symbol trong file. Gọi trước khi sửa file.",
    { project, repo: z.string().describe("tên repo trong project"), path: z.string().describe("đường dẫn file tính từ gốc repo"), cursor },
    ({ project: p, repo, path, cursor: c }) => {
      const start = decodeCursor("hub_file", c);
      const result = fileHistory(db, p, repo, path);
      if (isEmpty(result)) return result;
      const { notes, knowledge, commits, features, symbols, ...base } = result;
      return pageObject(base, { notes, ...(knowledge ? { knowledge } : {}), commits, features, symbols }, { tool: "hub_file", args: { project: p, repo, path } }, start);
    },
  );

  tool(
    "hub_note",
    "Chỉ dev/admin. Ghi chú làm việc cuối phiên: đang làm dở gì, đã xong gì, quyết định và lý do, đã thử rồi bỏ, chỗ cần biết, bước tiếp theo. "
      + "Không dán nguyên văn hội thoại; dòng chứa mật khẩu hoặc khóa API sẽ bị che.",
    {
      project,
      repo: z.string().describe("tên repo trong project"),
      branch: z.string().describe("nhánh git đang làm"),
      commit: z.string().describe("commit hiện tại"),
      dirty: z.boolean().optional().describe("còn thay đổi chưa commit"),
      session_id: z.string().optional().describe("mã phiên; bỏ trống thì hub tự đặt"),
      agent: z.string().optional().describe("agent đang ghi, ví dụ claude-code, codex; chỉ để biết nguồn"),
      refs: z.object({
        files: z.array(z.string()).default([]), symbols: z.array(z.string()).default([]),
        features: z.array(z.string()).default([]), tickets: z.array(z.string()).default([]),
      }).describe("file, symbol, mã tính năng, ticket liên quan"),
      sections: z.object({
        doing: z.string(), done: z.string(), decisions: z.string(), abandoned: z.string(), pointers: z.string(), next: z.string(),
      }).describe("sáu mục: đang làm dở, đã xong, quyết định và lý do, đã thử rồi bỏ, chỗ cần biết, bước tiếp theo"),
    },
    (a) => ingestWorkNote(db, dataDir, user, {
      project: a.project, repo: a.repo, branch: a.branch, commit: a.commit, dirty: a.dirty ?? false,
      session_id: a.session_id ?? `mcp-${new Date().toISOString()}`, auto: false, refs: a.refs, sections: a.sections,
      ...(a.agent === undefined ? {} : { agent: a.agent }),
    }),
  );

  tool(
    "hub_submit_document",
    "Nộp một tài liệu đặc tả (.md, .txt, .docx, .pdf) vào project, tối đa 10MB. File nhị phân gửi bằng encoding \"base64\". Mọi vai đều được dùng.",
    {
      project,
      filename: z.string().describe("tên file, phần mở rộng quyết định cách đọc"),
      content: z.string().describe("nội dung file: văn bản, hoặc base64 nếu encoding = base64"),
      encoding: z.enum(["text", "base64"]).default("text"),
      note: z.string().optional().describe("ghi chú ngắn về tài liệu"),
    },
    async ({ project: p, filename, content, encoding, note }) => {
      const bytes = encoding === "base64" ? new Uint8Array(Buffer.from(content, "base64")) : new TextEncoder().encode(content);
      if (bytes.length > DOCUMENT_MAX_BYTES) throw new HttpError(413, "too_large");
      return ingestDocument(db, dataDir, { user, project: p, filename, bytes, note });
    },
  );

  tool(
    "hub_submit",
    "Chỉ dev/admin. kind \"code-index\": nộp index code (index_gz_base64 = index.json.gz dạng base64, kèm summary). "
      + "kind \"session-note\": nộp ghi chú cuối phiên làm việc (repo, branch, commit, text). "
      + "kind \"knowledge\": ghi một mục tri thức lâu dài (decision, convention, fact, guide) của project hoặc của một repo; "
      + "ghi lại cùng key tạo phiên bản mới, phiên bản cũ vẫn đọc lại được. Dòng chứa mật khẩu hoặc khóa API sẽ bị che. "
      + "Nếu không đặt key mà hub trả lỗi key_exists thì tiêu đề trùng khóa với một mục khác: đặt key rõ ràng (cùng key = ghi phiên bản mới, key khác = mục mới).",
    {
      kind: z.enum(["code-index", "session-note", "knowledge"]),
      project,
      index_gz_base64: z.string().optional().describe("code-index: index.json.gz mã hóa base64"),
      summary: z.string().optional().describe("code-index: tóm tắt thay đổi"),
      repo: z.string().optional().describe("session-note: repo"),
      branch: z.string().optional().describe("session-note: nhánh"),
      commit: z.string().optional().describe("session-note: commit"),
      text: z.string().optional().describe("session-note: nội dung ghi chú"),
      knowledge: z.object({
        repo: z.string().optional().describe("tên repo đã ghi danh; bỏ trống = mục của cả project"),
        key: z.string().optional().describe("khóa ngắn (chữ thường, số, gạch ngang); bỏ trống thì sinh từ tiêu đề"),
        kind: z.enum(["decision", "convention", "fact", "guide"]),
        title: z.string().describe("tiêu đề, tối đa 200 ký tự"),
        body: z.string().describe("nội dung, tối đa 2.000 ký tự; không dán nguyên văn hội thoại"),
        refs: z.object({
          files: z.array(z.string()).optional(), features: z.array(z.string()).optional(), tickets: z.array(z.string()).optional(),
        }).optional().describe("file, mã tính năng, ticket liên quan"),
        supersedes: z.string().optional().describe("khóa của mục cùng phạm vi mà mục này thay thế"),
        status: z.enum(["active", "retired"]).optional().describe("retired = cho mục nghỉ; active = đưa một mục đã nghỉ hoặc đã bị thay thế trở lại hiệu lực"),
        agent: z.string().optional().describe("agent đang ghi, ví dụ claude-code, codex; chỉ để biết nguồn"),
      }).optional().describe("kind knowledge: nội dung mục tri thức"),
    },
    (args) => {
      requireRole(user, "dev", "admin");
      const a = args as Record<string, unknown>;
      if (args.kind === "knowledge") {
        const item = requireField<Record<string, unknown>>(a, "knowledge");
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
