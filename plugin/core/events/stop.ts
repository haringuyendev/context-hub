import { existsSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { engineModule } from "../config.ts";
import { outboxAdd, outboxFlush, safeSessionId, updateJournal, type Journal } from "../journal.ts";
import { realPath, resolveRepo, type RepoContext } from "../repo.ts";
import { sessionRoots } from "../session-index.ts";
import type { NoteRefs, NoteSections, WorkNoteInput } from "../types.ts";
import { noteRefs, sessionWork, unnoted, type SessionWork } from "../work.ts";

export const NOTE_INTERVAL_MS = 30 * 60 * 1000;
/** Same titles as src/notes.ts; tests/plugin-stop.test.ts fails when they drift. */
export const SECTION_TITLES: Record<keyof NoteSections, string> = {
  doing: "Đang làm dở",
  done: "Đã xong",
  decisions: "Quyết định và lý do",
  abandoned: "Đã thử rồi bỏ",
  pointers: "Chỗ cần biết",
  next: "Bước tiếp theo",
};
/** The six sections together, in characters (code points); the server rejects more. */
const MAX_PROSE_CHARS = 2000;
const TEMPLATE = resolve(import.meta.dir, "..", "..", "templates", "work-note.md");
const NOTE_RULE =
  "Chỉ dựa trên việc đã làm; không trích nguyên văn hội thoại; không chép token, mật khẩu, chuỗi kết nối hay dữ liệu bệnh nhân.";
const KEYS = Object.keys(SECTION_TITLES) as (keyof NoteSections)[];

type Secrets = {
  redactLines(text: string, marker: (rule: string) => string): { text: string; hits: unknown[] };
  scanSecrets(text: string): unknown[];
};

export const pendingNoteFile = (ctx: RepoContext, sessionId: string): string =>
  join(ctx.workdir, "notes", `${safeSessionId(sessionId)}.md`);

/** Sections found by title anywhere in `raw` (order and missing titles do not matter, a repeated title replaces); null when all are empty. */
function readSections(raw: string): NoteSections | null {
  const byTitle = new Map(KEYS.map((k) => [SECTION_TITLES[k], k] as const));
  const lines: Record<string, string[]> = {};
  let current: keyof NoteSections | null = null;
  for (const line of raw.replace(/<!--[\s\S]*?-->/g, "").split(/\r?\n/)) {
    const key = byTitle.get(/^##\s+(.+?)\s*$/.exec(line)?.[1] ?? "");
    if (key) { current = key; lines[key] = []; } else if (current) lines[current].push(line);
  }
  const sections = Object.fromEntries(KEYS.map((k) => [k, (lines[k] ?? []).join("\n").trim()])) as NoteSections;
  return KEYS.some((k) => sections[k] !== "") ? sections : null;
}

/** Whole sections up to the limit; the first one that does not fit and everything after it are left empty. A first section alone over the limit is cut. */
function fitToLimit(sections: NoteSections): NoteSections {
  const out = Object.fromEntries(KEYS.map((k) => [k, ""])) as NoteSections;
  let total = 0;
  for (const k of KEYS) {
    const chars = [...sections[k]];
    if (total + chars.length > MAX_PROSE_CHARS) {
      if (total === 0) out[k] = chars.slice(0, MAX_PROSE_CHARS).join("");
      break;
    }
    out[k] = sections[k];
    total += chars.length;
  }
  return out;
}

const redactionMarker = (rule: string) => `[ctxhub: redacted ${rule}]`;

/** Queues `note` in the outbox first (so a hook killed mid-request loses nothing), then sends what is queued. */
export async function submitNote(ctx: RepoContext, note: WorkNoteInput): Promise<void> {
  outboxAdd(ctx, note);
  await outboxFlush(ctx);
}

/** The fields every note of this session shares. */
export function noteBase(ctx: RepoContext, j: Journal, work: SessionWork, refs: NoteRefs): Omit<WorkNoteInput, "auto" | "sections"> {
  return {
    project: ctx.cfg.project, repo: ctx.cfg.repo, branch: ctx.branch, commit: ctx.head,
    session_id: j.session_id, dirty: work.dirty, refs,
  };
}

export const loadSecrets = (): Promise<Secrets | null> => engineModule<Secrets>("secrets");

/** Refs without values that look like secrets (the server drops them too); unchanged when the scan is not available. */
export function cleanRefs(refs: NoteRefs, secrets: Secrets | null): NoteRefs {
  if (!secrets) return refs;
  const ok = (v: string) => secrets.scanSecrets(v).length === 0;
  return { files: refs.files.filter(ok), symbols: refs.symbols.filter(ok), features: refs.features.filter(ok), tickets: refs.tickets.filter(ok) };
}

/** Marks `work` as covered by a note: its files, and the newest commit. */
export function markNoted(ctx: RepoContext, j: Journal, work: SessionWork): void {
  updateJournal(ctx, j.session_id, (cur) => {
    cur.noted_files = [...new Set([...(cur.noted_files ?? []), ...work.files])];
    cur.noted_head = work.commits[0] ?? cur.noted_head;
  });
}

/** What the journal says about notes, with fields older journals lack filled in. */
export const withNoteFields = (j: Journal): Journal => ({ ...j, noted_files: j.noted_files ?? [] });

/**
 * Submits the note file the agent wrote for this session: its sections plus the mechanical references,
 * secrets masked, cut to the limit. True when a note was queued or sent.
 */
export async function collectPendingNote(ctx: RepoContext, j: Journal): Promise<boolean> {
  const file = pendingNoteFile(ctx, j.session_id);
  let raw: string;
  try { raw = readFileSync(file, "utf8"); } catch { return false; }
  const sections = readSections(raw);
  if (!sections) { rmSync(file, { force: true }); return false; }

  const work = await sessionWork(ctx, withNoteFields(j));
  const secrets = await loadSecrets();
  const refs = await noteRefs(ctx, work);
  let note: WorkNoteInput;
  if (secrets) {
    const masked = Object.fromEntries(KEYS.map((k) => [k, secrets.redactLines(sections[k], redactionMarker).text])) as NoteSections;
    note = { ...noteBase(ctx, j, work, cleanRefs(refs, secrets)), auto: false, sections: fitToLimit(masked) };
  } else {
    // without the engine's secret scan the prose cannot be checked, so only the files are sent
    note = { ...noteBase(ctx, j, work, refs), auto: true };
  }
  outboxAdd(ctx, note);
  rmSync(file, { force: true });
  markNoted(ctx, j, work);
  await outboxFlush(ctx);
  return true;
}

/** A repo whose un-noted work is due for a note: what the ask names. */
export type DueNote = { ctx: RepoContext; sessionId: string; files: number; commits: number };

/** Whether this repo has un-noted work and its last ask is 30 minutes or more ago. Writes nothing. */
export async function dueNote(ctx: RepoContext, j: Journal, now: Date): Promise<DueNote | null> {
  const last = j.last_note_at ? Date.parse(j.last_note_at) : NaN;
  if (Number.isFinite(last) && now.getTime() - last < NOTE_INTERVAL_MS) return null;
  const work = unnoted(await sessionWork(ctx, withNoteFields(j)), withNoteFields(j));
  if (work.files.length === 0 && work.commits.length === 0) return null;
  return { ctx, sessionId: j.session_id, files: work.files.length, commits: work.commits.length };
}

/**
 * One ask naming every due repo, each with its own note file; records the ask in each named repo's journal.
 * Synchronous, so a hook cut short by its budget never marks a repo it did not ask about.
 */
export function workNoteAskFor(due: DueNote[], now: Date): string | null {
  if (due.length === 0) return null;
  for (const d of due) updateJournal(d.ctx, d.sessionId, (cur) => { cur.last_note_at = now.toISOString(); });
  const tail = [
    `   ${NOTE_RULE}`,
    "2. Không cần gọi tool để nộp: file được nộp ở lần dừng lượt kế tiếp. Danh sách file đã sửa do hook tự ghi.",
  ];
  if (due.length === 1) {
    const [d] = due;
    return [
      `Phiên này có việc chưa ghi chú (${d.files} file, ${d.commits} commit). Trước khi dừng, hãy viết ghi chú làm việc cho phiên sau:`,
      `1. Tạo file ${pendingNoteFile(d.ctx, d.sessionId)} theo mẫu ${TEMPLATE}: đủ 6 mục, tổng tối đa 2.000 ký tự.`,
      ...tail,
    ].join("\n");
  }
  return [
    `Phiên này có việc chưa ghi chú ở ${due.length} repo. Trước khi dừng, hãy viết ghi chú làm việc cho phiên sau, mỗi repo một file:`,
    ...due.map((d) => `- ${d.ctx.cfg.project}/${d.ctx.cfg.repo}: ${d.files} file → ${pendingNoteFile(d.ctx, d.sessionId)}`),
    `1. Mỗi file theo mẫu ${TEMPLATE}, chỉ ghi việc của repo đó: đủ 6 mục, tổng tối đa 2.000 ký tự.`,
    ...tail,
  ].join("\n");
}

/** How many repos one stop handles: each costs git processes, and the stop has 2 seconds in all (R17, R27). */
export const MAX_REPOS_PER_STOP = 5;

/**
 * The repos of this session the hub knows: the session folder's repo, then the roots the session touched, most recent
 * first, each once, at most `limit`. A root that is gone or that cannot be resolved is skipped.
 */
export async function touchedRepos(cwd: string, sessionId: string, limit: number): Promise<RepoContext[]> {
  const out: RepoContext[] = [];
  const seen = new Set<string>();
  const add = (ctx: RepoContext | null) => {
    if (!ctx || out.length >= limit) return;
    const keys = [realPath(ctx.root), resolve(ctx.workdir)]; // a shared workdir is one journal
    if (keys.some((k) => seen.has(k))) return;
    keys.forEach((k) => seen.add(k));
    out.push(ctx);
  };
  add(await resolveRepo(cwd));
  const roots = sessionRoots(sessionId).map((r) => realPath(r.root)).filter((r) => !seen.has(r) && existsSync(r));
  for (let i = 0; i < roots.length && out.length < limit; ) {
    const batch = roots.slice(i, i + limit - out.length);
    i += batch.length;
    (await Promise.all(batch.map((root) => resolveRepo(root)))).forEach(add);
  }
  return out;
}

export const sessionRepos = (cwd: string, sessionId: string): Promise<RepoContext[]> =>
  touchedRepos(cwd, sessionId, MAX_REPOS_PER_STOP);
