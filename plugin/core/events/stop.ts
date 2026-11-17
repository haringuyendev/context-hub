import { readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { engineModule } from "../config.ts";
import { outboxAdd, outboxFlush, safeSessionId, updateJournal, type Journal } from "../journal.ts";
import type { RepoContext } from "../repo.ts";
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

/** The ask to write a work note when this session has un-noted work and the last ask is 30 minutes or more ago. */
export async function workNoteAsk(ctx: RepoContext, j: Journal, now: Date): Promise<string | null> {
  const last = j.last_note_at ? Date.parse(j.last_note_at) : NaN;
  if (Number.isFinite(last) && now.getTime() - last < NOTE_INTERVAL_MS) return null;
  const work = unnoted(await sessionWork(ctx, withNoteFields(j)), withNoteFields(j));
  if (work.files.length === 0 && work.commits.length === 0) return null;
  updateJournal(ctx, j.session_id, (cur) => { cur.last_note_at = now.toISOString(); });
  return [
    `Phiên này có việc chưa ghi chú (${work.files.length} file, ${work.commits.length} commit). Trước khi dừng, hãy viết ghi chú làm việc cho phiên sau:`,
    `1. Tạo file ${pendingNoteFile(ctx, j.session_id)} theo mẫu ${TEMPLATE}: đủ 6 mục, tổng tối đa 2.000 ký tự.`,
    `   ${NOTE_RULE}`,
    "2. Không cần gọi tool để nộp: file được nộp ở lần dừng lượt kế tiếp. Danh sách file đã sửa do hook tự ghi.",
  ].join("\n");
}
