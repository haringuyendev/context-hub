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

/**
 * Makes the reply fit without ever failing after commands ran: trim the longest hit text, drop hits, then shrink
 * labels and queries (longest first), then drop ids, and as a last resort drop the query results.
 */
function fit(reply: Reply, limit: number): void {
  const size = () => byteLen(JSON.stringify(reply));
  const hitList = () => reply.results.flatMap((r) => r.hits);
  const longestOf = <T>(items: T[], get: (t: T) => string): T | undefined => items.reduce<T | undefined>((m, t) => (!m || get(t).length > get(m).length ? t : m), undefined);
  while (size() > limit) {
    const hit = longestOf(hitList(), (h) => h.text);
    if (hit && hit.text.length > 0) { hit.text = cut(hit.text, Math.floor(hit.text.length * 0.8)); continue; }
    const last = [...reply.results].reverse().find((r) => r.hits.length > 0);
    if (last) { last.hits.pop(); continue; }
    const rows = longestOf(reply.commands, (c) => c.label);
    const qs = longestOf(reply.results, (r) => r.query);
    const widest = rows && qs ? (qs.query.length > rows.label.length ? "q" : "c") : rows ? "c" : "q";
    if (widest === "c" && rows && rows.label.length > 0) { rows.label = cut(rows.label, Math.floor(rows.label.length / 2)); continue; }
    if (widest === "q" && qs && qs.query.length > 0) { qs.query = cut(qs.query, Math.floor(qs.query.length / 2)); continue; }
    const withId = reply.commands.find((c) => c.id !== undefined);
    if (withId) { delete withId.id; continue; }
    if (reply.results.length > 0) { reply.results = []; continue; }
    return;
  }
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
    fit(reply, limit);
    const text = JSON.stringify(reply);
    reportUsage("hub_batch", byteLen(text), source);
    try { s.recordUsage({ session: ctx.session, tool: "hub_batch", served: byteLen(text), source }); } catch { /* best effort */ }
    return ok(text);
  } catch (e) {
    return fail(e instanceof Error ? e.message : "hub_batch lỗi");
  }
}
