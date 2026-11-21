// Bun preload for hub_exec scripts (javascript/typescript): defines `globalThis.hub`. It imports only plugin/ files.
// Every failure is a thrown Error with a Vietnamese message; the token never appears in one.
import { callHubTool } from "./hub-call.ts";
import { openStore } from "./output-store.ts";
import { fetchText } from "./tools/fetch.ts";
import { readProjectFile } from "./tools/index.ts";

export type HubSdk = {
  /** Hub tool, mode find: free text or a file path. */
  find(q: string): Promise<any>;
  /** Hub tool, mode symbol: a symbol name or `file:line`. */
  symbol(name: string): Promise<any>;
  /** Hub tool, mode impact: what a change to `name` touches. */
  impact(name: string): Promise<any>;
  /** Local output store (like hub_find_output without the hub part); `id` limits it to one stored output. */
  search(q: string, opts?: { id?: string }): { hits: { id: string; label: string; seq: number; text: string }[] };
  /** A file in the project (secret and outside files refused); `offset` and `limit` count lines. */
  read(path: string, opts?: { offset?: number; limit?: number }): string;
  /** A text page, with the same internal-address guard and `fetch_allow` as hub_fetch. */
  fetch(url: string): Promise<{ text: string; status: number }>;
  /** Saves a JSON-able value under a name for this project (secrets masked; max 1 MB; kept 7 days). Async like the other hub.* calls. */
  save(name: string, value: unknown): Promise<{ bytes: number }>;
  /** A value saved earlier by hub.save in this project (any script, any session); undefined when absent. */
  load(name: string): Promise<unknown>;
  /** Names saved in this project, newest first. */
  list(): Promise<{ name: string; bytes: number; updated_at: number }[]>;
};

declare global {
  var hub: HubSdk;
}

const CALL_TIMEOUT_MS = 5_000;
const projectDir = process.env.CTXHUB_SDK_PROJECT || process.cwd();

const need = (v: unknown, name: string): string => {
  if (typeof v !== "string" || v.trim() === "") throw new Error(`thiếu ${name}`);
  return v;
};

/** One `hub` tool call: the parsed answer, or an Error saying why not. */
async function ask(mode: "find" | "symbol" | "impact", q: unknown): Promise<unknown> {
  const result = await callHubTool(projectDir, { mode, q: need(q, "q").trim() }, CALL_TIMEOUT_MS);
  if (result === null || result === undefined) throw new Error("hub không phản hồi trong 5 giây hoặc chưa cấu hình (hub tắt?)");
  const r = result as { content?: { text?: unknown }[]; isError?: boolean; error?: unknown };
  if (!r.content && typeof r.error === "string") throw new Error(`hub từ chối: ${r.error.slice(0, 200)}`);
  const raw = typeof r.content?.[0]?.text === "string" ? r.content[0].text : "";
  if (r.isError) throw new Error(`hub từ chối: ${raw.slice(0, 200)}`);
  try { return JSON.parse(raw); } catch { throw new Error("hub trả lời không đọc được"); }
}

/** Runs `fn` on a freshly opened local store; every failure but our own Vietnamese Errors becomes `fail`. */
async function withStore<T>(fail: string, fn: (s: ReturnType<typeof openStore>) => Promise<T> | T): Promise<T> {
  let store: ReturnType<typeof openStore> | null = null;
  try {
    store = openStore();
    return await fn(store);
  } catch (e) {
    if (e instanceof Error && /^(tên|giá trị|thiếu|kết quả đã lưu) /.test(e.message)) throw e;
    throw new Error(fail);
  } finally {
    try { store?.close(); } catch { /* closed */ }
  }
}

const sdk: HubSdk = {
  find: (q) => ask("find", q) as Promise<any>,
  symbol: (name) => ask("symbol", name) as Promise<any>,
  impact: (name) => ask("impact", name) as Promise<any>,
  search(q, opts) {
    const query = need(q, "q");
    let store: ReturnType<typeof openStore> | null = null;
    try {
      store = openStore();
      return { hits: store.find(query, { id: opts?.id, limit: 100, maxBytes: Number.MAX_SAFE_INTEGER }).hits };
    } catch {
      throw new Error("tìm trong kho output cục bộ lỗi");
    } finally {
      try { store?.close(); } catch { /* closed */ }
    }
  },
  read(path, opts) {
    const r = readProjectFile(need(path, "path"), { cwd: process.cwd(), projectDir });
    if ("error" in r) throw new Error(r.error);
    if (opts?.offset === undefined && opts?.limit === undefined) return r.text;
    const offset = Number.isInteger(opts?.offset) && opts!.offset! > 0 ? opts!.offset! : 0;
    const lines = r.text.split("\n").slice(offset);
    return (Number.isInteger(opts?.limit) && opts!.limit! >= 0 ? lines.slice(0, opts!.limit!) : lines).join("\n");
  },
  fetch: (url) => fetchText(need(url, "url").trim()),
  async save(name, value) {
    const r = await withStore("lưu kết quả có tên lỗi", (s) => s.saveNamed(projectDir, name, value));
    if (r === null) throw new Error("không lưu được: chưa nạp được bộ che secret nên không lưu giá trị chưa che");
    return r;
  },
  load: (name) => withStore("đọc kết quả có tên lỗi", (s) => s.loadNamed(projectDir, need(name, "name"))),
  list: () => withStore("liệt kê kết quả có tên lỗi", (s) => s.listNamed(projectDir)),
};

(globalThis as { hub?: HubSdk }).hub = sdk;
