import { statSync } from "node:fs";
import { isAbsolute, join, relative } from "node:path";
import { gitQuick, type RepoContext } from "./repo.ts";
import type { FileView, NoteView, RecallItem, RepoStateView } from "./types.ts";

const STATE_BYTES = 4096;
const RECALL_BYTES = 2048;
const FILE_HINT_BYTES = 1024;
const SECTION_CHARS = 300;
const MORE = "… còn nữa, hỏi hub để xem tiếp";

const bytes = (s: string) => Buffer.byteLength(s);

/** `s` cut to at most `max` bytes without splitting a character. */
function cutBytes(s: string, max: number): string {
  let out = "";
  let used = 0;
  for (const ch of s) {
    const n = bytes(ch);
    if (used + n > max) break;
    out += ch;
    used += n;
  }
  return out;
}

/** `header` plus whole `items`, in order, while they fit; when some are left out the last line is `more`. Never above `maxBytes`. */
export function capItems(header: string, items: string[], maxBytes: number, more: string): string {
  const join = (count: number, withMore: boolean) =>
    [header, ...items.slice(0, count), ...(withMore ? [more] : [])].join("\n");
  let count = 0;
  while (count < items.length && bytes(join(count + 1, false)) <= maxBytes) count++;
  if (count === items.length) return join(count, false);
  while (count > 0 && bytes(join(count, true)) > maxBytes) count--;
  return cutBytes(join(count, true), maxBytes);
}

/** One line of at most `SECTION_CHARS` characters. */
function oneLine(text: string): string {
  const flat = text.replace(/\s+/g, " ").trim();
  const chars = [...flat];
  return chars.length > SECTION_CHARS ? `${chars.slice(0, SECTION_CHARS).join("")}…` : flat;
}

const sourceLine = (source: unknown) => `source: ${JSON.stringify(source)}`;

const UNKNOWN_STALE = "không kiểm được ghi chú còn đúng không";

/** Modification time of a note's file inside the folder; null when it is gone, not a file, or outside the folder. */
function mtimeOf(ctx: RepoContext, file: string): number | null {
  const rel = relative(ctx.root, join(ctx.root, file));
  if (rel === "" || rel.startsWith("..") || isAbsolute(rel)) return null;
  try {
    const st = statSync(join(ctx.root, file));
    return st.isFile() ? st.mtimeMs : null;
  } catch {
    return null;
  }
}

/** A folder has no commits: the files of `note` that were modified after the note was written. */
function folderStale(ctx: RepoContext, note: NoteView): string {
  const since = Date.parse(note.created_at);
  const times = note.refs.files.map((f) => mtimeOf(ctx, f)).filter((t): t is number => t !== null);
  if (times.length === 0 || !Number.isFinite(since)) return UNKNOWN_STALE;
  const changed = times.filter((t) => t > since).length;
  return changed === 0 ? "chưa file nào đổi sau khi ghi chú" : `${changed} file đã đổi sau khi ghi chú`;
}

/** Whether the files of `note` changed in this checkout since the note's commit, counted with local git; in a folder, by modification time. */
export async function localStale(ctx: RepoContext, note: NoteView): Promise<string> {
  if (ctx.git === false) return folderStale(ctx, note);
  const unknown = UNKNOWN_STALE;
  const files = note.refs.files;
  if (files.length === 0 || !/^[0-9a-f]{4,64}$/i.test(note.commit)) return unknown;
  const out = await gitQuick(ctx.root, ["rev-list", "--count", `${note.commit}..HEAD`, "--", ...files.map((f) => `:(literal)${f}`)]);
  const n = out === null ? NaN : Number(out);
  if (!Number.isInteger(n)) return unknown;
  return n === 0 ? "chưa có commit nào đổi các file này từ khi ghi chú" : `${n} commit đã đổi file này từ khi ghi chú`;
}

async function renderNote(ctx: RepoContext, n: NoteView): Promise<string> {
  const flags = [n.auto ? "tự động" : null, n.dirty ? "chưa commit" : null].filter(Boolean).join(", ");
  const lines = [`- ${[n.created_at.slice(0, 10), n.branch, n.commit ? `@${n.commit.slice(0, 8)}` : ""].filter(Boolean).join(" ")}${flags ? ` (${flags})` : ""}`];
  if (n.sections) {
    if (n.sections.doing.trim()) lines.push(`  Đang làm dở: ${oneLine(n.sections.doing)}`);
    if (n.sections.next.trim()) lines.push(`  Bước tiếp theo: ${oneLine(n.sections.next)}`);
  } else {
    lines.push(`  phiên này đã sửa file, không có phần lời: ${oneLine(n.refs.files.join(", "))}`);
  }
  lines.push(`  ${await localStale(ctx, n)}`, `  ${sourceLine(n.source)}`);
  return lines.join("\n");
}

/** `noteFile`: where this session's work note is written; it sits in the header so the cap never drops it. */
export async function renderState(ctx: RepoContext, s: RepoStateView, indexing: string | null, noteFile?: string): Promise<string> {
  const header = [
    `# Context Hub: ${s.project}/${s.repo}${ctx.git === false ? "" : ` nhánh ${s.branch}`}`,
    ...(noteFile ? [`ghi chú làm việc của phiên này: viết vào ${noteFile} (skill note), nộp ở lần dừng lượt kế tiếp`] : []),
    s.index ? (s.index.commit ? `index: commit ${s.index.commit} (${s.index.submitted_at})` : `index: cập nhật lúc ${s.index.submitted_at}`) : "index: chưa có",
    ...(indexing ? [indexing] : []),
  ].join("\n");
  const notes = await Promise.all(s.notes.map((n) => renderNote(ctx, n)));
  const unwritten = s.unwritten.map((u) =>
    `- phiên ${u.session_id.slice(0, 8)} (${u.created_at.slice(0, 10)}) đã sửa ${u.files.length} file, chưa có phần lời. ${sourceLine(u.source)}`);
  return capItems(header, [...notes, ...unwritten], STATE_BYTES, MORE);
}

/** `ctx`: the checkout a note's staleness is counted in; a function when the items come from several repos. */
export async function renderRecall(ctx: RepoContext | ((it: RecallItem) => RepoContext), items: RecallItem[]): Promise<string> {
  const rendered = await Promise.all(items.map(async (it) => {
    const lines = [`- [${it.kind}] ${oneLine(it.title)}`, `  ${oneLine(it.snippet)}`];
    if (it.note) lines.push(`  ${await localStale(typeof ctx === "function" ? ctx(it) : ctx, it.note)}`);
    lines.push(`  ${sourceLine(it.source)}`);
    return lines.join("\n");
  }));
  return capItems("# Context Hub: kết quả liên quan", rendered, RECALL_BYTES, MORE);
}

/** A note as the file hint shows it: date, decisions, staleness, source. */
async function renderHintNote(ctx: RepoContext, n: NoteView): Promise<string> {
  const lines = [`- ${[n.created_at.slice(0, 10), n.branch, n.commit ? `@${n.commit.slice(0, 8)}` : ""].filter(Boolean).join(" ")}`];
  const decisions = n.sections?.decisions.trim();
  if (decisions) lines.push(`  Quyết định và lý do: ${oneLine(decisions)}`);
  else if (!n.sections) lines.push("  phiên này đã sửa file, không có phần lời");
  lines.push(`  ${await localStale(ctx, n)}`, `  ${sourceLine(n.source)}`);
  return lines.join("\n");
}

export async function renderFileHint(ctx: RepoContext, f: FileView): Promise<string> {
  const header = `# Context Hub: ${f.path}${f.features.length ? ` (${f.features.join(", ")})` : ""}`;
  let out = capItems(header, await Promise.all(f.notes.map((n) => renderHintNote(ctx, n))), FILE_HINT_BYTES, MORE);
  if (out.endsWith(MORE)) return out;
  for (const c of f.commits) { // commits only fill what the notes left over
    const line = `- ${c.hash.slice(0, 8)} ${c.date.slice(0, 10)} ${c.author}: ${oneLine(c.message)}\n  ${sourceLine(c.source)}`;
    if (bytes(`${out}\n${line}`) > FILE_HINT_BYTES) break;
    out += `\n${line}`;
  }
  return out;
}
