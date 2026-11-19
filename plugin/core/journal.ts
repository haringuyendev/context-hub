import { closeSync, linkSync, mkdirSync, openSync, readdirSync, statSync, unlinkSync, writeSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { hub } from "./hub.ts";
import { gitQuick, type RepoContext } from "./repo.ts";
import { commitStaged, flushRecords, mergePending, newEpoch, type SessionRecord } from "./session-log.ts";
import type { WorkNoteInput } from "./types.ts";

export type Journal = {
  session_id: string; started_at: string; start_head: string; start_dirty: string[];
  edited: string[]; injected: string[]; file_hinted: string[];
  last_note_at?: string; noted_files: string[]; noted_head?: string;
  /** Typed session records (session-log.ts), newest last; absent in a journal written before this field existed. */
  records?: SessionRecord[];
  /** How many records this session has produced so far; the record at index i of `records` has seq next_seq - records.length + i + 1. */
  next_seq?: number;
  /** A random id made with the journal. A journal that is lost and started again restarts `next_seq`, so the hub tells its records from the old ones by epoch + seq. */
  epoch?: string;
  /** Records refused by the pending-file caps of session-log.ts (count or size) since the journal began. */
  records_dropped?: number;
};

/** Only `[A-Za-z0-9_-]`, at most 100 characters, so a session id can never leave its directory. */
export const safeSessionId = (id: string): string => id.replace(/[^A-Za-z0-9_-]/g, "_").slice(0, 100);

const journalFile = (ctx: RepoContext, sessionId: string) => join(ctx.workdir, "sessions", `${safeSessionId(sessionId)}.json`);
const outboxDir = (ctx: RepoContext) => join(ctx.workdir, "outbox");

function writeAtomic(file: string, content: string): void {
  mkdirSync(dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
  writeFileSync(tmp, content);
  renameSync(tmp, file);
}

export function loadJournal(ctx: RepoContext, sessionId: string): Journal | null {
  try {
    const raw = JSON.parse(readFileSync(journalFile(ctx, sessionId), "utf8"));
    return raw && typeof raw === "object" ? (raw as Journal) : null;
  } catch {
    return null;
  }
}

/** Never throws: every hook calls it and none may fail. */
export function saveJournal(ctx: RepoContext, j: Journal): boolean {
  try {
    writeAtomic(journalFile(ctx, j.session_id), JSON.stringify(j));
    return true;
  } catch { return false; /* a lost journal write must not break a hook */ }
}

/** Plain repo-relative paths git reports as modified or untracked right now (NUL-separated, so no quoting). */
export async function dirtyFiles(root: string): Promise<string[]> {
  const out = await gitQuick(root, ["status", "--porcelain", "-z", "-uall"]);
  if (!out) return [];
  const records = out.split("\0");
  const paths: string[] = [];
  for (let i = 0; i < records.length; i++) {
    const rec = records[i];
    if (rec.length < 4) continue;
    paths.push(rec.slice(3));
    if (rec[0] === "R" || rec[0] === "C" || rec[1] === "R" || rec[1] === "C") i++; // the original path is its own record
  }
  return paths;
}

/**
 * Reloads the journal, applies a small change and writes it back, all synchronously: no await (so no network
 * wait) sits between the read and the write, and a concurrent hook's entries are kept, not overwritten.
 * Hooks are separate processes, so the read-modify-write runs under a lock file (see withLock); when the lock cannot be
 * taken within ~200 ms the change is skipped, never waited for.
 */
export function updateJournal(ctx: RepoContext, sessionId: string, change: (j: Journal) => void): Journal | null {
  return withLock(`${journalFile(ctx, sessionId)}.lock`, () => {
    const j = loadJournal(ctx, sessionId);
    if (!j) return null;
    j.file_hinted ??= []; // a journal written before this field existed
    const finishMerge = mergePending(ctx, j); // records hooks appended without the lock join the journal here
    change(j);
    if (saveJournal(ctx, j)) { // the appended files go, and the records are queued, only once the journal that holds their seq is saved
      finishMerge?.();
      commitStaged(ctx, j);
    }
    return j;
  });
}

const LOCK_WAIT_MS = 200;
const LOCK_STALE_MS = 2000;
const sleepSync = (ms: number) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/**
 * Runs `fn` while holding an exclusive lock file (cross-process: hooks are separate processes). The file holds a random
 * token and only its owner removes it. Waits up to ~200 ms; a lock older than 2 s is taken over by renaming it away
 * (the rename is the claim, so two waiters cannot both win). Any failure to create the lock other than "it exists"
 * (read-only folder, disk full, no handles) ends at once. When the lock cannot be taken in time `fn` is skipped and
 * null returned: a hook never blocks.
 */
export function withLock<T>(lock: string, fn: () => T | null): T | null {
  const end = Date.now() + LOCK_WAIT_MS;
  const token = `${process.pid}.${Math.random().toString(36).slice(2)}.${Date.now()}`;
  try { mkdirSync(dirname(lock), { recursive: true }); } catch { return null; }
  for (;;) {
    try {
      const fd = openSync(lock, "wx");
      try { writeSync(fd, token); } finally { closeSync(fd); }
      break;
    } catch (e: any) {
      if (e?.code !== "EEXIST") return null; // nothing here will get better within the wait
    }
    reapStale(lock);
    if (Date.now() >= end) return null;
    sleepSync(2 + Math.floor(Math.random() * 6));
  }
  try { return fn(); } finally {
    try { if (readFileSync(lock, "utf8") === token) unlinkSync(lock); } catch { /* already gone or taken over */ }
  }
}

/** Removes `lock` when it is older than the stale limit; the winner of the rename is the only one who removes it. */
function reapStale(lock: string): void {
  try {
    if (Date.now() - statSync(lock).mtimeMs <= LOCK_STALE_MS) return;
    const aside = `${lock}.stale.${process.pid}.${Math.random().toString(36).slice(2)}`;
    renameSync(lock, aside);
    try {
      if (Date.now() - statSync(aside).mtimeMs <= LOCK_STALE_MS) { // it was a fresh lock taken over just now: put it back if the place is free
        try { linkSync(aside, lock); } catch { /* someone else holds the place; the fresh lock's owner will find its token gone */ }
      }
    } finally { unlinkSync(aside); }
  } catch { /* gone, or another waiter won the rename */ }
}

/** The session's journal; an existing one is returned untouched (a resumed session or a hook that runs twice). */
export async function startJournal(ctx: RepoContext, sessionId: string): Promise<Journal> {
  const existing = loadJournal(ctx, sessionId);
  if (existing) return existing;
  const j: Journal = {
    session_id: sessionId, started_at: new Date().toISOString(), start_head: ctx.head, epoch: newEpoch(),
    start_dirty: ctx.git === false ? [] : await dirtyFiles(ctx.root), edited: [], injected: [], file_hinted: [], noted_files: [],
  };
  const raced = loadJournal(ctx, sessionId); // another hook may have created it while git status ran
  if (raced) return raced;
  saveJournal(ctx, j);
  return j;
}

export function outboxAdd(ctx: RepoContext, note: WorkNoteInput): void {
  try {
    writeAtomic(join(outboxDir(ctx), `${Date.now()}-${Math.random().toString(36).slice(2, 8)}.json`), JSON.stringify(note));
  } catch { /* a lost note must not break a hook */ }
}

/** Sends the queued notes, then the queued session records; returns how many notes the hub accepted. Failures stay queued. */
export async function outboxFlush(ctx: RepoContext): Promise<number> {
  const started = Date.now();
  const sent = await flushNotes(ctx, started);
  await flushRecords(ctx, started + 2000).catch(() => 0); // the same two seconds cover notes and records
  return sent;
}

async function flushNotes(ctx: RepoContext, started: number): Promise<number> {
  let names: string[];
  try {
    names = readdirSync(outboxDir(ctx)).filter((n) => n.endsWith(".json")).sort();
  } catch {
    return 0;
  }
  let sent = 0;
  for (const name of names) {
    const left = 2000 - (Date.now() - started); // a hook has two seconds at most, across all notes
    if (left <= 0) break;
    const file = join(outboxDir(ctx), name);
    let note: WorkNoteInput;
    try { note = JSON.parse(readFileSync(file, "utf8")); } catch { continue; }
    if (!(await hub("POST", "/api/note", note, left))) continue;
    try { rmSync(file, { force: true }); } catch { /* already sent */ }
    sent++;
  }
  return sent;
}
