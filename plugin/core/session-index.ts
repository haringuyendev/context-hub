import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { configDir } from "./config.ts";
import { safeSessionId } from "./journal.ts";

/**
 * Which repos a session has touched, kept beside the hub config (`<config dir>/sessions/<session_id>.json`, owner-only).
 * Holds roots and timestamps only. `unknown`: roots the hub did not know, with when that was last asked.
 */
type SessionIndex = {
  roots: Record<string, { touched_at: string; state_shown: boolean; state_tried_at?: string }>;
  unknown?: Record<string, string>;
  handoff_shown?: Record<string, boolean>;
  compactions?: number;
};

/** How long a root the hub did not know stays unasked: a repo enrolled meanwhile is picked up after this. */
const UNKNOWN_RETRY_MS = 10 * 60 * 1000;

const indexFile = (sessionId: string) => join(configDir(), "sessions", `${safeSessionId(sessionId)}.json`);

function load(sessionId: string): SessionIndex {
  try {
    const raw = JSON.parse(readFileSync(indexFile(sessionId), "utf8"));
    if (raw && typeof raw === "object" && raw.roots && typeof raw.roots === "object") return raw as SessionIndex;
  } catch { /* none yet, or unreadable: start empty */ }
  return { roots: {} };
}

/**
 * Reloads the index, applies a small change and writes it back atomically, all synchronously (no await between the
 * read and the write), as `updateJournal` does. Never throws: a lost write must not break a hook.
 */
function update<T>(sessionId: string, change: (ix: SessionIndex) => T): T {
  const ix = load(sessionId);
  const out = change(ix);
  try {
    const file = indexFile(sessionId);
    mkdirSync(join(configDir(), "sessions"), { recursive: true, mode: 0o700 });
    const tmp = `${file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
    writeFileSync(tmp, JSON.stringify(ix), { mode: 0o600 });
    renameSync(tmp, file);
  } catch { /* see above */ }
  return out;
}

/** Records a touch of `root`; `first` when the session had not touched it before. */
export function touchRepo(sessionId: string, root: string, now: Date): { first: boolean } {
  return update(sessionId, (ix) => {
    const entry = ix.roots[root];
    ix.roots[root] = { ...entry, touched_at: now.toISOString(), state_shown: entry?.state_shown ?? false };
    if (ix.unknown) delete ix.unknown[root];
    return { first: !entry };
  });
}

/** The roots the session touched, the most recent first. */
export function sessionRoots(sessionId: string): { root: string; touched_at: string }[] {
  return Object.entries(load(sessionId).roots)
    .map(([root, e]) => ({ root, touched_at: e.touched_at }))
    .sort((a, b) => b.touched_at.localeCompare(a.touched_at));
}

/** How long after a state fetch that failed the next one may be tried: a hub that keeps failing costs a call a minute, not one per touch. */
const STATE_RETRY_MS = 60 * 1000;

/**
 * Whether the state block of `root` is due (not shown yet, no try in the last minute); when it is, the try is recorded
 * in the same write, so two hooks at once do not both fetch it.
 */
export function claimStateAttempt(sessionId: string, root: string, now: Date): boolean {
  const due = (ix: SessionIndex) => {
    const entry = ix.roots[root];
    if (!entry || entry.state_shown) return false;
    const tried = Date.parse(entry.state_tried_at ?? "");
    return !(Number.isFinite(tried) && now.getTime() - tried < STATE_RETRY_MS);
  };
  if (!due(load(sessionId))) return false; // the usual case: one read, no write
  return update(sessionId, (ix) => {
    if (!due(ix)) return false;
    ix.roots[root]!.state_tried_at = now.toISOString();
    return true;
  });
}

export function markStateShown(sessionId: string, root: string): void {
  update(sessionId, (ix) => {
    const entry = ix.roots[root];
    if (entry) entry.state_shown = true;
  });
}

/** Whether the hub was asked about `root` in this session a short while ago and did not know it. */
export function recentlyUnknown(sessionId: string, root: string, now: Date): boolean {
  const at = Date.parse(load(sessionId).unknown?.[root] ?? "");
  return Number.isFinite(at) && now.getTime() - at < UNKNOWN_RETRY_MS;
}

export function markUnknown(sessionId: string, root: string, now: Date): void {
  update(sessionId, (ix) => { (ix.unknown ??= {})[root] = now.toISOString(); });
}

/**
 * Which handoff packets this session was already shown, by kind: `previous` (the last session at session start) and
 * `compact:<n>` (its own packet after its n-th compaction). Kept beside the roots, per session.
 */
export function handoffShown(sessionId: string, kind: string): boolean {
  return load(sessionId).handoff_shown?.[kind] === true;
}

export function markHandoffShown(sessionId: string, kind: string): void {
  update(sessionId, (ix) => { (ix.handoff_shown ??= {})[kind] = true; });
}

/** Counts one more compaction of the session and returns its number; a hub that was down at one compaction does not make the next one the same. */
export function nextCompaction(sessionId: string): number {
  return update(sessionId, (ix) => (ix.compactions = (ix.compactions ?? 0) + 1));
}
