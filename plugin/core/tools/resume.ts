import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { loadJournal, updateJournal, type Journal } from "../journal.ts";
import type { ToolCtx } from "../local-tools.ts";
import { cachedContext, rootOfDir, type RepoContext } from "../repo.ts";
import type { SessionRecord } from "../session-log.ts";
import { byteLen, fail, ok, type ToolResult } from "./result.ts";

export type ResumeArgs = { seq?: number; cursor?: string };

const LIMIT = 2048;
const LINE_CHARS = 160;
/** Progressively tighter shapes of the state block; the first one that fits in LIMIT bytes is used. */
const SHAPES = [
  { files: 8, cmds: 5, errs: 3, line: LINE_CHARS },
  { files: 5, cmds: 4, errs: 3, line: LINE_CHARS },
  { files: 4, cmds: 3, errs: 2, line: 100 },
  { files: 3, cmds: 2, errs: 1, line: 60 },
  { files: 2, cmds: 1, errs: 1, line: 40 },
];

const SAVED_MAX = 10;

type Saved = { name: string; bytes: number; updated_at: number };

/** "Đã lưu": results kept by hub.save, as `name (size, age)`. */
function savedLines(saved: Saved[], now: number): string[] {
  const age = (ms: number) => { const m = Math.max(0, Math.floor((now - ms) / 60_000)); return m < 60 ? `${m} phút` : m < 1440 ? `${Math.floor(m / 60)} giờ` : `${Math.floor(m / 1440)} ngày`; };
  const size = (b: number) => (b < 1024 ? `${b} B` : `${(b / 1024).toFixed(1)} KB`);
  const more = saved.length - SAVED_MAX;
  return ["Đã lưu:", ...saved.slice(0, SAVED_MAX).map((r) => `- ${r.name} (${size(r.bytes)}, ${age(r.updated_at)})`), ...(more > 0 ? [`+${more} khác`] : [])];
}

type Numbered = { seq: number; rec: SessionRecord };

/** The record at index i of `records` has seq next_seq - records.length + i + 1 (journal.ts); a journal without next_seq counts from 1. */
export function numbered(j: Journal): Numbered[] {
  const recs = j.records ?? [];
  const base = (j.next_seq ?? recs.length) - recs.length;
  return recs.map((rec, i) => ({ seq: base + i + 1, rec }));
}

const oneLine = (s: string): string => s.replace(/\s+/g, " ").trim();
const firstLine = (s: string): string => s.split("\n", 1)[0]!.trim();
/** The key a later command must share to close an open error: the command or label itself, without a stored-output id. */
const keyOf = (r: SessionRecord): string => firstLine(r.text ?? "").replace(/ #\S+$/, "");

/** Cuts to at most `bytes` bytes without splitting a character. */
function cutBytes(s: string, bytes: number): string {
  let out = "";
  let used = 0;
  for (const ch of s) {
    const n = byteLen(ch);
    if (used + n > bytes) break;
    out += ch;
    used += n;
  }
  return out;
}

const withSeq = (text: string, seq: number | null, max: number): string =>
  [...text].length <= max ? text : seq !== null ? `… (seq ${seq})` : `${[...text].slice(0, max - 1).join("")}…`;

function stateBlock(items: Numbered[], j: Journal, shape: (typeof SHAPES)[number], saved: Saved[] = []): string {
  const last = <K extends SessionRecord["kind"]>(kind: K) => [...items].reverse().find((n) => n.rec.kind === kind);
  const doing = last("user") ?? last("compaction") ?? last("conclusion");
  const doingLine = doing ? withSeq(oneLine(doing.rec.text ?? ""), doing.seq, shape.line) : "(chưa có yêu cầu nào trong sổ)";

  const files: string[] = [];
  for (const n of [...items].reverse()) if (n.rec.kind === "edit" && n.rec.file && !files.includes(n.rec.file)) files.push(n.rec.file);
  for (const f of [...(j.edited ?? [])].reverse()) if (!files.includes(f)) files.push(f);
  const shown = files.slice(0, shape.files);
  const fileLine = files.length === 0 ? "(chưa sửa file nào)" : withSeq(shown.join(", ") + (files.length > shown.length ? ` +${files.length - shown.length} file nữa` : ""), null, shape.line);

  const cmds = items.filter((n) => n.rec.kind === "command");
  const exitOf = (r: SessionRecord) => (r.exit_code === undefined ? "?" : String(r.exit_code));
  const cmdLines = cmds.slice(-shape.cmds).reverse().map((n) => `- ${withSeq(`${oneLine(firstLine(n.rec.text ?? ""))} → ${exitOf(n.rec)}`, n.seq, shape.line)}`);

  // an error stays open while the newest run of that command (same label or command) still failed
  const newest = new Map<string, Numbered>();
  for (const n of cmds) newest.set(keyOf(n.rec), n);
  const open = [...newest.values()].filter((n) => n.rec.exit_code !== undefined && n.rec.exit_code !== 0).sort((a, b) => b.seq - a.seq).slice(0, shape.errs);
  const errLines = open.map((n) => {
    const error = (n.rec.text ?? "").split("\n")[1];
    return `- ${withSeq(`${oneLine(firstLine(n.rec.text ?? ""))} → ${exitOf(n.rec)}${error ? ` · ${oneLine(error)}` : ""}`, n.seq, shape.line)}`;
  });

  return [
    "Đang làm:", `- ${doingLine}`,
    "File đã sửa:", `- ${fileLine}`,
    "Lệnh gần nhất:", ...(cmdLines.length ? cmdLines : ["- (chưa có)"]),
    "Lỗi đang mở:", ...(errLines.length ? errLines : ["- (không)"]),
    ...(saved.length ? savedLines(saved, Date.now()) : []),
  ].join("\n");
}

/** The session whose journal to read: the one the hooks last saw in this repo, else the repo's most recently written journal. */
function pickJournal(ctx: RepoContext, root: string, tool: ToolCtx): Journal | null {
  let id: string | null = null;
  try { id = tool.store()?.currentSession(root) ?? null; } catch { /* no store: fall back to the newest journal */ }
  const read = (sid: string): Journal | null => updateJournal(ctx, sid, () => {}) ?? loadJournal(ctx, sid); // the update folds in records hooks queued
  const own = id ? read(id) : null;
  if (own) return own;
  try {
    const dir = join(ctx.workdir, "sessions");
    const newest = readdirSync(dir).filter((f) => f.endsWith(".json")).map((f) => ({ f, t: statSync(join(dir, f)).mtimeMs })).sort((a, b) => b.t - a.t)[0];
    if (!newest) return null;
    const sid = newest.f.slice(0, -".json".length);
    return read(sid) ?? null;
  } catch {
    return null;
  }
}

function recordView(n: Numbered, cursor: number): string {
  const r = n.rec;
  const head0 = `seq ${n.seq} · ${r.kind} · ${r.at}${r.exit_code !== undefined ? ` · exit ${r.exit_code}` : ""}${r.file ? ` · ${r.file}${r.line ? `:${r.line}${r.end_line ? `-${r.end_line}` : ""}` : ""}` : ""}`;
  const head = byteLen(head0) <= 300 ? head0 : `${cutBytes(head0, 299)}…`; // a very long file path must not eat the page
  const chars = [...(r.text ?? "")];
  const tail = (next: number) => `\n… còn tiếp: hub_resume ${JSON.stringify({ seq: n.seq, cursor: String(next) })}`;
  const budget = LIMIT - byteLen(head) - 1 - byteLen(tail(chars.length));
  let end = cursor;
  let used = 0;
  while (end < chars.length && end < cursor + 1) { end++; used += byteLen(chars[end - 1]!); } // always move on by one character at least
  while (end < chars.length) {
    const b = byteLen(chars[end]!);
    if (used + b > budget) break;
    used += b;
    end++;
  }
  return `${head}\n${chars.slice(cursor, end).join("")}${end < chars.length ? tail(end) : ""}`;
}

export async function resumeTool(args: ResumeArgs, ctx: ToolCtx): Promise<ToolResult> {
  const root = rootOfDir(ctx.projectDir);
  const repo = root ? cachedContext(root) : null;
  if (!root || !repo) return ok("Thư mục này chưa ghi danh với hub (không có .ctxhub/repo.json), nên chưa có sổ phiên để đọc lại.");
  const j = pickJournal(repo, root, ctx);
  if (!j) return ok("Repo này chưa có sổ phiên nào (chưa có phiên nào chạy hook ở đây).");
  const items = numbered(j);
  if (args.seq === undefined || args.seq === null) {
    let saved: Saved[] = [];
    try { saved = ctx.store()?.listNamed(ctx.projectDir) ?? []; } catch { /* no store: no saved section */ }
    // when space is tight the saved list goes first: each shape is tried with it, then without it, before the next (tighter) shape
    for (const shape of SHAPES) {
      if (saved.length) {
        const withSaved = stateBlock(items, j, shape, saved);
        if (byteLen(withSaved) <= LIMIT) return ok(withSaved);
      }
      const block = stateBlock(items, j, shape);
      if (byteLen(block) <= LIMIT) return ok(block);
    }
    return ok(cutBytes(stateBlock(items, j, SHAPES[SHAPES.length - 1]!), LIMIT));
  }
  if (!Number.isInteger(args.seq)) return fail("seq phải là số nguyên");
  const hit = items.find((n) => n.seq === args.seq);
  if (!hit) {
    const range = items.length ? `sổ đang giữ seq ${items[0]!.seq}–${items[items.length - 1]!.seq}` : "sổ đang trống";
    return ok(`seq ${args.seq} đã trôi khỏi sổ (${range}).`);
  }
  const cursor = args.cursor === undefined ? 0 : Number(args.cursor);
  if (!Number.isInteger(cursor) || cursor < 0) return fail("cursor không hợp lệ");
  return ok(recordView(hit, cursor));
}
