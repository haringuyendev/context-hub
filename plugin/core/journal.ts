import { mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { hub } from "./hub.ts";
import { gitQuick, type RepoContext } from "./repo.ts";
import type { WorkNoteInput } from "./types.ts";

export type Journal = {
  session_id: string; started_at: string; start_head: string; start_dirty: string[];
  edited: string[]; injected: string[]; file_hinted: string[];
  last_note_at?: string; noted_files: string[]; noted_head?: string;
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

export function saveJournal(ctx: RepoContext, j: Journal): void {
  writeAtomic(journalFile(ctx, j.session_id), JSON.stringify(j));
}

/** Paths git reports as modified or untracked right now. */
async function dirtyFiles(root: string): Promise<string[]> {
  const out = await gitQuick(root, ["status", "--porcelain"]);
  if (!out) return [];
  return out.split("\n").map((l) => l.slice(3).trim()).filter(Boolean);
}

export async function startJournal(ctx: RepoContext, sessionId: string): Promise<Journal> {
  const j: Journal = {
    session_id: sessionId, started_at: new Date().toISOString(), start_head: ctx.head,
    start_dirty: await dirtyFiles(ctx.root), edited: [], injected: [], file_hinted: [], noted_files: [],
  };
  saveJournal(ctx, j);
  return j;
}

export function outboxAdd(ctx: RepoContext, note: WorkNoteInput): void {
  try {
    writeAtomic(join(outboxDir(ctx), `${Date.now()}-${Math.random().toString(36).slice(2, 8)}.json`), JSON.stringify(note));
  } catch { /* a lost note must not break a hook */ }
}

/** Sends the queued notes; returns how many the hub accepted. Failures stay queued. */
export async function outboxFlush(ctx: RepoContext): Promise<number> {
  let names: string[];
  try {
    names = readdirSync(outboxDir(ctx)).filter((n) => n.endsWith(".json")).sort();
  } catch {
    return 0;
  }
  const started = Date.now();
  let sent = 0;
  for (const name of names) {
    if (Date.now() - started > 2000) break; // a hook has two seconds at most
    const file = join(outboxDir(ctx), name);
    let note: WorkNoteInput;
    try { note = JSON.parse(readFileSync(file, "utf8")); } catch { continue; }
    if (!(await hub("POST", "/api/note", note))) continue;
    try { rmSync(file, { force: true }); } catch { /* already sent */ }
    sent++;
  }
  return sent;
}
