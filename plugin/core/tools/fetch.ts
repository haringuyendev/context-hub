import { lookup } from "node:dns/promises";
import { isIP } from "node:net";
import type { ToolCtx } from "../local-tools.ts";
import { readConfig } from "../config.ts";
import { reportUsage } from "../usage.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./result.ts";

export const FETCH_MAX_BYTES = 5 * 1024 * 1024;
const FETCH_TIMEOUT_MS = 15_000;
const MAX_REDIRECTS = 5;
const LABEL_SHOWN = 200;

export type FetchDeps = {
  fetch?: typeof fetch;
  resolve?: (host: string) => Promise<string[]>;
  timeoutMs?: number;
};

const v4 = (ip: string): number[] | null => {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(ip);
  if (!m) return null;
  const p = m.slice(1).map(Number);
  return p.every((n) => n <= 255) ? p : null;
};

function blockedV4(p: number[]): boolean {
  const [a, b] = p as [number, number];
  return (
    a === 0 || a === 10 || a === 127 || a >= 224 || // this-net, RFC1918, loopback, multicast/reserved
    (a === 100 && b >= 64 && b <= 127) || // CGNAT
    (a === 169 && b === 254) || // link-local, cloud metadata
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 192 && b === 0 && p[2] === 0) // IETF protocol assignments
  );
}

/** Eight 16-bit groups of an IPv6 text, or null when it is not valid. A dotted IPv4 tail is folded into two groups. */
function groupsV6(text: string): number[] | null {
  let ip = text.split("%")[0]!;
  const tail = /(\d+\.\d+\.\d+\.\d+)$/.exec(ip);
  if (tail) {
    const q = v4(tail[1]!);
    if (!q) return null;
    ip = ip.slice(0, -tail[1]!.length) + ((q[0]! << 8) | q[1]!).toString(16) + ":" + ((q[2]! << 8) | q[3]!).toString(16);
  }
  const halves = ip.split("::");
  if (halves.length > 2) return null;
  const parse = (s: string): number[] | null => {
    if (s === "") return [];
    const out: number[] = [];
    for (const g of s.split(":")) {
      if (!/^[0-9a-f]{1,4}$/i.test(g)) return null;
      out.push(parseInt(g, 16));
    }
    return out;
  };
  const head = parse(halves[0]!);
  const rest = halves.length === 2 ? parse(halves[1]!) : [];
  if (!head || !rest) return null;
  if (halves.length === 1) return head.length === 8 ? head : null;
  const fill = 8 - head.length - rest.length;
  return fill < 1 ? null : [...head, ...new Array<number>(fill).fill(0), ...rest];
}

/** True for addresses a fetch must not reach: loopback, link-local, private, ULA, multicast, IPv4-mapped, unspecified, and anything that does not parse. */
export function isBlockedAddress(ip: string): boolean {
  const addr = ip.trim().replace(/^\[|\]$/g, "");
  const four = v4(addr);
  if (four) return blockedV4(four);
  if (!addr.includes(":")) return true;
  const g = groupsV6(addr);
  if (!g) return true;
  const first = g[0]!;
  if (g.slice(0, 5).every((x) => x === 0) && g[5] === 0xffff) return true; // ::ffff:0:0/96 (IPv4-mapped)
  if (g.slice(0, 6).every((x) => x === 0)) return true; // ::, ::1 and IPv4-compatible
  if (first === 0x64 && g[1] === 0xff9b && g.slice(2, 6).every((x) => x === 0)) return blockedV4([g[6]! >> 8, g[6]! & 255, g[7]! >> 8, g[7]! & 255]); // NAT64
  return (first & 0xfe00) === 0xfc00 || (first & 0xffc0) === 0xfe80 || (first & 0xff00) === 0xff00;
}

const defaultResolve = async (host: string): Promise<string[]> => (await lookup(host, { all: true })).map((a) => a.address);

const mediaType = (header: string | null): string => (header ?? "").split(";")[0]!.trim().toLowerCase();
const isTextType = (t: string): boolean =>
  t.startsWith("text/") || t === "application/json" || t === "application/xml" || t.endsWith("+json") || t.endsWith("+xml");
const isHtml = (t: string): boolean => t === "text/html" || t === "application/xhtml+xml";

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

/** Page text without script/style blocks, comments and tags. */
export function htmlToText(html: string): string {
  return html
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/<(script|style)\b[\s\S]*?<\/\1\s*>/gi, " ")
    .replace(/<\/?(p|div|br|li|tr|h[1-6]|section|article|header|footer|table|ul|ol|pre)\b[^>]*>/gi, "\n")
    .replace(/<[^>]*>/g, "")
    .replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (m, e: string) => {
      if (e[0] === "#") {
        const n = e[1]!.toLowerCase() === "x" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
        return Number.isFinite(n) && n > 0 && n < 0x110000 ? String.fromCodePoint(n) : " ";
      }
      return ENTITIES[e.toLowerCase()] ?? m;
    })
    .replace(/[ \t\f\v ]+/g, " ")
    .replace(/ *\n */g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** Reads a body up to FETCH_MAX_BYTES; null when it is bigger. */
async function readBody(res: Response): Promise<Uint8Array | null> {
  const declared = Number(res.headers.get("content-length"));
  if (Number.isFinite(declared) && declared > FETCH_MAX_BYTES) { try { await res.body?.cancel(); } catch { /* closed */ } return null; }
  if (!res.body) return new Uint8Array(0);
  const reader = res.body.getReader();
  const parts: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > FETCH_MAX_BYTES) { try { await reader.cancel(); } catch { /* closed */ } return null; }
    parts.push(value);
  }
  return Buffer.concat(parts);
}

/** A refusal with its final Vietnamese text (as opposed to a network error, which gets a prefix). */
class Refusal extends Error {}
const refuse = (m: string): never => { throw new Refusal(m); };

/**
 * Downloads a text page under the SSRF guard (internal addresses, `fetch_allow`, redirects re-checked) and returns its text
 * (HTML reduced to page text) and status. Throws Error with a Vietnamese message; never stores anything.
 */
export async function fetchText(asked: string, deps: FetchDeps = {}): Promise<{ text: string; status: number }> {
  let url: URL;
  try { url = new URL(asked); } catch { throw new Error("url không hợp lệ"); }
  const doFetch = deps.fetch ?? fetch;
  const resolveHost = deps.resolve ?? defaultResolve;
  const allow = new Set(readConfig()?.fetch_allow ?? []);
  const ac = new AbortController();
  const timer = setTimeout(() => ac.abort(), deps.timeoutMs ?? FETCH_TIMEOUT_MS);
  try {
    let res: Response | null = null;
    for (let hop = 0; hop <= MAX_REDIRECTS; hop++) {
      if (url.protocol !== "http:" && url.protocol !== "https:") refuse("chỉ nhận http hoặc https");
      if (url.username || url.password) refuse("url không được chứa tài khoản");
      const host = url.hostname.replace(/^\[|\]$/g, "").toLowerCase();
      if (!allow.has(host)) {
        const addrs = isIP(host) ? [host] : await resolveHost(host);
        if (addrs.length === 0 || addrs.some(isBlockedAddress)) refuse("từ chối: địa chỉ nội bộ; thêm host vào fetch_allow trong config nếu cần");
      }
      res = await doFetch(url.toString(), { redirect: "manual", signal: ac.signal, headers: { accept: "text/*, application/json, application/xml", "user-agent": "ctxhub-plugin" } });
      const next = res.status >= 300 && res.status < 400 ? res.headers.get("location") : null;
      if (!next) break;
      try { await res.body?.cancel(); } catch { /* closed */ }
      if (hop === MAX_REDIRECTS) refuse("quá 5 lần chuyển hướng");
      try { url = new URL(next, url); } catch { refuse("chuyển hướng tới url không hợp lệ"); }
    }
    if (!res) return refuse("không tải được");
    if (res.status >= 400) { try { await res.body?.cancel(); } catch { /* closed */ } refuse(`máy chủ trả HTTP ${res.status}`); }
    const type = mediaType(res.headers.get("content-type"));
    if (!isTextType(type)) { try { await res.body?.cancel(); } catch { /* closed */ } refuse(`loại nội dung không nhận: ${type || "không rõ"}`); }
    const body = await readBody(res);
    if (!body) return refuse("trang lớn hơn 5 MB");
    const raw = new TextDecoder("utf-8").decode(body);
    const content = isHtml(type) ? htmlToText(raw) : raw;
    if (content.trim() === "") refuse("trang không có nội dung chữ");
    return { text: content, status: res.status };
  } catch (e) {
    if (e instanceof Refusal) throw new Error(e.message);
    throw new Error(ac.signal.aborted ? "quá 15 giây, đã hủy" : e instanceof Error ? `tải lỗi: ${e.message}` : "hub_fetch lỗi");
  } finally {
    clearTimeout(timer);
  }
}

export async function fetchTool(args: { url: string; label?: string }, ctx: ToolCtx, deps: FetchDeps = {}): Promise<ToolResult> {
  const asked = str(args.url)?.trim();
  if (!asked) return fail("thiếu url");
  let page: { text: string; status: number };
  try { page = await fetchText(asked, deps); } catch (e) { return fail(e instanceof Error ? e.message : "hub_fetch lỗi"); }
  const content = page.text;
  try {
    const s = ctx.store();
    if (!s) return fail("không mở được kho output cục bộ");
    const label = str(args.label)?.trim() || asked;
    const put = await s.put({ session: ctx.session, label, text: content, kind: "url" });
    if (!put) return fail("không cất được: bộ che secret chưa sẵn sàng");
    const bytes = byteLen(content);
    const reply = JSON.stringify({ id: put.id, label: [...label].slice(0, LABEL_SHOWN).join(""), chunks: put.chunks, bytes, status: page.status });
    reportUsage("hub_fetch", byteLen(reply), bytes);
    try { s.recordUsage({ session: ctx.session, tool: "hub_fetch", served: byteLen(reply), source: bytes }); } catch { /* best effort */ }
    return ok(reply);
  } catch (e) {
    return fail(e instanceof Error ? `tải lỗi: ${e.message}` : "hub_fetch lỗi");
  }
}
