import { statSync } from "node:fs";
import { isAbsolute, join, relative } from "node:path";
import { gitQuick, type RepoContext } from "./repo.ts";
import { cutBytes, frameItems, type FrameLine } from "./frame.ts";
import type { FileView, KnowledgeFileLine, NoteView, RecallItem, RepoStateView, Stale } from "./types.ts";

const STATE_BYTES = 4096;
const RECALL_BYTES = 2048;
const FILE_HINT_BYTES = 1024;
const SECTION_CHARS = 300;
/** Knowledge lines shown in a state block. */
const STATE_KNOWLEDGE_LINES = 5;
/** Room a recalled knowledge body may take, so one item always fits the recall block with its title and source. */
const RECALL_BODY_BYTES = 1100;
/** A file hint line of a knowledge item (title, first line): short, so a few items and a note share 1,024 bytes. */
const HINT_LINE_CHARS = 120;
const MORE = "… còn nữa, hỏi hub để xem tiếp";

const bytes = (s: string) => Buffer.byteLength(s);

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

/** One line of at most `max` characters. */
function oneLine(text: string, max = SECTION_CHARS): string {
  const flat = text.replace(/\s+/g, " ").trim();
  const chars = [...flat];
  return chars.length > max ? `${chars.slice(0, max).join("")}…` : flat;
}

const sourceLine = (source: unknown) => `source: ${JSON.stringify(source)}`;

const UNKNOWN_STALE = "không kiểm được ghi chú còn đúng không";

/** What staleness is counted from: a note, or a knowledge item's file refs with its last write as `created_at`. */
type StaleSubject = Pick<NoteView, "created_at" | "commit"> & { refs: { files: string[] } };

const commitsStale = (n: number) => n === 0 ? "chưa có commit nào đổi các file này từ khi ghi chú" : `${n} commit đã đổi file này từ khi ghi chú`;

/** The hub's count worded as `localStale` words a local one; null when the hub sent none (an item with no file refs). */
function hubStale(s: Stale | undefined): string | null {
  if (!s) return null;
  return "unknown" in s ? UNKNOWN_STALE : commitsStale(s.commits);
}

/**
 * The staleness line of a knowledge item that names `files`, for the file hint and recall alike. In the item's own
 * folder (`ctx`, not a git checkout) it is counted locally by modification time, as for a note. Otherwise the hub's count
 * is worded: a git checkout has no commit of the item to count from, and a project-wide item has no checkout (`ctx` null).
 */
async function knowledgeStale(ctx: RepoContext | null, k: { updated_at?: string; stale?: Stale }, files: string[]): Promise<string | null> {
  if (ctx?.git === false && files.length > 0 && k.updated_at) {
    return localStale(ctx, { created_at: k.updated_at, commit: "", refs: { files } });
  }
  return hubStale(k.stale);
}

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
function folderStale(ctx: RepoContext, note: StaleSubject): string {
  const since = Date.parse(note.created_at);
  const times = note.refs.files.map((f) => mtimeOf(ctx, f)).filter((t): t is number => t !== null);
  if (times.length === 0 || !Number.isFinite(since)) return UNKNOWN_STALE;
  const changed = times.filter((t) => t > since).length;
  return changed === 0 ? "chưa file nào đổi sau khi ghi chú" : `${changed} file đã đổi sau khi ghi chú`;
}

/** Whether the files of `note` changed in this checkout since the note's commit, counted with local git; in a folder, by modification time. */
export async function localStale(ctx: RepoContext, note: StaleSubject): Promise<string> {
  if (ctx.git === false) return folderStale(ctx, note);
  const unknown = UNKNOWN_STALE;
  const files = note.refs.files;
  if (files.length === 0 || !/^[0-9a-f]{4,64}$/i.test(note.commit)) return unknown;
  const out = await gitQuick(ctx.root, ["rev-list", "--count", `${note.commit}..HEAD`, "--", ...files.map((f) => `:(literal)${f}`)]);
  const n = out === null ? NaN : Number(out);
  if (!Number.isInteger(n)) return unknown;
  return commitsStale(n);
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

/** `noteFile`: where this session's work note is written; it sits in the header so the cap never drops it. `reserveBytes`: room kept for text the caller appends (the handoff packet). */
export async function renderState(ctx: RepoContext, s: RepoStateView, indexing: string | null, noteFile?: string, reserveBytes = 0): Promise<string> {
  const header = [
    `# Context Hub: ${s.project}/${s.repo}${ctx.git === false ? "" : ` nhánh ${s.branch}`}`,
    ...(noteFile ? [`ghi chú làm việc của phiên này: viết vào ${noteFile} (skill note), nộp ở lần dừng lượt kế tiếp`] : []),
    s.index ? (s.index.commit ? `index: commit ${s.index.commit} (${s.index.submitted_at})` : `index: cập nhật lúc ${s.index.submitted_at}`) : "index: chưa có",
    ...(indexing ? [indexing] : []),
    ...(ctx.git !== false && ctx.head ? [`HEAD ${ctx.head.slice(0, 7)}; truyền head vào hub để biết độ tươi`] : []),
  ].join("\n");
  const notes = await Promise.all(s.notes.map((n) => renderNote(ctx, n)));
  const unwritten = s.unwritten.map((u) =>
    `- phiên ${u.session_id.slice(0, 8)} (${u.created_at.slice(0, 10)}) đã sửa ${u.files.length} file, chưa có phần lời. ${sourceLine(u.source)}`);
  // last, so the cap drops them before any note; the heading rides on the first one so it never stands alone
  const knowledge = (s.knowledge ?? []).slice(0, STATE_KNOWLEDGE_LINES).map((k, i) =>
    `${i === 0 ? "Tri thức (hỏi hub để đọc nội dung):\n" : ""}${knowledgeTitle(k)}\n  ${sourceLine(k.source)}`);
  const item = (text: string): FrameLine => ({ label: "repo-note", text });
  const head = header.split("\n").map((text): FrameLine => ({ label: "tool", text }));
  return frameItems("state", [...head, ...notes.map(item), ...unwritten.map(item), ...knowledge.map(item)], STATE_BYTES - reserveBytes, MORE, head.length);
}

const knowledgeTitle = (k: { kind: string; title: string }, max = SECTION_CHARS) => `- [${k.kind}] ${oneLine(k.title, max)}`;

/**
 * A recalled knowledge item: kind, title, its body (cut so the item always fits the block), staleness, source.
 * `ctx`: the checkout of the item's repo; null for a project-wide item.
 */
async function renderRecalledKnowledge(ctx: RepoContext | null, it: RecallItem): Promise<string> {
  const full = (it.body ?? it.snippet).split(/\r?\n/).filter((l) => l.trim() !== "").map((l) => `  ${l.trim()}`).join("\n");
  const cut = cutBytes(full, RECALL_BODY_BYTES);
  const lines = [knowledgeTitle({ kind: it.item_kind ?? it.kind, title: it.title })];
  if (full) lines.push(cut === full ? full : `${cut}…`);
  const stale = await knowledgeStale(ctx, it, it.refs?.files ?? []);
  if (stale) lines.push(`  ${stale}`);
  lines.push(`  ${sourceLine(it.source)}`);
  return lines.join("\n");
}

/** `ctx`: the checkout a note's staleness is counted in; a function when the items come from several repos. */
export async function renderRecall(ctx: RepoContext | ((it: RecallItem) => RepoContext), items: RecallItem[]): Promise<string> {
  const rendered = await Promise.all(items.map(async (it) => {
    if (it.kind === "knowledge") return renderRecalledKnowledge(it.source.repo ? (typeof ctx === "function" ? ctx(it) : ctx) : null, it);
    const lines = [`- [${it.kind}] ${oneLine(it.title)}`, `  ${oneLine(it.snippet)}`];
    if (it.note) lines.push(`  ${await localStale(typeof ctx === "function" ? ctx(it) : ctx, it.note)}`);
    lines.push(`  ${sourceLine(it.source)}`);
    return lines.join("\n");
  }));
  const head: FrameLine = { label: "tool", text: "# Context Hub: kết quả liên quan" };
  const lines = items.map((it, i): FrameLine => ({ label: it.kind === "note" || it.kind === "knowledge" ? "repo-note" : "tool", text: rendered[i]! }));
  return frameItems("recall", [head, ...lines], RECALL_BYTES, MORE, 1);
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

/** A knowledge item that names the file, as the file hint shows it: kind, title, first line of the body, staleness, source. */
async function renderHintKnowledge(ctx: RepoContext, k: KnowledgeFileLine, file: string): Promise<string> {
  const lines = [knowledgeTitle(k, HINT_LINE_CHARS)];
  if (k.first_line.trim()) lines.push(`  ${oneLine(k.first_line, HINT_LINE_CHARS)}`);
  const stale = await knowledgeStale(ctx, k, [file]);
  if (stale) lines.push(`  ${stale}`);
  lines.push(`  ${sourceLine(k.source)}`);
  return lines.join("\n");
}

/** `line` is the one decision, "tránh" or check-command line of the hub (at most 480 bytes), kept right under the header. */
export async function renderFileHint(ctx: RepoContext, f: FileView, line?: string): Promise<string> {
  const header = `# Context Hub: ${f.path}${f.features.length ? ` (${f.features.join(", ")})` : ""}`;
  const knowledge = await Promise.all((f.knowledge ?? []).map((k) => renderHintKnowledge(ctx, k, f.path)));
  const notes = await Promise.all(f.notes.map((n) => renderHintNote(ctx, n)));
  const item = (text: string): FrameLine => ({ label: "repo-note", text });
  const action: FrameLine[] = line ? [{ label: /^(quyết định|tránh): /.test(line) ? "repo-note" : "tool", text: line }] : [];
  const base: FrameLine[] = [{ label: "tool", text: header }, ...action, ...knowledge.map(item), ...notes.map(item)];
  const framed = (list: FrameLine[]) => frameItems("file", list, FILE_HINT_BYTES, MORE, 1 + action.length);
  let out = framed(base);
  if (out.includes(MORE)) return out;
  const list = [...base];
  for (const c of f.commits) { // commits only fill what the notes left over
    const line = `- ${c.hash.slice(0, 8)} ${c.date.slice(0, 10)} ${c.author}: ${oneLine(c.message)}\n  ${sourceLine(c.source)}`;
    const next = framed([...list, { label: "tool", text: line }]);
    if (next.includes(MORE)) break;
    list.push({ label: "tool", text: line });
    out = next;
  }
  return out;
}
