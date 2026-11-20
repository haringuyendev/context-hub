import { existsSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { engineModule } from "../config.ts";
import { loadJournal, outboxAdd, outboxFlush, safeSessionId, updateJournal, type Journal } from "../journal.ts";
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
const KNOWLEDGE_ASK =
  "3. Quyết định hoặc quy ước dùng lâu dài thì ghi thêm thành mục tri thức bằng tool MCP hub_submit (kind \"knowledge\", xem skill remember), không chỉ ghi vào file ghi chú.";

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

/** The fields every note of this session shares; `agent` is the id of the adapter in use. */
export function noteBase(ctx: RepoContext, j: Journal, work: SessionWork, refs: NoteRefs, agent?: string): Omit<WorkNoteInput, "auto" | "sections"> {
  return {
    project: ctx.cfg.project, repo: ctx.cfg.repo, branch: ctx.branch, commit: ctx.head,
    session_id: j.session_id, dirty: work.dirty, refs, ...(agent ? { agent } : {}),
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
export async function collectPendingNote(ctx: RepoContext, j: Journal, flush = true, agent?: string): Promise<boolean> {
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
    note = { ...noteBase(ctx, j, work, cleanRefs(refs, secrets), agent), auto: false, sections: fitToLimit(masked) };
  } else {
    // without the engine's secret scan the prose cannot be checked, so only the files are sent
    note = { ...noteBase(ctx, j, work, refs, agent), auto: true };
  }
  outboxAdd(ctx, note);
  rmSync(file, { force: true });
  markNoted(ctx, j, work);
  if (flush) await outboxFlush(ctx);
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
    KNOWLEDGE_ASK,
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

/** How many repos one ask names: each costs git processes, and the stop has 2 seconds in all (R17, R27). */
export const MAX_REPOS_PER_STOP = 5;

/** A root of this session, known without any process: where its journal and note file live, when it was last touched. */
type Touched = { root: string; workdir: string; touchedAt: string; resolved?: RepoContext };

/** Only the workdir is needed to read a journal or find a note file; same rule as repo.ts. */
const lightContext = (t: Touched) => ({ root: t.root, workdir: t.workdir }) as RepoContext;

/** The session folder's repo (already resolved, may be null) and every existing root in the session index, each once. */
function touchedRoots(own: RepoContext | null, sessionId: string): Touched[] {
  const index = sessionRoots(sessionId).map((r) => ({ root: realPath(r.root), touchedAt: r.touched_at }));
  const out: Touched[] = [];
  const seen = new Set<string>();
  const add = (root: string, touchedAt: string, resolved?: RepoContext) => {
    const workdir = resolve(resolved?.workdir ?? (process.env.CTXHUB_WORKDIR || join(root, ".ctxhub")));
    if (seen.has(root) || seen.has(workdir) || !existsSync(root)) return; // a shared workdir is one journal
    seen.add(root);
    seen.add(workdir);
    out.push({ root, workdir, touchedAt, resolved });
  };
  if (own) {
    const root = realPath(own.root);
    add(root, index.find((r) => r.root === root)?.touchedAt ?? "", own);
  }
  for (const r of index) add(r.root, r.touchedAt);
  return out;
}

const contextOf = async (t: Touched): Promise<RepoContext | null> => t.resolved ?? (t.resolved = (await resolveRepo(t.root)) ?? undefined) ?? null;

/** Every repo of this session the hub knows (session folder's first), no cap: for the session-end job. */
export async function touchedRepos(cwd: string, sessionId: string): Promise<RepoContext[]> {
  const roots = touchedRoots(await resolveRepo(cwd), sessionId);
  return (await Promise.all(roots.map(contextOf))).filter((c): c is RepoContext => c !== null);
}

/** Edited files the journal has not seen in a note yet: a candidate for the ask, found without git. */
function hasUnnotedEdits(j: Journal): boolean {
  const noted = new Set(j.noted_files ?? []);
  return j.edited.some((f) => !noted.has(f));
}

const askedAt = (j: Journal): number => {
  const t = j.last_note_at ? Date.parse(j.last_note_at) : NaN;
  return Number.isFinite(t) ? t : -Infinity;
};

/**
 * What one stop does for every repo of the session:
 * - submits (queues) the pending note file of every touched repo, no cap; the network send is left to `flush`;
 * - unless `active`, finds the repos due for an ask, at most `MAX_REPOS_PER_STOP`: repos with un-noted edits (and the
 *   session folder's repo, which may have only commits) whose last ask is 30 minutes or more ago, never asked first,
 *   then the longest ago, then the most recent work. A session commit in another repo without an edit is left to the
 *   automatic note at session end.
 */
export async function stopWork(
  cwd: string, sessionId: string, active: boolean, now: Date, agent?: string,
): Promise<{ due: DueNote[]; flush: () => Promise<void> }> {
  const own = await resolveRepo(cwd);
  const roots = touchedRoots(own, sessionId);
  const collected: RepoContext[] = [];
  await Promise.all(roots.map(async (t) => {
    try {
      if (!existsSync(pendingNoteFile(lightContext(t), sessionId))) return;
      const ctx = await contextOf(t);
      const j = ctx && loadJournal(ctx, sessionId);
      if (ctx && j && await collectPendingNote(ctx, j, false, agent)) collected.push(ctx);
    } catch { /* one repo failing does not stop the others */ }
  }));
  const flush = async () => { await Promise.all(collected.map((ctx) => outboxFlush(ctx))); };
  if (active) return { due: [], flush };

  const ownRoot = own && realPath(own.root);
  const candidates = roots
    .map((t) => ({ t, j: loadJournal(lightContext(t), sessionId) }))
    .filter((c): c is { t: Touched; j: Journal } => c.j !== null && (c.t.root === ownRoot || hasUnnotedEdits(c.j)))
    .filter((c) => now.getTime() - askedAt(c.j) >= NOTE_INTERVAL_MS)
    .sort((a, b) => askedAt(a.j) - askedAt(b.j) || b.t.touchedAt.localeCompare(a.t.touchedAt));
  const due: DueNote[] = [];
  for (let i = 0; i < candidates.length && due.length < MAX_REPOS_PER_STOP; ) {
    const batch = candidates.slice(i, i + MAX_REPOS_PER_STOP - due.length);
    i += batch.length;
    const found = await Promise.all(batch.map(async ({ t }) => {
      try {
        const ctx = await contextOf(t);
        const j = ctx && loadJournal(ctx, sessionId);
        return ctx && j ? await dueNote(ctx, j, now) : null;
      } catch {
        return null;
      }
    }));
    due.push(...found.filter((d): d is DueNote => d !== null));
  }
  return { due, flush };
}
