import { randomUUID } from "node:crypto";
import { statSync } from "node:fs";
import { resolve } from "node:path";
import { isInside, runnable } from "./sandbox-policy.ts";
import { bashRuleFor } from "./bash-rules.ts";
import { readConfig, readToken } from "./config.ts";
import { openStore, type OutputStore } from "./output-store.ts";
import { runInSandbox } from "./sandbox-run.ts";

/** Tools the bridge serves itself, next to the hub's own. Rewritten from scratch; nothing here leaves the machine except sizes. */
export const REPLY_LIMIT = 4096;
const FIND_BUDGET = 3900; // room for the wrapper around the store's JSON

export const LOCAL_TOOLS: { name: "hub_run" | "hub_find_output"; description: string; inputSchema: object; annotations?: object }[] = [
  {
    name: "hub_run",
    description:
      "Dùng cho lệnh build/test, tải web, file log hoặc dữ liệu lớn. Output đầy đủ được cất trên máy, chỉ trả phần cần; ghi `intent` là điều cần tìm. Đưa đúng một trong `command` hoặc `path`.",
    inputSchema: {
      type: "object",
      properties: {
        command: { type: "string", description: "Lệnh shell cần chạy" },
        path: { type: "string", description: "File cần đọc thay vì chạy lệnh" },
        intent: { type: "string", description: "Điều cần tìm trong output" },
        cwd: { type: "string", description: "Thư mục chạy lệnh (và gốc của path tương đối); mặc định là thư mục khởi động" },
      },
    },
  },
  {
    name: "hub_find_output",
    description: "Tìm trong output đã cất bởi hub_run. Trả các đoạn khớp `q`; dùng `cursor` để lấy trang tiếp.",
    inputSchema: {
      type: "object",
      properties: {
        q: { type: "string", description: "Từ khóa cần tìm" },
        id: { type: "string", description: "Giới hạn trong một output (id từ hub_run)" },
        cursor: { type: "string", description: "Con trỏ trang tiếp" },
      },
      required: ["q"],
    },
    annotations: { readOnlyHint: true },
  },
];

export type ToolResult = { content: { type: "text"; text: string }[]; isError?: boolean };

const ok = (text: string): ToolResult => ({ content: [{ type: "text", text }] });
const fail = (text: string): ToolResult => ({ content: [{ type: "text", text }], isError: true });
const byteLen = (s: string) => Buffer.byteLength(s);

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

/** Sends sizes only, never waits, drops errors. */
export function reportUsage(tool: string, served: number, source: number): void {
  try {
    const cfg = readConfig();
    const token = readToken();
    if (!cfg || !token) return;
    fetch(cfg.server_url.replace(/\/+$/, "") + "/api/usage", {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      body: JSON.stringify({ tool, served, source }),
      signal: AbortSignal.timeout(5000),
    }).then((r) => r.body?.cancel(), () => { /* usage is best effort */ });
  } catch { /* best effort */ }
}

const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);

export async function callLocalTool(name: string, args: unknown, ctx: { cwd: string; session: string; replyLimit?: number }): Promise<ToolResult> {
  const a = (args !== null && typeof args === "object" ? args : {}) as Record<string, unknown>;
  const s = getStore();
  if (!s) return fail("không mở được kho output cục bộ");

  if (name === "hub_run") {
    let cwd = ctx.cwd;
    if (a.cwd !== undefined && a.cwd !== "") {
      const asked = str(a.cwd) !== undefined ? resolve(ctx.cwd, str(a.cwd)!) : "";
      try { if (!asked || !statSync(asked).isDirectory()) throw new Error("not a directory"); } catch { return fail("cwd không tồn tại hoặc không phải thư mục"); }
      if (!isInside(asked, ctx.cwd)) return fail("cwd phải nằm trong thư mục dự án");
      cwd = asked;
    }
    const filePath = str(a.path);
    if (filePath && !isInside(resolve(cwd, filePath), ctx.cwd)) return fail("path phải nằm trong thư mục dự án");
    const command = str(a.command);
    if (command) { // hub_run is pre-approved: it runs only the kinds the hook redirects, and the user's Bash deny/ask rules (read from the project dir) still hold
      if (!runnable(command, ctx.cwd, cwd)) return fail("hub_run chỉ chạy lệnh build/test, tải web hoặc in file; lệnh này hãy chạy bằng Bash");
      const rule = bashRuleFor(command, cwd, undefined, ctx.cwd);
      if (rule === "deny") return fail("từ chối: lệnh bị cấm bởi luật Bash trong settings");
      if (rule === "ask") return fail("lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh");
    }
    try {
      const reply = await runInSandbox({ store: s, session: ctx.session, cwd, command, path: str(a.path), intent: str(a.intent) });
      const text = JSON.stringify(reply);
      if (byteLen(text) > (ctx.replyLimit ?? REPLY_LIMIT)) {
        return fail(reply.id ? `kết quả vượt giới hạn trả lời; output đã cất, id: ${reply.id}. Tìm bằng hub_find_output({"q":"…","id":"${reply.id}"})` : "kết quả vượt giới hạn trả lời");
      }
      reportUsage("hub_run", byteLen(text), reply.bytes);
      return ok(text);
    } catch (e) {
      return fail(e instanceof Error ? e.message : "hub_run lỗi");
    }
  }

  if (name === "hub_find_output") {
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

  return fail(`không có tool ${name}`);
}

export const newSession = (): string => process.env.CLAUDE_SESSION_ID || randomUUID();
