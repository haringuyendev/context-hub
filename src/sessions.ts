/**
 * Session log: the typed records a plugin sends in batches (what the human asked, what the agent concluded, commands,
 * edits as file and line range, compactions). Every `text` and `file` passes the same secret masker the work notes use
 * before it is stored; records older than the window (365 days, `CTXHUB_SESSION_DAYS`) are deleted when the hub opens.
 * Only dev and admin read or write this log.
 */
import type { Database } from "bun:sqlite";
import { HttpError, type AuthUser } from "./auth.ts";
import { maskSessionText } from "./session-mask.ts";
import { findProject } from "./queries/common.ts";
import { logTool } from "./queries/history.ts";
import { ensureCandidateSchema, noteReversal } from "./candidates.ts";

export const DEFAULT_SESSION_DAYS = 365;
/** Most records one request may carry; the plugin sends batches of at most this many. */
export const MAX_BATCH_RECORDS = 200;
/** A stored `text` is cut here (the plugin cuts at 2000 characters; this only guards the table). */
const MAX_TEXT_CHARS = 8000;

export type RecordKind = "user" | "conclusion" | "command" | "edit" | "compaction";
export type SessionRecordIn = {
  /** With `epoch` (one per journal) and the session, the identity of a record: a reset journal restarts `seq` under a new epoch. */
  seq: number; epoch?: string; kind: RecordKind; label: "human" | "agent" | "tool" | "repo-note";
  text?: string; file?: string; line?: number; end_line?: number; exit_code?: number; at: string;
};
export type RecordsBody = {
  agent: string; session: string; project: string; repo: string; branch: string; head: string; records: SessionRecordIn[];
};

const KINDS: readonly string[] = ["user", "conclusion", "command", "edit", "compaction"];
const LABELS: readonly string[] = ["human", "agent", "tool", "repo-note"];

const SCHEMA = `
CREATE TABLE IF NOT EXISTS session (
  id INTEGER PRIMARY KEY, agent_session TEXT NOT NULL, agent TEXT NOT NULL, project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL, branch TEXT NOT NULL, head TEXT NOT NULL, started_at TEXT NOT NULL, last_at TEXT NOT NULL,
  UNIQUE (agent, agent_session, repo)
);
CREATE TABLE IF NOT EXISTS session_record (
  id INTEGER PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES session(id), seq INTEGER NOT NULL, kind TEXT NOT NULL,
  label TEXT NOT NULL, text TEXT, file TEXT, line INTEGER, end_line INTEGER, exit_code INTEGER, at TEXT NOT NULL,
  epoch TEXT NOT NULL DEFAULT '', received_at TEXT NOT NULL,
  UNIQUE (session_id, epoch, seq)
);
CREATE INDEX IF NOT EXISTS idx_session_record_received ON session_record(received_at);
CREATE INDEX IF NOT EXISTS idx_session_last ON session(last_at);
CREATE VIRTUAL TABLE IF NOT EXISTS session_record_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");
`;

export function ensureSessionSchema(db: Database): void {
  db.exec(SCHEMA);
  ensureCandidateSchema(db);
}

/** The retention window in days: `CTXHUB_SESSION_DAYS` when it is a positive number, else 365. */
export function sessionDays(): number {
  const n = Number(process.env.CTXHUB_SESSION_DAYS);
  return Number.isFinite(n) && n > 0 ? n : DEFAULT_SESSION_DAYS;
}

export const canReadSessions = (user: AuthUser): boolean => user.role === "dev" || user.role === "admin";

/**
 * Deletes records the hub received more than `days` ago and the sessions left empty; returns how many records went.
 * Server time decides, never the `at` a client wrote (a record dated in the future would never expire).
 */
export function purgeExpired(db: Database, now: Date, days = DEFAULT_SESSION_DAYS): number {
  const cutoff = new Date(now.getTime() - days * 86_400_000).toISOString();
  return db.transaction(() => {
    db.query("DELETE FROM session_record_fts WHERE rowid IN (SELECT id FROM session_record WHERE received_at < ?)").run(cutoff);
    const removed = db.query("DELETE FROM session_record WHERE received_at < ?").run(cutoff).changes;
    db.query("DELETE FROM session WHERE last_at < ? AND NOT EXISTS (SELECT 1 FROM session_record r WHERE r.session_id = session.id)").run(cutoff);
    // Candidates not accepted are session-derived text too; an accepted one became knowledge and stays.
    db.query("DELETE FROM candidate WHERE state IN ('pending','rejected') AND created_at < ?").run(cutoff);
    return removed;
  }).immediate();
}

/** Masking looks at no more than this many characters (its rules are not linear on adversarial text); the rest is not kept anyway. */
const MASK_WINDOW_CHARS = 16_384;
/** Raw characters at the end of a cut window that are never stored: a secret cut at the window edge may not match there. */
const MASK_EDGE_CHARS = 512;
/**
 * Masks the first window of `s`, then cuts to `max`; a cut that lands inside a marker goes before the marker.
 * When `s` is longer than the window, the output holds nothing from raw positions >= window - 512. Why this is safe:
 * every raw character emitted lies before that edge, and all rules ran on the whole window, so any secret that starts
 * before the edge was seen with at least 512 following characters (more than any rule needs to recognise it) and is
 * a marker; a secret that starts at or after the edge is dropped whole. Masking first and cutting the masked text to
 * 8,000 cannot do this, because markers shrink text and pull the cut window edge into the stored part.
 */
function maskAndCut(s: string, max: number): string {
  const window = s.slice(0, MASK_WINDOW_CHARS);
  const masked = maskSessionText(window, s.length > MASK_WINDOW_CHARS ? MASK_WINDOW_CHARS - MASK_EDGE_CHARS : window.length);
  if (masked.length <= max) return masked;
  const cut = masked.slice(0, max);
  const open = cut.lastIndexOf("[ctxhub:");
  return open > cut.lastIndexOf("]") ? cut.slice(0, open) : cut;
}
const PURGE_EVERY_MS = 60 * 60 * 1000;
const lastPurge = new WeakMap<Database, number>();

/** purgeExpired at most once an hour per database; every session read and the server timer call it, so an idle hub still forgets. */
export function purgeIfDue(db: Database, now: Date = new Date()): void {
  if (now.getTime() - (lastPurge.get(db) ?? 0) < PURGE_EVERY_MS) return;
  lastPurge.set(db, now.getTime());
  purgeExpired(db, now, sessionDays());
}

const str = (v: unknown, name: string): string => {
  if (typeof v !== "string" || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v;
};
const optInt = (v: unknown, name: string): number | null => {
  if (v === undefined || v === null) return null;
  if (typeof v !== "number" || !Number.isInteger(v)) throw new HttpError(422, `invalid_field:${name}`);
  return v;
};

/** One validated, masked row of a batch; null when the record itself is malformed (the rest of the batch still counts). */
function cleanRecord(r: SessionRecordIn) {
  try {
    return cleanOrThrow(r);
  } catch (e) {
    if (e instanceof HttpError) return null;
    throw e;
  }
}

function cleanOrThrow(r: SessionRecordIn) {
  if (r === null || typeof r !== "object") throw new HttpError(422, "invalid_field:records");
  if (!Number.isInteger(r.seq) || r.seq < 1) throw new HttpError(422, "invalid_field:seq");
  if (!KINDS.includes(r.kind)) throw new HttpError(422, "invalid_field:kind");
  if (!LABELS.includes(r.label)) throw new HttpError(422, "invalid_field:label");
  const when = typeof r.at === "string" ? new Date(r.at) : null;
  if (!when || Number.isNaN(when.getTime())) throw new HttpError(422, "invalid_field:at");
  if (r.text !== undefined && typeof r.text !== "string") throw new HttpError(422, "invalid_field:text");
  if (r.file !== undefined && typeof r.file !== "string") throw new HttpError(422, "invalid_field:file");
  if (r.epoch !== undefined && (typeof r.epoch !== "string" || r.epoch.length > 64)) throw new HttpError(422, "invalid_field:epoch");
  return {
    seq: r.seq, epoch: r.epoch ?? "", kind: r.kind, label: r.label, at: when.toISOString(),
    text: r.text === undefined ? null : maskAndCut(r.text, MAX_TEXT_CHARS),
    file: r.file === undefined ? null : maskAndCut(r.file, MAX_TEXT_CHARS),
    line: optInt(r.line, "line"), end_line: optInt(r.end_line, "end_line"), exit_code: optInt(r.exit_code, "exit_code"),
  };
}

/**
 * Stores a batch for one agent session. A record whose `seq` is already stored is skipped, so a resend changes nothing.
 * The tool log gets the counts and sizes of the batch, never its text.
 */
export function ingestRecords(db: Database, user: AuthUser, body: RecordsBody, now = new Date()): { stored: number; duplicates: number; rejected: number } {
  if (!canReadSessions(user)) throw new HttpError(403, `role ${user.role} không được phép`);
  const agent = str(body.agent, "agent");
  const session = str(body.session, "session");
  const repo = str(body.repo, "repo");
  const project = findProject(db, str(body.project, "project"));
  if (!project) throw new HttpError(404, "project_not_found");
  if (!Array.isArray(body.records) || body.records.length === 0) throw new HttpError(422, "missing_field:records");
  if (body.records.length > MAX_BATCH_RECORDS) throw new HttpError(422, "invalid_field:records");
  const cleaned = body.records.map(cleanRecord);
  const rows = cleaned.filter((r): r is NonNullable<typeof r> => r !== null);
  const rejected = cleaned.length - rows.length;
  const received = now.toISOString();
  purgeIfDue(db, now); // a long-running hub does not wait for a restart to forget
  if (rows.length === 0) {
    logTool(db, user.id, "session_records", { records: cleaned.length, bytes: Buffer.byteLength(JSON.stringify(body.records)), rejected }, 0);
    return { stored: 0, duplicates: 0, rejected };
  }
  const branch = typeof body.branch === "string" ? body.branch : "";
  const head = typeof body.head === "string" ? body.head : "";
  const first = rows.reduce((a, r) => (r.at < a ? r.at : a), rows[0]!.at);

  const result = db.transaction(() => {
    db.query(
      `INSERT INTO session(agent_session, agent, project_id, repo, branch, head, started_at, last_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(agent, agent_session, repo) DO UPDATE SET branch = excluded.branch, head = excluded.head,
         started_at = MIN(started_at, excluded.started_at), last_at = excluded.last_at`,
    ).run(session, agent, project.id, repo, branch, head, first, received); // last_at is server time: it decides when an empty session goes
    const id = (db.query("SELECT id FROM session WHERE agent = ? AND agent_session = ? AND repo = ?").get(agent, session, repo) as { id: number }).id;
    const insert = db.query(
      `INSERT OR IGNORE INTO session_record(session_id, seq, epoch, kind, label, text, file, line, end_line, exit_code, at, received_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    );
    const fts = db.query("INSERT INTO session_record_fts(rowid, text) VALUES (?, ?)");
    let stored = 0;
    for (const r of rows) {
      const res = insert.run(id, r.seq, r.epoch, r.kind, r.label, r.text, r.file, r.line, r.end_line, r.exit_code, r.at, received);
      if (res.changes === 0) continue;
      stored++;
      if (r.text) fts.run(Number(res.lastInsertRowid), r.text);
      // A stored (masked) sentence of the human or the agent that undoes an approach becomes a candidate; a resent record never gets here.
      if (r.text && (r.kind === "user" || r.kind === "conclusion")) {
        noteReversal(db, { projectId: project.id, repo, sessionId: id, recordId: Number(res.lastInsertRowid), text: r.text, now: received });
      }
    }
    return { stored, duplicates: rows.length - stored };
  }).immediate();

  logTool(db, user.id, "session_records", { records: cleaned.length, bytes: Buffer.byteLength(JSON.stringify(body.records)), rejected }, result.stored);
  return { ...result, rejected };
}

export type SessionView = {
  id: number; agent: string; agent_session: string; repo: string; branch: string; head: string; started_at: string; last_at: string;
  records: unknown[];
};

/** A stored session with its records in `seq` order (at most `limit`, from `from` on); null when there is none. */
export function getSession(db: Database, user: AuthUser, id: number, from = 0, limit = 500, now = new Date()): SessionView | null {
  if (!canReadSessions(user)) throw new HttpError(403, `role ${user.role} không được phép`);
  purgeIfDue(db, now);
  const s = db
    .query("SELECT id, agent, agent_session, repo, branch, head, started_at, last_at FROM session WHERE id = ?")
    .get(id) as Omit<SessionView, "records"> | null;
  if (!s) return null;
  const records = db
    .query("SELECT seq, epoch, kind, label, text, file, line, end_line, exit_code, at FROM session_record WHERE session_id = ? AND seq > ? ORDER BY id LIMIT ?")
    .all(id, from, limit);
  return { ...s, records };
}
