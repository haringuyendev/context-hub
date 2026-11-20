import { randomUUID } from "node:crypto";
import { openStore, type OutputStore } from "./output-store.ts";
import { batchTool, type BatchArgs } from "./tools/batch.ts";
import { execTool, type ExecArgs } from "./tools/exec.ts";
import { fetchTool } from "./tools/fetch.ts";
import { indexTool, type IndexArgs } from "./tools/index.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./tools/result.ts";
import { reportUsage } from "./usage.ts";

export type { ToolResult } from "./tools/result.ts";
export { reportUsage } from "./usage.ts";

/** Tools the bridge serves itself, next to the hub's own. Rewritten from scratch; nothing here leaves the machine except sizes. */
export const REPLY_LIMIT = 4096;
const FIND_BUDGET = 3900; // room for the wrapper around the store's JSON

/** What every local tool gets: where it starts, the project root it must stay inside, the session, and the output store. */
export type ToolCtx = {
  cwd: string;
  projectDir: string;
  session: string;
  store: () => OutputStore | null;
  replyLimit?: number;
  callHub?: (args: object) => Promise<unknown>;
};

type LocalName = "hub_exec" | "hub_batch" | "hub_index" | "hub_fetch" | "hub_find_output";

export const LOCAL_TOOLS: { name: LocalName; description: string; inputSchema: object; annotations?: object }[] = [
  {
    name: "hub_exec",
    description:
      "Chạy mã (shell, javascript, typescript) trên máy. Dùng cho lệnh build/test, tải web, đọc log hoặc dữ liệu lớn: output đầy đủ được cất trên máy, chỉ trả phần cần; ghi `intent` là điều cần tìm.",
    inputSchema: {
      type: "object",
      properties: {
        language: { type: "string", enum: ["shell", "javascript", "typescript"], description: "Ngôn ngữ của code" },
        code: { type: "string", description: "Mã cần chạy" },
        intent: { type: "string", description: "Điều cần tìm trong output" },
        cwd: { type: "string", description: "Thư mục chạy (phải nằm trong thư mục dự án); mặc định là thư mục khởi động" },
        timeout_ms: { type: "number", description: "Giới hạn thời gian (ms); mặc định 120000, tối đa 600000" },
      },
      required: ["language", "code"],
    },
  },
  {
    name: "hub_batch",
    description:
      "Chạy nhiều lệnh shell lần lượt trong một lượt gọi, cất output từng lệnh trên máy, rồi trả các đoạn khớp `queries`. Tối đa 20 lệnh; một lệnh bị từ chối thì không lệnh nào chạy.",
    inputSchema: {
      type: "object",
      properties: {
        commands: {
          type: "array",
          maxItems: 20,
          description: "Các lệnh chạy lần lượt",
          items: {
            type: "object",
            properties: { label: { type: "string", description: "Tên ngắn của lệnh" }, command: { type: "string", description: "Lệnh shell" } },
            required: ["label", "command"],
          },
        },
        queries: { type: "array", items: { type: "string" }, description: "Điều cần tìm trong output của cả nhóm lệnh" },
        cwd: { type: "string", description: "Thư mục chạy (phải nằm trong thư mục dự án); mặc định là thư mục khởi động" },
        timeout_ms: { type: "number", description: "Giới hạn thời gian mỗi lệnh (ms); mặc định 120000, tối đa 600000" },
      },
      required: ["commands"],
    },
  },
  {
    name: "hub_index",
    description:
      "Cất một file trong dự án hoặc một đoạn văn bản vào kho output trên máy để tìm lại bằng hub_find_output mà không tốn ngữ cảnh. Truyền đúng một trong `path` hoặc `text`; không nhận file secret hay file nhị phân.",
    inputSchema: {
      type: "object",
      properties: {
        path: { type: "string", description: "File trong thư mục dự án (tối đa 50 MB)" },
        text: { type: "string", description: "Văn bản cần cất, thay cho path" },
        label: { type: "string", description: "Tên gợi nhớ; cất lại cùng label thì thay bản cũ" },
      },
      required: ["label"],
    },
  },
  {
    name: "hub_fetch",
    description:
      "Tải một trang web (http/https) về máy, bỏ thẻ HTML, cất vào kho output rồi trả số đoạn; đọc bằng hub_find_output. Từ chối địa chỉ nội bộ trừ host nằm trong `fetch_allow` của config.",
    inputSchema: {
      type: "object",
      properties: {
        url: { type: "string", description: "Địa chỉ http hoặc https" },
        label: { type: "string", description: "Tên gợi nhớ; mặc định là URL" },
      },
      required: ["url"],
    },
  },
  {
    name: "hub_find_output",
    description: "Tìm trong output đã cất bởi hub_exec và hub_batch. Trả các đoạn khớp `q`; dùng `cursor` để lấy trang tiếp.",
    inputSchema: {
      type: "object",
      properties: {
        q: { type: "string", description: "Từ khóa cần tìm" },
        id: { type: "string", description: "Giới hạn trong một output (id từ hub_exec)" },
        cursor: { type: "string", description: "Con trỏ trang tiếp" },
      },
      required: ["q"],
    },
    annotations: { readOnlyHint: true },
  },
];

let store: OutputStore | null = null;
const getStore = (): OutputStore | null => {
  if (store) return store;
  try {
    store = openStore();
  } catch {
    store = null;
  }
  return store;
};

function findOutput(a: Record<string, unknown>, ctx: ToolCtx): ToolResult {
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");
  const q = str(a.q);
  if (q === undefined || q.trim() === "") return fail("thiếu q");
  try {
    const found = s.find(q, { id: str(a.id), cursor: str(a.cursor), maxBytes: FIND_BUDGET });
    const text = JSON.stringify(found);
    if (byteLen(text) > REPLY_LIMIT) return fail("kết quả vượt giới hạn trả lời");
    reportUsage("hub_find_output", byteLen(text), found.hits.reduce((n, h) => n + byteLen(h.text), 0));
    return ok(text);
  } catch {
    return fail("tìm trong kho output lỗi");
  }
}

export async function callLocalTool(name: string, args: unknown, c: { cwd: string; projectDir?: string; session: string; replyLimit?: number }): Promise<ToolResult> {
  const a = (args !== null && typeof args === "object" ? args : {}) as Record<string, unknown>;
  const ctx: ToolCtx = { cwd: c.cwd, projectDir: c.projectDir ?? c.cwd, session: c.session, store: getStore, replyLimit: c.replyLimit };
  if (name === "hub_exec") return execTool(a as unknown as ExecArgs, ctx);
  if (name === "hub_batch") return batchTool(a as unknown as BatchArgs, ctx);
  if (name === "hub_index") return indexTool(a as unknown as IndexArgs, ctx);
  if (name === "hub_fetch") return fetchTool(a as unknown as { url: string; label?: string }, ctx);
  if (name === "hub_find_output") return findOutput(a, ctx);
  return fail(`không có tool ${name}`);
}

export const newSession = (): string => process.env.CLAUDE_SESSION_ID || randomUUID();
