// Pre-tool decision for the output sandbox: pure, fast (statSync + 512 bytes), and on any doubt returns null (let it run).
import { closeSync, openSync, readSync, statSync } from "node:fs";
import { extname, isAbsolute, resolve, sep } from "node:path";
import { bashRuleFor } from "./bash-rules";
import { realPath } from "./repo";
import { isRaw } from "./sandbox-config";

export const READ_BLOCK_BYTES = 16_384;
export const RUN_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_run";
export const FIND_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_find_output";

export type Kind = "fetch" | "http" | "build" | "read" | "dump";
export type Decision = { reason: string; kind: Kind } | null;

const MAX_REASON_BYTES = 600;
const SKIP_EXT = new Set(["png", "jpg", "jpeg", "gif", "webp", "pdf", "ipynb"]);
const SOURCE_EXT = new Set(["cs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "rs", "java", "kt", "swift", "sql", "css", "scss", "html", "vue", "svelte"]);
const BUILD = /^(bun (test|run (test|build))|npm (test|run (test|build))|pnpm (test|build)|yarn (test|build)|npx tsc|bunx tsc|tsc|dotnet (build|test)|cargo (build|test)|go (test|build)|mvn|gradle)(\s|$)/;
const INFO_FLAGS = new Set(["--version", "-v", "--help", "-h"]);
const LIMITER_VERBS = new Set(["head", "tail", "grep", "wc", "rg"]);

function reasonFor(why: string, args: Record<string, string>, cwd: string): string | null {
  const reason = `${why}\nGọi thay: ${RUN_TOOL}(${JSON.stringify({ ...args, cwd, intent: "<điều cần tìm>" })})\nCần xem đầy đủ: thêm tiền tố CTXHUB_RAW=1`;
  return Buffer.byteLength(reason) <= MAX_REASON_BYTES ? reason : null;
}

function decision(kind: Kind, why: string, args: Record<string, string>, cwd: string): Decision {
  const reason = reasonFor(why, args, cwd);
  return reason ? { kind, reason } : null;
}

/** The command with quoted text blanked out. Null on unclosed quotes, heredocs or substitutions. */
function maskOf(command: string): string | null {
  let masked = "";
  let quote = "";
  for (let i = 0; i < command.length; i++) {
    const c = command[i];
    if (quote) {
      if (c === quote) quote = "";
      else if (c === "\\" && quote === '"') { masked += "  "; i++; continue; }
      masked += " ";
    } else if (c === "'" || c === '"') { quote = c; masked += c; }
    else if (c === "\\") { masked += "  "; i++; }
    else masked += c;
  }
  if (quote) return null;
  if (masked.includes("<<") || masked.includes("`") || masked.includes("$(")) return null;
  return masked;
}

/** Splits on && || ; | and newlines outside quotes. Returns null on unclosed quotes, heredocs or substitutions. */
function splitCommand(command: string): string[] | null {
  const masked = maskOf(command);
  if (masked === null) return null;
  const parts: string[] = [];
  let start = 0;
  const sep = /&&|\|\||;|\||\n/g;
  for (let m = sep.exec(masked); m; m = sep.exec(masked)) {
    parts.push(command.slice(start, m.index));
    start = m.index + m[0].length;
  }
  parts.push(command.slice(start));
  return parts.map((p) => p.trim()).filter(Boolean);
}

function words(segment: string): string[] {
  const out = segment.match(/"[^"]*"|'[^']*'|\S+/g) ?? [];
  const stripped = out.map((w) => w.replace(/^(["'])(.*)\1$/, "$2"));
  while (stripped.length && /^[A-Za-z_][A-Za-z0-9_]*=/.test(stripped[0])) stripped.shift();
  return stripped;
}

function redirectsToFile(segment: string): boolean {
  const bare = segment.replace(/"[^"]*"|'[^']*'/g, " ");
  return /(^|[^0-9&>])>>?\s*[^&\s]/.test(bare) || /[0-9]>>?\s*[^&\s]/.test(bare);
}

function limits(segment: string): boolean {
  return LIMITER_VERBS.has(words(segment)[0] ?? "") || redirectsToFile(segment);
}

function bigFile(path: string, cwd: string): string | null {
  try {
    const abs = isAbsolute(path) ? path : resolve(cwd, path);
    const st = statSync(abs);
    return st.isFile() && st.size > READ_BLOCK_BYTES ? abs : null;
  } catch { return null; }
}

function hasNul(path: string): boolean {
  let fd = -1;
  try {
    fd = openSync(path, "r");
    const buf = Buffer.alloc(512);
    const n = readSync(fd, buf, 0, 512, 0);
    return buf.subarray(0, n).includes(0);
  } catch { return true; } finally { if (fd >= 0) try { closeSync(fd); } catch {} }
}

function classify(segment: string, cwd: string, whole: string): { kind: Kind; why: string; args: Record<string, string> } | null {
  const w = words(segment);
  const verb = w[0] ?? "";
  const plain = w.join(" ");
  if (verb === "curl" || verb === "wget") return { kind: "http", why: "Lệnh gọi mạng này có thể trả về nhiều dữ liệu.", args: { command: whole } };
  if ((plain.startsWith("bun -e") || plain.startsWith("node -e") || plain.startsWith("deno eval")) && segment.includes("fetch(")) {
    return { kind: "http", why: "Lệnh gọi mạng này có thể trả về nhiều dữ liệu.", args: { command: whole } };
  }
  if (BUILD.test(plain) && !w.some((a) => INFO_FLAGS.has(a))) return { kind: "build", why: "Lệnh build/test thường in rất nhiều dòng.", args: { command: whole } };
  const rest = w.slice(1);
  let file: string | undefined;
  if (verb === "cat" || verb === "less" || verb === "more") {
    const files = rest.filter((a) => !a.startsWith("-"));
    if (files.length === 1) file = files[0];
  } else if (verb === "head" || verb === "tail") {
    if (rest.length === 1 && !rest[0].startsWith("-")) file = rest[0];
  }
  if (file) {
    const abs = bigFile(file, cwd);
    if (abs) return { kind: "dump", why: "File này lớn hơn 16 KB, đổ cả file sẽ tràn ngữ cảnh.", args: { command: whole } };
  }
  return null;
}

function decideBash(command: string, cwd: string): Decision {
  if (isRaw(command)) return null;
  const parts = splitCommand(command);
  if (!parts) return null;
  for (let i = 0; i < parts.length; i++) {
    const hit = classify(parts[i], cwd, command);
    if (!hit) continue;
    if (redirectsToFile(parts[i]) || parts.slice(i + 1).some(limits)) return null;
    if (bashRuleFor(command, cwd)) return null; // under the user's Bash deny/ask rule: Claude Code decides, no redirect around it
    return decision(hit.kind, hit.why, hit.args, cwd);
  }
  return null;
}

function decideRead(input: any, cwd: string): Decision {
  const file = input?.file_path;
  if (typeof file !== "string" || !file) return null;
  if (input.offset != null || input.limit != null) return null;
  const ext = extname(file).slice(1).toLowerCase();
  if (SKIP_EXT.has(ext) || SOURCE_EXT.has(ext)) return null;
  const abs = bigFile(file, cwd);
  if (!abs || hasNul(abs)) return null;
  return decision("read", "File này lớn hơn 16 KB, đọc cả file sẽ tràn ngữ cảnh.", { path: abs }, cwd);
}

function decideFetch(input: any, cwd: string): Decision {
  const url = input?.url;
  if (typeof url !== "string" || !url) return null;
  const snippet = `console.log(await (await fetch(${JSON.stringify(url)})).text())`;
  const command = `bun -e '${snippet.replace(/'/g, `'\\''`)}'`;
  return decision("fetch", "Trang web có thể rất dài.", { command }, cwd);
}

const DUMP_VERBS = new Set(["cat", "less", "more", "head", "tail"]);
const LIMITERS = new Set(["head", "tail", "grep", "wc", "rg", "sort", "uniq"]);
const SAFE_WORD = /^[A-Za-z0-9_][A-Za-z0-9_.+-]*$/;
const CURL_BAD_LONG = /^--(output|remote-name|data|form|upload-file|post|json|config|next|remote-header-name)/;
const WGET_BAD_LONG = /^--(post|method|body|input-file|directory-prefix|execute|config)/;

/** True when `child` (real path) is `root` or below it. */
export function isInside(child: string, root: string): boolean {
  const c = realPath(child), r = realPath(root);
  return c === r || c.startsWith(r.endsWith(sep) ? r : r + sep);
}


function curlGetOnly(w: string[]): boolean {
  for (let i = 1; i < w.length; i++) {
    const a = w[i];
    if (a.startsWith("--")) {
      if (CURL_BAD_LONG.test(a)) return false;
      if (a === "--request" || a.startsWith("--request=")) { const m = a === "--request" ? w[i + 1] : a.slice(10); if (m !== "GET") return false; }
    } else if (a.startsWith("-") && a.length > 1) {
      if (/[oOdFTK]/.test(a.slice(1))) return false;
      if (a === "-X") { if (w[i + 1] !== "GET") return false; }
      else if (a.includes("X") && a !== "-XGET") return false;
    }
  }
  return true;
}

function wgetToStdout(w: string[]): boolean {
  let stdout = false;
  for (let i = 1; i < w.length; i++) {
    const a = w[i];
    if (a.startsWith("--")) {
      if (WGET_BAD_LONG.test(a)) return false;
      if (a === "--output-document" || a.startsWith("--output-document=")) { if ((a === "--output-document" ? w[i + 1] : a.slice(18)) !== "-") return false; stdout = true; }
    } else if (a.startsWith("-") && a.length > 1) {
      if (/[iPe]/.test(a.slice(1).replace(/O.*$/, ""))) return false;
      const k = a.indexOf("O");
      if (k > 0) { const rest = a.slice(k + 1); if ((rest === "" ? w[i + 1] : rest) !== "-") return false; stdout = true; }
    }
  }
  return stdout;
}

/**
 * True only for a command hub_run may run itself, a strict whitelist: every segment is a build/test, a curl/wget GET, a print
 * (cat/less/more/head/tail) or a limiter (head/tail/grep/wc/rg/sort/uniq) that follows one of those; only the first segment may be a `cd`
 * into the project. No quoted/odd command word, no variable expansion, no file redirect or tee, no background `&`, grouping or wrapper.
 * File arguments of prints and limiters must stay inside `projectDir` (relative ones resolve from `cwd`).
 */
export function runnable(command: string, projectDir: string = process.cwd(), cwd: string = projectDir): boolean {
  try {
    const masked = maskOf(command);
    const parts = splitCommand(command);
    if (masked === null || !parts || parts.length === 0) return false;
    if (masked.includes("|&") || /[(){}<]/.test(masked) || command.includes("$")) return false;
    if (/&/.test(masked.replace(/&&|\d*>&\d*-?|&>>?/g, ""))) return false;
    for (const m of masked.matchAll(/\d*>>?(?!&)\s*(\S*)/g)) if (m[1] !== "/dev/null") return false;
    let base = cwd;
    let useful = false;
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i];
      const raw = p.match(/"[^"]*"|'[^']*'|\S+/g) ?? [];
      if (raw.length === 0 || !SAFE_WORD.test(raw[0]!)) return false;
      const w = raw.map((a) => a.replace(/^(["'])(.*)\1$/, "$2"));
      if (w.includes("tee")) return false;
      const verb = w[0];
      const args = w.slice(1).filter((a) => !a.startsWith("-"));
      const contained = (a: string) => !a.startsWith("~") && isInside(resolve(base, a), projectDir);
      if (verb === "cd") {
        if (i !== 0 || args.length !== 1 || w.length !== 2 || !contained(args[0])) return false;
        base = resolve(base, args[0]);
        continue;
      }
      const kind = classify(p, base, command)?.kind;
      if (kind === "http" ? (verb === "curl" ? curlGetOnly(w) : verb === "wget" && wgetToStdout(w)) : (kind === "build" || ["cat", "less", "more"].includes(verb))) {
        if (verb === "cat" || verb === "less" || verb === "more") { if (!args.every(contained)) return false; }
        useful = true;
      } else if (LIMITERS.has(verb)) {
        if (!args.every(contained)) return false;
        if (!useful && !DUMP_VERBS.has(verb)) return false; // a limiter only trims what a useful segment printed; head/tail alone print a file
        useful = true;
      } else return false;
    }
    return useful;
  } catch { return false; }
}


export function decidePre(tool: string, input: any, cwd: string): Decision {
  try {
    if (tool === "WebFetch") return decideFetch(input, cwd);
    if (tool === "Bash") return typeof input?.command === "string" ? decideBash(input.command, cwd) : null;
    if (tool === "Read") return decideRead(input, cwd);
    return null;
  } catch { return null; }
}
