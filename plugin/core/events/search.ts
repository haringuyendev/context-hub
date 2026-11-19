import type { AgentAdapter } from "../adapters.ts";
import { frameBlock, type FrameLine } from "../frame.ts";
import { hub } from "../hub.ts";
import { loadJournal, updateJournal } from "../journal.ts";
import { cachedContext, realPath, rootOfDir } from "../repo.ts";
import { NO_SESSION } from "./session-start.ts";

/** The hub gets this long; later, the agent's search goes on without a hint. */
export const HINT_BUDGET_MS = 150;
/** The whole block, frame included. */
export const HINT_BYTES = 1024;
const MIN_TERM = 3;

/** Longest run of identifier characters (3 or more) in `text`; the first of equals. */
function longestRun(text: string): string | null {
  let best: string | null = null;
  for (const run of text.split(/[^\p{L}\p{N}_]+/u)) {
    if ([...run].length >= MIN_TERM && (best === null || [...run].length > [...best].length)) best = run;
  }
  return best;
}

/** The name in a regular expression: the longest literal run of 3 or more characters; null for a pure regex. */
export function regexTerm(pattern: string): string | null {
  return longestRun(pattern.replace(/\[[^\]]*\]/g, " ").replace(/\\./g, " "));
}

/** The name in a file glob (`*Prescription*.cs`): the longest literal run of 3 or more characters. */
export function globTerm(glob: string): string | null {
  return longestRun(glob.replace(/\[[^\]]*\]/g, " ").replace(/\{[^}]*\}/g, " "));
}

/** Words of a shell line split at `| && || ;` outside quotes; quotes and backslashes resolved. */
function segments(command: string): string[][] {
  const out: string[][] = [[]];
  let word = "";
  let has = false;
  let quote = "";
  const endWord = () => { if (has) out[out.length - 1]!.push(word); word = ""; has = false; };
  for (let i = 0; i < command.length; i++) {
    const ch = command[i]!;
    if (quote) {
      if (ch === quote) quote = "";
      else if (ch === "\\" && quote === '"' && i + 1 < command.length) word += command[++i];
      else word += ch;
    } else if (ch === "'" || ch === '"') { quote = ch; has = true; }
    else if (ch === "\\" && i + 1 < command.length) { word += command[++i]; has = true; }
    else if (/\s/.test(ch)) endWord();
    else if (ch === "|" || ch === ";" || ch === "&" || ch === "\n") { endWord(); if (out[out.length - 1]!.length) out.push([]); }
    else { word += ch; has = true; }
  }
  endWord();
  return out.filter((s) => s.length);
}

const GREP_VALUE_SHORT = new Set("ABCmfdDe");
const RG_VALUE_SHORT = new Set("tTgABCmfjMe");
const GREP_VALUE_LONG = new Set(["include", "exclude", "exclude-dir", "exclude-from", "label", "max-count", "context", "after-context", "before-context", "file", "regexp", "devices", "directories", "binary-files", "color", "colour", "type", "type-not", "glob", "iglob", "threads", "sort", "sortr", "pre", "path-separator", "max-depth", "max-columns", "replace", "encoding", "engine", "ignore-file", "type-add", "max-filesize", "maximum-line-length"]);
const WRAPPERS = new Set(["sudo", "time", "nice", "env", "command", "builtin"]);

/** The pattern a grep-like command (grep, egrep, fgrep, rg, ag, ack, git grep) searches for, as the regex it is. */
function grepPattern(words: string[], short: Set<string>): string | null {
  const positional: string[] = [];
  for (let i = 0; i < words.length; i++) {
    const w = words[i]!;
    if (w === "--") { positional.push(...words.slice(i + 1)); break; }
    if (w.startsWith("--")) {
      const [name, val] = w.slice(2).split(/=(.*)/s, 2) as [string, string | undefined];
      if (name === "regexp") return val ?? words[i + 1] ?? null;
      if (val === undefined && GREP_VALUE_LONG.has(name)) i++;
    } else if (w.startsWith("-") && w.length > 1) {
      for (let j = 1; j < w.length; j++) {
        if (!short.has(w[j]!)) continue;
        const attached = w.slice(j + 1);
        const value = attached || words[i + 1];
        if (w[j] === "e") return value ?? null;
        if (!attached) i++;
        break;
      }
    } else positional.push(w);
  }
  return positional[0] ?? null;
}

/** The glob after `-name`, `-iname` or `-path` of a `find`. */
function findGlob(words: string[]): string | null {
  for (let i = 0; i < words.length - 1; i++) if (["-name", "-iname", "-path", "-ipath", "-wholename"].includes(words[i]!)) return words[i + 1]!;
  return null;
}

/** The name in one command's words (env assignments and wrappers skipped), or null. */
function termOf(words: string[]): string | null {
  let i = 0;
  while (i < words.length && (/^[A-Za-z_][A-Za-z0-9_]*=/.test(words[i]!) || WRAPPERS.has(words[i]!))) i++;
  if (words[i] === "xargs") { i++; while (words[i]?.startsWith("-")) i++; }
  const base = (words[i] ?? "").replace(/^.*\//, "");
  const rest = words.slice(i + 1);
  if (base === "git") {
    let k = 0;
    while (k < rest.length && rest[k]!.startsWith("-")) k += rest[k] === "-C" || rest[k] === "-c" ? 2 : 1;
    if (rest[k] !== "grep") return null;
    const p = grepPattern(rest.slice(k + 1), GREP_VALUE_SHORT);
    return p === null ? null : regexTerm(p);
  }
  if (["grep", "egrep", "fgrep", "zgrep", "ag", "ack"].includes(base)) {
    const p = grepPattern(rest, GREP_VALUE_SHORT);
    return p === null ? null : base === "fgrep" ? longestRun(p) : regexTerm(p);
  }
  if (base === "rg") {
    const p = grepPattern(rest, RG_VALUE_SHORT);
    return p === null ? null : regexTerm(p);
  }
  if (base === "find") {
    const g = findGlob(rest);
    return g === null ? null : globTerm(g);
  }
  return null;
}

/** The name a shell search command looks for (grep, rg, git grep, find -name, in a pipeline too); null when it is no search or its pattern is shorter than 3 characters or a pure regex. */
export function searchTerm(command: string): string | null {
  for (const seg of segments(command)) {
    const t = termOf(seg);
    if (t) return t;
  }
  return null;
}

type NameHint = { name: string; callers: string[]; callees: string[]; flows: string[] };

/**
 * After an agent's own search (shell grep/rg/find, or the Grep and Glob tools), index lines for the searched name: callers,
 * callees and flows. The one hook path with a network call, held to 150 ms; no cached repo, no journal, a name already hinted
 * in the session, no match or a slow hub give null. Never touches the agent's command.
 */
export async function onSearch(a: AgentAdapter, input: any): Promise<string | null> {
  try {
    if (a.toolContext === false) return null; // nowhere to put the lines: no call
    const term = a.search?.(input);
    const cwd = a.cwd(input);
    if (!term || !cwd) return null;
    const root = rootOfDir(realPath(cwd));
    const ctx = root ? cachedContext(root) : null; // the cache file alone: no git, no hub call to find the repo
    if (!ctx) return null;
    const sessionId = a.sessionId(input) || NO_SESSION;
    const key = `search:${term.toLowerCase()}`;
    const journal = loadJournal(ctx, sessionId);
    if (!journal || journal.injected.includes(key)) return null;
    const query = `kind=name&project=${encodeURIComponent(ctx.cfg.project)}&repo=${encodeURIComponent(ctx.cfg.repo)}&q=${encodeURIComponent(term)}`;
    const found = await hub<NameHint>("GET", `/api/hint?${query}`, undefined, HINT_BUDGET_MS);
    if (!found) return null;
    const lines: FrameLine[] = [{ label: "tool", text: `Chỉ mục cho "${found.name}":` }];
    for (const [title, list] of [["được gọi bởi", found.callers], ["gọi tới", found.callees], ["luồng", found.flows]] as const) {
      if (Array.isArray(list) && list.length) lines.push({ label: "tool", text: `${title}: ${list.slice(0, 5).join("; ")}` });
    }
    if (lines.length === 1) return null;
    updateJournal(ctx, sessionId, (j) => { if (!j.injected.includes(key)) j.injected.push(key); });
    return a.context("tool", frameBlock("search", lines, HINT_BYTES), input);
  } catch {
    return null;
  }
}
