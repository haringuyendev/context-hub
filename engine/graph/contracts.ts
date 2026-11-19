import type { ParseResult } from "../csharp.ts";
import type { TsParseResult } from "../typescript.ts";
import { lineAt, normalizeRoute } from "./route-path.ts";
import type { GContract, GRoute, GSymbol } from "./types.ts";

export type ContractCtx = {
  routes: GRoute[];
  symbols: GSymbol[];
  parsed: Map<string, ParseResult | TsParseResult>;
  read: (file: string) => string;
};

// A bare `fetch(` or window/globalThis/self.fetch; any other receiver (cache.fetch) is not HTTP.
const TS_CALL = /(?:(?<![\w$.])(fetch)|\b(?:window|globalThis|self)\s*\.\s*(fetch)|\baxios\s*\.\s*(get|post|put|patch|delete|head))\s*(?:<[^>(]*>)?\s*\(/g;
const CS_CALL = /\.\s*(Get|Post|Put|Patch|Delete)(?:String|FromJson|AsJson|ByteArray|Stream)?Async\s*(?:<[^>(]*>)?\s*\(/g;
const TS_CONST = /\bconst\s+([A-Za-z_$][\w$]*)\s*(?::\s*string\s*)?=\s*(["'`])((?:\\.|(?!\2)[^\\])*)\2\s*(?:as\s+const\s*)?[;\n]/g;
const CS_CONST = /\b(?:const|static\s+readonly)\s+string\s+([A-Za-z_]\w*)\s*=\s*(\$?@?"(?:[^"\\]|\\.)*")\s*;/g;

/** The text with // and block comments blanked out (strings kept, newlines kept so line numbers hold). */
function blankComments(text: string, csharp: boolean): string {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]!;
    const next = text[i + 1];
    if (ch === "/" && next === "/") {
      while (i < text.length && text[i] !== "\n") i++;
      out += "\n";
    } else if (ch === "/" && next === "*") {
      const stop = text.indexOf("*/", i + 2);
      const end = stop < 0 ? text.length : stop + 2;
      out += text.slice(i, end).replace(/[^\n]/g, " ");
      i = end - 1;
    } else if (ch === '"' || ch === "'" || ch === "`") {
      const verbatim = csharp && ch === '"' && text[i - 1] === "@";
      let j = i + 1;
      for (; j < text.length && text[j] !== ch; j++) {
        if (verbatim && text[j] === '"' && text[j + 1] === '"') j++;
        else if (!verbatim && text[j] === "\\") j++;
        else if (ch !== "`" && text[j] === "\n") break;
      }
      out += text.slice(i, j + 1);
      i = j;
    } else out += ch;
  }
  return out;
}

/** Index of the character that ends the first argument (top-level `,` or the closing `)`), string aware. */
function argEnd(text: string, from: number): { end: number; close: number } {
  let depth = 0;
  let end = -1;
  for (let i = from; i < text.length; i++) {
    const ch = text[i]!;
    if (ch === '"' || ch === "'" || ch === "`") {
      for (i++; i < text.length && text[i] !== ch; i++) if (text[i] === "\\") i++;
      continue;
    }
    if ("([{".includes(ch)) depth++;
    else if (")]}".includes(ch)) {
      if (depth === 0) return { end: end < 0 ? i : end, close: i };
      depth--;
    } else if (ch === "," && depth === 0 && end < 0) end = i;
  }
  return { end: end < 0 ? text.length : end, close: text.length };
}

function splitTopLevel(expr: string, sep: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < expr.length; i++) {
    const ch = expr[i]!;
    if (ch === '"' || ch === "'" || ch === "`") {
      for (i++; i < expr.length && expr[i] !== ch; i++) if (expr[i] === "\\") i++;
      continue;
    }
    if ("([{".includes(ch)) depth++;
    else if (")]}".includes(ch)) depth--;
    else if (ch === sep && depth === 0) {
      out.push(expr.slice(start, i));
      start = i + 1;
    }
  }
  out.push(expr.slice(start));
  return out;
}

const UNKNOWN = Symbol("unknown");
type Part = string | typeof UNKNOWN;

/** Value of a string literal operand; `${x}` / `{x}` placeholders are resolved from constants or become UNKNOWN markers. */
function literal(raw: string, interpolated: boolean, consts: Map<string, string>): Part[] {
  if (!interpolated) return [raw];
  const parts: Part[] = [];
  let last = 0;
  const re = /\$?\{([^{}]*)\}/g;
  for (let m = re.exec(raw); m; m = re.exec(raw)) {
    if (m.index > last) parts.push(raw.slice(last, m.index));
    const inner = m[1]!.trim();
    const name = /^[A-Za-z_$][\w$]*(?:\s*\.\s*[A-Za-z_$][\w$]*)*$/.test(inner) ? inner.split(".").pop()!.trim() : undefined;
    const known = name ? consts.get(name) : undefined;
    parts.push(known !== undefined && !/^(?:process|import)\./.test(inner) ? known : UNKNOWN);
    last = m.index + m[0].length;
  }
  if (last < raw.length) parts.push(raw.slice(last));
  return parts;
}

function operand(expr: string, consts: Map<string, string>, csharp: boolean): Part[] {
  const t = expr.trim().replace(/^\(\s*|\s*\)$/g, "").trim();
  const lit = /^([$@]*)(["'`])((?:\\.|(?!\2)[^\\])*)\2$/s.exec(t);
  if (lit) {
    const interpolated = csharp ? lit[1]!.includes("$") : lit[2] === "`";
    return literal(lit[3]!, interpolated, consts);
  }
  if (/^[A-Za-z_$][\w$]*(?:\s*\.\s*[A-Za-z_$][\w$]*)*$/.test(t) && !/^(?:process|import)\b/.test(t)) {
    const known = consts.get(t.split(".").pop()!.trim());
    if (known !== undefined) return [known];
  }
  return [UNKNOWN];
}

/** The path a URL expression denotes, or undefined when it is not (only) built from constants. */
function evalUrl(expr: string, consts: Map<string, string>, csharp: boolean): string | undefined {
  const pieces = splitTopLevel(expr, "+").flatMap((p) => operand(p, consts, csharp));
  // An unknown value at the start means the base address is configuration; later unknowns are path parameters.
  if (pieces.length === 0 || pieces[0] === UNKNOWN) return undefined;
  let url = pieces.map((p) => (p === UNKNOWN ? "{}" : p)).join("");
  // A cache key or id such as "user-profile" is not a URL: it must at least contain a slash.
  if (!url.includes("/")) return undefined;
  url = url.replace(/^[a-z][a-z0-9+.-]*:\/\/[^/?#]*/i, "").replace(/[?#].*$/, "");
  if (!/[A-Za-z0-9{}_-]/.test(url) || /^\s*\{\}\s*$/.test(url)) return undefined;
  return normalizeRoute(url);
}

function constsOf(text: string, csharp: boolean): Map<string, string> {
  const consts = new Map<string, string>();
  if (csharp) {
    for (const m of text.matchAll(CS_CONST)) {
      const lit = /^([$@]*)"((?:[^"\\]|\\.)*)"$/.exec(m[2]!);
      if (!lit) continue;
      const parts = literal(lit[2]!, lit[1]!.includes("$"), consts);
      if (!parts.includes(UNKNOWN)) consts.set(m[1]!, parts.join(""));
    }
  } else {
    for (const m of text.matchAll(TS_CONST)) {
      const parts = literal(m[3]!, m[2] === "`", consts);
      if (!parts.includes(UNKNOWN)) consts.set(m[1]!, parts.join(""));
    }
  }
  return consts;
}

function enclosing(symbols: GSymbol[], line: number): GSymbol | undefined {
  let best: GSymbol | undefined;
  for (const s of symbols) {
    if (line < s.line || line > s.end_line) continue;
    const callable = s.kind === "method" || s.kind === "function";
    const bestCallable = best && (best.kind === "method" || best.kind === "function");
    if (!best || (callable && !bestCallable) || (callable === bestCallable && s.end_line - s.line < best.end_line - best.line)) best = s;
  }
  return best;
}

/** HTTP verb of a fetch call from its options argument; undefined when it cannot be known statically. */
function fetchVerb(options: string, present: boolean): string | undefined {
  if (!present || options.trim() === "") return "GET";
  const body = options.trim();
  if (!body.startsWith("{") || /\.\.\./.test(body)) return undefined;
  const literal = /[{,]\s*method\s*:\s*(["'`])(\w+)\1/.exec(body);
  if (literal) return literal[2]!.toUpperCase();
  if (/[{,]\s*method\s*[:,}]/.test(body)) return undefined;
  return "GET";
}

/** Provider contracts (every route) and consumer contracts (HTTP calls whose URL is built from constants) of one repo. */
export function extractContracts(ctx: ContractCtx): GContract[] {
  const out: GContract[] = ctx.routes.map((r) => ({ role: "provider", verb: r.verb, path: r.path, symbol: r.handler }));
  const byFile = new Map<string, GSymbol[]>();
  for (const s of ctx.symbols) (byFile.get(s.file) ?? byFile.set(s.file, []).get(s.file)!).push(s);
  const seen = new Set<string>();
  for (const file of [...ctx.parsed.keys()].sort()) {
    const csharp = file.endsWith(".cs");
    const text = blankComments(ctx.read(file), csharp);
    const consts = constsOf(text, csharp);
    const calls = csharp ? CS_CALL : TS_CALL;
    calls.lastIndex = 0;
    for (let m = calls.exec(text); m; m = calls.exec(text)) {
      const start = m.index + m[0].length;
      const { end, close } = argEnd(text, start);
      const path = evalUrl(text.slice(start, end), consts, csharp);
      if (!path) continue;
      let verb: string | undefined;
      if (csharp) verb = m[1]!.toUpperCase();
      else if (m[3]) verb = m[3].toUpperCase();
      else verb = fetchVerb(text.slice(end + 1, close), end < close);
      if (!verb) continue;
      const line = lineAt(text, m.index);
      const symbol = enclosing(byFile.get(file) ?? [], line)?.id ?? file;
      const key = `${verb} ${path} ${symbol}`;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({ role: "consumer", verb, path, symbol });
    }
  }
  return out;
}
