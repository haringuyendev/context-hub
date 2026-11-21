import { randomUUID } from "node:crypto";
import { openStore, type OutputStore } from "./output-store.ts";
import { batchTool, type BatchArgs } from "./tools/batch.ts";
import { execTool, type ExecArgs } from "./tools/exec.ts";
import { fetchTool } from "./tools/fetch.ts";
import { indexTool, type IndexArgs } from "./tools/index.ts";
import { findTool, type FindArgs } from "./tools/find.ts";
import { byteLen, fail, type ToolResult } from "./tools/result.ts";
import { doctorTool, purgeTool, statsTool, type PurgeArgs } from "./tools/ops.ts";
import { resumeTool, type ResumeArgs } from "./tools/resume.ts";

export type { ToolResult } from "./tools/result.ts";
export { reportUsage } from "./usage.ts";

/** Tools the bridge serves itself, next to the hub's own. Rewritten from scratch; nothing here leaves the machine except sizes. */
export const REPLY_LIMIT = 4096;

/** What every local tool gets: where it starts, the project root it must stay inside, the session, and the output store. */
export type ToolCtx = {
  cwd: string;
  projectDir: string;
  session: string;
  store: () => OutputStore | null;
  replyLimit?: number;
  callHub?: (args: object) => Promise<unknown>;
};

type LocalName = "hub_exec" | "hub_batch" | "hub_index" | "hub_fetch" | "hub_find_output" | "hub_resume" | "hub_stats" | "hub_doctor" | "hub_purge";

export const LOCAL_TOOLS: { name: LocalName; description: string; inputSchema: object; annotations?: object }[] = [
  {
    name: "hub_exec",
    description:
      "Chạy mã (shell, javascript, typescript) trên máy. Dùng cho lệnh build/test, tải web, đọc log hoặc dữ liệu lớn: output đầy đủ được cất trên máy, chỉ trả phần cần; ghi `intent` là điều cần tìm. Script javascript/typescript có sẵn `hub` để làm trọn chuỗi tra cứu trong một bước (kết quả trung gian không vào ngữ cảnh, chỉ in điều cần): `await hub.find(q)`, `await hub.symbol(tên)`, `await hub.impact(tên)` (gọi tool hub), `hub.search(q, {id?})` (kho output cục bộ), `hub.read(path, {offset?, limit?})` (file trong dự án, theo dòng), `await hub.fetch(url)` ({text, status}), `await hub.save(tên, giá trị)` / `await hub.load(tên)` / `await hub.list()` (lưu và lấy lại kết quả có tên giữa các script trong dự án: JSON, tối đa 1 MB, secret bị che, giữ 7 ngày).",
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
    description: "Tìm một lần trong output đã cất trên máy (hub_exec, hub_batch, hub_index, hub_fetch) và trong index code của hub (file, symbol, tính năng). Trả `output.hits` (đoạn khớp, xếp đoạn nhắc file/symbol của phần code lên trước) và `code` (mục từ hub, hoặc `reason` khi hub không trả lời kịp); `next` là con trỏ trang tiếp. Có `id` thì chỉ tìm trong output đó, không hỏi hub.",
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
  {
    name: "hub_resume",
    description:
      "Đọc lại trạng thái phiên đang chạy sau khi ngữ cảnh bị nén: việc đang làm, file đã sửa, lệnh gần nhất và lỗi chưa xử lý (khối tối đa 2.048 byte). Dòng dài ghi `(seq N)`; truyền `seq` để đọc nguyên bản ghi đó, `cursor` để đọc tiếp phần còn lại.",
    inputSchema: {
      type: "object",
      properties: {
        seq: { type: "number", description: "Số thứ tự bản ghi trong sổ phiên, lấy từ khối trạng thái" },
        cursor: { type: "string", description: "Con trỏ đọc tiếp một bản ghi dài (đi kèm seq)" },
      },
    },
    annotations: { readOnlyHint: true },
  },
  {
    name: "hub_stats",
    description:
      "Xem các tool cục bộ đã tiết kiệm bao nhiêu: theo phiên này và 7 ngày (dữ liệu gốc, phần agent nhận, tỉ lệ giữ lại, theo từng tool) và dung lượng kho output trên máy. Số của máy này, không cộng với số của server.",
    inputSchema: { type: "object", properties: {} },
    annotations: { readOnlyHint: true },
  },
  {
    name: "hub_doctor",
    description:
      "Kiểm tra cài đặt hub trên máy này: cấu hình và token, hub tới được, kho output và FTS5, hook hub đã bật, context-mode, 5 tool được cho phép sẵn. Mỗi dòng ĐẠT, LỖI (kèm lệnh sửa) hoặc CHÚ Ý.",
    inputSchema: { type: "object", properties: {} },
    annotations: { readOnlyHint: true },
  },
  {
    name: "hub_purge",
    description:
      "Xóa output đã cất trên máy. Cần `confirm: true` và đúng một phạm vi: `session` (id phiên, hoặc \"current\" cho phiên này; id hiện ở hub_stats), `label` (tên gợi nhớ) hoặc `all: true`. Trả số mục đã xóa.",
    inputSchema: {
      type: "object",
      properties: {
        confirm: { type: "boolean", description: "Phải là true để xóa" },
        session: { type: "string", description: "Id phiên, hoặc \"current\" cho phiên này" },
        label: { type: "string", description: "Xóa output mang label này" },
        all: { type: "boolean", description: "Xóa toàn bộ output" },
      },
      required: ["confirm"],
    },
  },
];

let store: OutputStore | null = null;
const getStore = (): OutputStore | null => {
  if (store) return store;
  try {
    store = openStore(undefined, { retention: true });
  } catch {
    store = null;
  }
  return store;
};

export async function callLocalTool(name: string, args: unknown, c: { cwd: string; projectDir?: string; session: string; replyLimit?: number; callHub?: ToolCtx["callHub"] }): Promise<ToolResult> {
  const a = (args !== null && typeof args === "object" ? args : {}) as Record<string, unknown>;
  const ctx: ToolCtx = { cwd: c.cwd, projectDir: c.projectDir ?? c.cwd, session: c.session, store: getStore, replyLimit: c.replyLimit, callHub: c.callHub };
  if (name === "hub_exec") return execTool(a as unknown as ExecArgs, ctx);
  if (name === "hub_batch") return batchTool(a as unknown as BatchArgs, ctx);
  if (name === "hub_index") return indexTool(a as unknown as IndexArgs, ctx);
  if (name === "hub_fetch") return fetchTool(a as unknown as { url: string; label?: string }, ctx);
  if (name === "hub_find_output") return findTool(a as unknown as FindArgs, ctx);
  if (name === "hub_resume") {
    const r = await resumeTool(a as unknown as ResumeArgs, ctx);
    const text = r.content.map((x) => x.text).join("");
    // resume reads the session journal, not stored output: served and source are the same bytes
    if (!r.isError) try { ctx.store()?.recordUsage({ session: ctx.session, tool: "hub_resume", served: byteLen(text), source: byteLen(text) }); } catch { /* best effort */ }
    return r;
  }
  if (name === "hub_stats") return statsTool(a, ctx);
  if (name === "hub_doctor") return doctorTool(a, ctx);
  if (name === "hub_purge") return purgeTool(a as unknown as PurgeArgs, ctx);
  return fail(`không có tool ${name}`);
}

export const newSession = (): string => process.env.CLAUDE_SESSION_ID || randomUUID();
