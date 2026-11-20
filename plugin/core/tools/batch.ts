import type { ToolCtx } from "../local-tools.ts";
import { runScript } from "../script-run.ts";
import { reportUsage } from "../usage.ts";
import { checkShell, resolveCwd } from "./exec.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./result.ts";

const REPLY_LIMIT = 4096;
const MAX_COMMANDS = 20;
const MAX_QUERIES = 5;
const HITS_PER_QUERY = 5;
const LABEL_CHARS = 40;
const QUERY_CHARS = 60;

export type BatchArgs = { commands: { label: string; command: string }[]; queries?: string[]; cwd?: string; timeout_ms?: number };
type Hit = { label: string; text: string };
type Reply = {
  commands: { label: string; exit_code: number; bytes: number; id?: string }[];
  results: { query: string; hits: Hit[] }[];
};

const clip = (s: string, n: number) => (Array.from(s).length > n ? Array.from(s).slice(0, n).join("") : s);

/** Cuts the text to `n` characters, never leaving half a surrogate pair at the end. */
const cut = (s: string, n: number) => {
  const t = s.slice(0, n);
  return /[\ud800-\udbff]$/.test(t) ? t.slice(0, -1) : t;
};

/** Shrinks hits until the whole reply fits: trim the longest text first, then drop hits from the last query. */
function fit(reply: Reply, limit: number): boolean {
  const size = () => byteLen(JSON.stringify(reply));
  while (size() > limit) {
    let longest: Hit | undefined;
    for (const r of reply.results) for (const h of r.hits) if (!longest || h.text.length > longest.text.length) longest = h;
    if (longest && longest.text.length > 0) {
      longest.text = cut(longest.text, Math.floor(longest.text.length * 0.8));
      continue;
    }
    const last = [...reply.results].reverse().find((r) => r.hits.length > 0);
    if (!last) return false;
    last.hits.pop();
  }
  return true;
}

export async function batchTool(args: BatchArgs, ctx: ToolCtx): Promise<ToolResult> {
  const commands = args.commands;
  if (!Array.isArray(commands) || commands.length === 0) return fail("thiếu commands");
  if (commands.length > MAX_COMMANDS) return fail(`tối đa ${MAX_COMMANDS} lệnh mỗi lần`);
  for (const [i, c] of commands.entries()) {
    const label = c && str(c.label);
    const command = c && str(c.command);
    if (!label || !command || command.trim() === "") return fail(`lệnh thứ ${i + 1} thiếu label hoặc command`);
  }
  let queries: string[] = [];
  if (args.queries !== undefined) {
    if (!Array.isArray(args.queries) || args.queries.some((q) => typeof q !== "string")) return fail("queries phải là mảng chuỗi");
    queries = args.queries.filter((q) => q.trim() !== "").slice(0, MAX_QUERIES);
  }

  const dir = resolveCwd(args.cwd, ctx);
  if (typeof dir !== "string") return fail(dir.error);
  for (const c of commands) {
    const refusal = checkShell(c.command, ctx);
    if (refusal) return fail(`lệnh "${clip(c.label, LABEL_CHARS)}" bị dừng, chưa chạy lệnh nào. ${refusal}`);
  }
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");

  const limit = Math.min(ctx.replyLimit ?? REPLY_LIMIT, REPLY_LIMIT);
  const timeoutMs = typeof args.timeout_ms === "number" ? args.timeout_ms : undefined;
  try {
    const reply: Reply = { commands: [], results: [] };
    const ids: string[] = [];
    let source = 0;
    for (const c of commands) {
      const r = await runScript({ language: "shell", code: c.command, cwd: dir, timeoutMs });
      const bytes = byteLen(r.output);
      source += bytes;
      const put = await s.put({ session: ctx.session, label: c.label, text: r.output, kind: "batch" });
      const row: Reply["commands"][number] = { label: clip(c.label, LABEL_CHARS), exit_code: r.exit_code, bytes };
      if (put) { row.id = put.id; ids.push(put.id); }
      reply.commands.push(row);
    }
    if (queries.length > 0 && ids.length > 0) {
      const base = byteLen(JSON.stringify({ ...reply, results: queries.map((q) => ({ query: clip(q, QUERY_CHARS), hits: [] })) }));
      const room = Math.max(0, Math.floor((limit - base) / queries.length) - 48);
      for (const q of queries) {
        let hits: Hit[] = [];
        try { hits = s.find(q, { ids, maxBytes: Math.max(room, 64), limit: HITS_PER_QUERY }).hits.map((h) => ({ label: clip(h.label, LABEL_CHARS), text: h.text })); } catch { /* no answer for this query */ }
        reply.results.push({ query: clip(q, QUERY_CHARS), hits });
      }
    } else {
      reply.results = queries.map((q) => ({ query: clip(q, QUERY_CHARS), hits: [] }));
    }
    if (!fit(reply, limit)) return fail(`kết quả vượt giới hạn trả lời; output đã cất, tìm bằng hub_find_output({"q":"…","id":"${ids[0] ?? ""}"})`);
    const text = JSON.stringify(reply);
    reportUsage("hub_batch", byteLen(text), source);
    try { s.recordUsage({ session: ctx.session, tool: "hub_batch", served: byteLen(text), source }); } catch { /* best effort */ }
    return ok(text);
  } catch (e) {
    return fail(e instanceof Error ? e.message : "hub_batch lỗi");
  }
}
