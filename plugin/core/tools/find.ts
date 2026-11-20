import type { StoreHit } from "../output-store.ts";
import type { ToolCtx } from "../local-tools.ts";
import { clipAround } from "../clip-window.ts";
import { reportUsage } from "../usage.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./result.ts";

const REPLY_LIMIT = 4096;
const OUTPUT_BUDGET = 2400; // the store part when a code part sits next to it
const OUTPUT_ONLY_BUDGET = 3900; // the store part alone (a call with `id`)
const CODE_BUDGET = 1600;
const LABEL_CHARS = 120;
const RANKED = 100; // how many store hits are ranked; the cursor is a position in this list
const IDENT = /^[A-Za-z_][\w.]*$/;
const FILE_LINE = /^\S+:\d+$/;
const PATH_IN_TEXT = /[\w@.-]+(?:\/[\w@.-]+)+\.[A-Za-z0-9]{1,6}/g;
const NAME_IN_JSON = /"name":"([^"]{3,80})"/g;

export type FindArgs = { q: string; id?: string; cursor?: string };

const isPathLike = (t: string) => t.includes("/") || /\.[A-Za-z0-9]{1,6}$/.test(t);
const size = (v: unknown) => byteLen(JSON.stringify(v));

/**
 * Newest first as the store gives them; a chunk naming a file or symbol of the code part moves up, and one with
 * `path:line` of such a file moves up further. The sort is stable, so equal scores keep the store's order.
 */
export function rankHits(hits: StoreHit[], terms: string[]): StoreHit[] {
  const score = (h: StoreHit): number => {
    let best = 0;
    for (const t of terms) {
      if (!t) continue;
      if (isPathLike(t) && new RegExp(`${t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}:\\d`).test(h.text)) return 2;
      if (best < 1 && h.text.includes(t)) best = 1;
    }
    return best;
  };
  return hits.map((h, i) => ({ h, i, s: score(h) })).sort((a, b) => b.s - a.s || a.i - b.i).map((x) => x.h);
}

/** Files and symbol names that `q` itself names. */
function termsOfQuery(q: string): string[] {
  return q.split(/\s+/).map((t) => t.replace(/^[("'`]+|[)"'`,;]+$/g, "")).filter((t) => t.length >= 3 && (isPathLike(t) || /[A-Z_]/.test(t.slice(1))));
}

/** Files and symbol names that the code part mentions. */
function termsOfCode(items: unknown[]): string[] {
  const json = JSON.stringify(items);
  return [...new Set([...(json.match(PATH_IN_TEXT) ?? []), ...[...json.matchAll(NAME_IN_JSON)].map((m) => m[1]!)])];
}

/** One item cut to scalar fields with short strings, for an item that alone is over the budget. */
function slim(item: unknown, budget: number): unknown {
  if (item === null || typeof item !== "object") return item;
  for (let cut = 120; cut >= 8; cut = Math.floor(cut / 2)) {
    const flat = Object.fromEntries(Object.entries(item).filter(([, v]) => typeof v !== "object" || v === null).map(([k, v]) => [k, typeof v === "string" ? v.slice(0, cut) : v]));
    if (size({ items: [flat] }) <= budget) return flat;
  }
  return {};
}

function codePart(items: unknown[], reason?: string): { items: unknown[]; reason?: string } {
  const out: unknown[] = [];
  const head = reason === undefined ? {} : { reason };
  for (const item of items) {
    if (size({ ...head, items: [...out, item] }) <= CODE_BUDGET) { out.push(item); continue; }
    if (out.length === 0) out.push(slim(item, CODE_BUDGET - size(head)));
    break;
  }
  return { ...head, items: out };
}

const objs = (v: unknown, type: string): unknown[] => (Array.isArray(v) ? v : []).map((x) => (x !== null && typeof x === "object" ? { type, ...(x as object) } : { type, value: x }));

/** What the hub's `tools/call` result says, as the `code` key. Anything unreadable is a reason, never an exception. */
function codeFrom(result: unknown): { items: unknown[]; reason?: string } | { reason: string } {
  if (result === null || result === undefined) return { reason: "hub không phản hồi trong 1,2 giây hoặc chưa cấu hình" };
  const r = result as { content?: { text?: unknown }[]; isError?: boolean; error?: unknown };
  if (!r.content && typeof r.error === "string") return { reason: `hub từ chối: ${r.error.slice(0, 120)}` };
  const raw = typeof r.content?.[0]?.text === "string" ? r.content[0].text : "";
  if (r.isError) return { reason: `hub từ chối: ${raw.slice(0, 120)}` };
  let body: unknown;
  try { body = JSON.parse(raw); } catch { return { reason: "hub trả lời không đọc được" }; }
  if (body === null || typeof body !== "object" || Array.isArray(body)) return { reason: "hub trả lời không đọc được" };
  const o = body as Record<string, unknown>;
  const reason = typeof o.reason === "string" ? o.reason : undefined;
  if (Array.isArray(o.items)) return o.items.length ? codePart(o.items) : { reason: reason ?? "no_match" };
  if (Array.isArray(o.candidates)) return o.candidates.length ? codePart(objs(o.candidates, "candidate"), reason ?? "ambiguous") : { reason: reason ?? "no_match" };
  if (o.symbol !== null && typeof o.symbol === "object") {
    // symbol first, then callers and callees in turn, so both show before either gets a second entry
    const callers = objs(o.callers, "caller"), callees = objs(o.callees, "callee");
    const mixed: unknown[] = [];
    for (let i = 0; i < Math.max(callers.length, callees.length); i++) { if (i < callers.length) mixed.push(callers[i]); if (i < callees.length) mixed.push(callees[i]); }
    return codePart([...objs([o.symbol], "symbol"), ...objs(o.feature ? [o.feature] : [], "feature"), ...mixed, ...objs(o.notes, "note")]);
  }
  if (reason !== undefined) return { reason };
  const { more: _more, ...rest } = o;
  return codePart([rest]);
}

/** The first hits of `ranked` from `start` that fit `budget` with their cursor; the first one is cut when it alone is too big. */
function page(ranked: StoreHit[], start: number, budget: number, q: string): { hits: StoreHit[]; next?: string } {
  const hits: StoreHit[] = [];
  const wrap = (h: StoreHit[], at: number) => ({ hits: h, ...(at < ranked.length ? { next: String(at) } : {}) });
  let at = start;
  for (; at < ranked.length; at++) {
    const hit = { ...ranked[at]!, label: ranked[at]!.label.slice(0, LABEL_CHARS) };
    if (size(wrap([...hits, hit], at + 1)) <= budget) { hits.push(hit); continue; }
    if (hits.length === 0) {
      const text = clipAround(hit.text, q, budget - size(wrap([{ ...hit, text: "" }], at + 1)), (t) => size(wrap([{ ...hit, text: t }], at + 1)) <= budget);
      hits.push({ ...hit, text });
      at++;
    }
    break;
  }
  return wrap(hits, at);
}

/** Store hits (ranked by what the hub says about the code) and the hub's own answer, in one reply. */
export async function findTool(args: FindArgs, ctx: ToolCtx): Promise<ToolResult> {
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");
  const q = str(args.q);
  if (q === undefined || q.trim() === "") return fail("thiếu q");
  const id = str(args.id);
  const limit = ctx.replyLimit ?? REPLY_LIMIT;
  try {
    // the hub call starts first and runs while the store answers
    const asking = id !== undefined || !ctx.callHub
      ? null
      : ctx.callHub({ mode: (IDENT.test(q.trim()) && /[A-Z_.]/.test(q)) || FILE_LINE.test(q.trim()) ? "symbol" : "find", q: q.trim() }).catch(() => null);
    const { hits } = s.find(q, { id, limit: RANKED, maxBytes: Number.MAX_SAFE_INTEGER });
    const code = id !== undefined ? undefined : codeFrom(asking ? await asking : null);
    const terms = [...termsOfQuery(q), ...("items" in (code ?? {}) ? termsOfCode((code as { items: unknown[] }).items) : [])];
    const ranked = rankHits(hits, terms);
    const cursor = Number(str(args.cursor));
    const start = Number.isInteger(cursor) && cursor > 0 ? cursor : 0;
    const output = page(ranked, start, code ? OUTPUT_BUDGET : OUTPUT_ONLY_BUDGET, q);
    const reply = JSON.stringify(code ? { output, code } : { output });
    if (byteLen(reply) > limit) return fail("kết quả vượt giới hạn trả lời");
    const source = output.hits.reduce((n, h) => n + byteLen(h.text), 0);
    reportUsage("hub_find_output", byteLen(reply), source);
    try { s.recordUsage({ session: ctx.session, tool: "hub_find_output", served: byteLen(reply), source }); } catch { /* best effort */ }
    return ok(reply);
  } catch {
    return fail("tìm trong kho output lỗi");
  }
}
