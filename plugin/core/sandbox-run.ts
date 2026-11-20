import { closeSync, fstatSync, openSync, readSync } from "node:fs";
import { resolve } from "node:path";
import type { OutputStore } from "./output-store.ts";
import { CAP_MARKER, SCRIPT_MAX_OUTPUT, runProcess } from "./script-run.ts";
import { isSensitiveCommand, isSensitivePath } from "./session-log.ts";

export const RUN_REPLY_BYTES = 4096;
export const RUN_TIMEOUT_MS = 120_000;

export type RunReply = { id?: string; exit_code?: number; bytes: number; stored: boolean; excerpt: string; more?: string };

type RunOptions = {
  store: OutputStore;
  session: string;
  cwd: string;
  command?: string;
  path?: string;
  intent?: string;
  /** Test hook; defaults to RUN_TIMEOUT_MS. */
  timeoutMs?: number;
  /** Test hook; defaults to 50 MB. */
  maxOutputBytes?: number;
};

const MAX_OUTPUT_BYTES = SCRIPT_MAX_OUTPUT;
const FIND_BYTES = 256 * 1024;
const EDGE_LINES = 20;
const ERROR_LINES = 20;
const MAX_LINE_CHARS = 300;
const ERROR_RE = /error|fail|exception|panic/i;

const replyBytes = (r: RunReply) => Buffer.byteLength(JSON.stringify(r));

async function runCommand(command: string, cwd: string, timeoutMs: number, maxBytes: number): Promise<{ text: string; code: number }> {
  const r = await runProcess(["/bin/sh", "-c", command], cwd, timeoutMs, maxBytes);
  return { text: r.text, code: r.code };
}

function readTextFile(cwd: string, path: string, maxBytes: number): string {
  const fd = openSync(resolve(cwd, path), "r");
  try {
    const size = fstatSync(fd).size;
    const buf = Buffer.alloc(Math.min(size, maxBytes));
    let got = 0;
    while (got < buf.length) {
      const n = readSync(fd, buf, got, buf.length - got, got);
      if (n === 0) break;
      got += n;
    }
    if (buf.subarray(0, 512).includes(0)) throw new Error("file nhị phân: dùng Read");
    return buf.subarray(0, got).toString("utf8") + (size > maxBytes ? CAP_MARKER : "");
  } finally { closeSync(fd); }
}

const tokens = (q: string) => q.toLowerCase().split(/[^\p{L}\p{N}_-]+/u).filter((t) => t.length > 1);

function matchLines(lines: string[], toks: string[]): string[] {
  return toks.length === 0 ? [] : lines.filter((l) => { const x = l.toLowerCase(); return toks.some((t) => x.includes(t)); });
}

/** Fills the excerpt section by section until fits() fails. */
function fillExcerpt(fits: (excerpt: string) => boolean, sections: string[][]): string {
  let excerpt = "";
  for (const section of sections) {
    for (const raw of section) {
      const line = raw.length > MAX_LINE_CHARS ? raw.slice(0, MAX_LINE_CHARS) + "…" : raw;
      const next = excerpt === "" ? line : excerpt + "\n" + line;
      if (fits(next)) { excerpt = next; continue; }
      let lo = 0, hi = line.length;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        const cand = excerpt === "" ? line.slice(0, mid) : excerpt + "\n" + line.slice(0, mid);
        if (fits(cand)) lo = mid; else hi = mid - 1;
      }
      if (lo > 0) excerpt = excerpt === "" ? line.slice(0, lo) : excerpt + "\n" + line.slice(0, lo);
      return excerpt;
    }
  }
  return excerpt;
}

/** Excerpt of text within budget bytes: intent matches (from pool when given), head, error lines, tail. */
export function buildExcerpt(text: string, intent: string, budget: number, pool?: string[]): string {
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  const toks = tokens(intent);
  const intentLines = toks.length > 0 ? matchLines(pool ?? lines, toks) : [];
  const head = lines.slice(0, EDGE_LINES);
  const errors = lines.slice(EDGE_LINES, Math.max(EDGE_LINES, lines.length - EDGE_LINES)).filter((l) => ERROR_RE.test(l)).slice(0, ERROR_LINES);
  const tail = lines.slice(Math.max(EDGE_LINES, lines.length - EDGE_LINES));
  const sections = intentLines.length > 0 ? [intentLines, head, errors, tail] : [head, errors, tail];
  return fillExcerpt((e) => Buffer.byteLength(e) <= budget, sections);
}

export async function runInSandbox(o: RunOptions): Promise<RunReply> {
  const hasCommand = typeof o.command === "string" && o.command !== "";
  const hasPath = typeof o.path === "string" && o.path !== "";
  if (hasCommand === hasPath) throw new Error("cần đúng một trong command hoặc path");
  if (hasCommand ? isSensitiveCommand(o.command!) : isSensitivePath(o.path!)) throw new Error("từ chối: file chứa secret");

  let text: string;
  let exit_code: number;
  if (hasCommand) {
    const r = await runCommand(o.command!, o.cwd, o.timeoutMs ?? RUN_TIMEOUT_MS, o.maxOutputBytes ?? MAX_OUTPUT_BYTES);
    text = r.text;
    exit_code = r.code;
  } else {
    text = readTextFile(o.cwd, o.path!, o.maxOutputBytes ?? MAX_OUTPUT_BYTES);
    exit_code = 0;
  }

  const bytes = Buffer.byteLength(text);
  const small: RunReply = { exit_code, bytes, stored: false, excerpt: text };
  if (bytes <= RUN_REPLY_BYTES && replyBytes(small) <= RUN_REPLY_BYTES) return small;

  const label = hasCommand ? o.command! : o.path!;
  const put = await o.store.put({ session: o.session, label, text });
  const intent = o.intent?.trim() ?? "";
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();

  const base: RunReply = { exit_code, bytes, stored: put !== null, excerpt: "" };
  if (put) {
    base.id = put.id;
    base.more = `hub_find_output(${JSON.stringify({ q: intent || "error", id: put.id })})`;
  }

  const toks = tokens(intent);
  let intentLines: string[] = [];
  if (toks.length > 0) {
    let pool: string[] | null = null;
    if (put) {
      try {
        pool = o.store.find(intent, { id: put.id, maxBytes: FIND_BYTES }).hits.flatMap((h) => h.text.split("\n"));
      } catch {
        pool = null; // find failed: keep the captured output and fall back to head, errors, tail
      }
    } else pool = lines;
    intentLines = pool ? matchLines(pool, toks) : [];
  }
  const head = lines.slice(0, EDGE_LINES);
  const errors = lines.slice(EDGE_LINES, Math.max(EDGE_LINES, lines.length - EDGE_LINES)).filter((l) => ERROR_RE.test(l)).slice(0, ERROR_LINES);
  const tail = lines.slice(Math.max(EDGE_LINES, lines.length - EDGE_LINES));
  const sections = intentLines.length > 0 ? [intentLines, head, errors, tail] : [head, errors, tail];
  base.excerpt = fillExcerpt((e) => replyBytes({ ...base, excerpt: e }) <= RUN_REPLY_BYTES, sections);
  return base;
}
