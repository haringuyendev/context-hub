/**
 * Session log: the typed records a plugin sends in batches (what the human asked, what the agent concluded, commands,
 * edits as file and line range, compactions). Every `text` and `file` passes the same secret masker the work notes use
 * before it is stored; records older than the window (365 days, `CTXHUB_SESSION_DAYS`) are deleted when the hub opens.
 * Only dev and admin read or write this log.
 */
import type { Database } from "bun:sqlite";
import { redactLines } from "../engine/secrets.ts";
import { HttpError, type AuthUser } from "./auth.ts";
import { redactionMarker } from "./notes.ts";
import { findProject } from "./queries/common.ts";
import { logTool } from "./queries/history.ts";

export const DEFAULT_SESSION_DAYS = 365;
/** Most records one request may carry; the plugin sends batches of at most this many. */
export const MAX_BATCH_RECORDS = 200;
/** A stored `text` is cut here (the plugin cuts at 2000 characters; this only guards the table). */
const MAX_TEXT_CHARS = 8000;

export type RecordKind = "user" | "conclusion" | "command" | "edit" | "compaction";
export type SessionRecordIn = {
  seq: number; kind: RecordKind; label: "human" | "agent" | "tool" | "repo-note";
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
  UNIQUE (session_id, seq)
);
CREATE INDEX IF NOT EXISTS idx_session_record_at ON session_record(at);
CREATE VIRTUAL TABLE IF NOT EXISTS session_record_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");
`;

export function ensureSessionSchema(db: Database): void {
  db.exec(SCHEMA);
}

/** The retention window in days: `CTXHUB_SESSION_DAYS` when it is a positive number, else 365. */
export function sessionDays(): number {
  const n = Number(process.env.CTXHUB_SESSION_DAYS);
  return Number.isFinite(n) && n > 0 ? n : DEFAULT_SESSION_DAYS;
}

export const canReadSessions = (user: AuthUser): boolean => user.role === "dev" || user.role === "admin";

/** Deletes records older than `days` (by their own time) and the sessions left empty; returns how many records went. */
export function purgeExpired(db: Database, now: Date, days = DEFAULT_SESSION_DAYS): number {
  const cutoff = new Date(now.getTime() - days * 86_400_000).toISOString();
  return db.transaction(() => {
    db.query("DELETE FROM session_record_fts WHERE rowid IN (SELECT id FROM session_record WHERE at < ?)").run(cutoff);
    const removed = db.query("DELETE FROM session_record WHERE at < ?").run(cutoff).changes;
    db.query("DELETE FROM session WHERE last_at < ? AND NOT EXISTS (SELECT 1 FROM session_record r WHERE r.session_id = session.id)").run(cutoff);
    return removed;
  }).immediate();
}

const mask = (text: string): string => redactLines(text, redactionMarker).text;

const str = (v: unknown, name: string): string => {
  if (typeof v !== "string" || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v;
};
const optInt = (v: unknown, name: string): number | null => {
  if (v === undefined || v === null) return null;
  if (typeof v !== "number" || !Number.isInteger(v)) throw new HttpError(422, `invalid_field:${name}`);
  return v;
};

/** One validated, masked row of a batch. */
function cleanRecord(r: SessionRecordIn) {
  if (r === null || typeof r !== "object") throw new HttpError(422, "invalid_field:records");
  if (!Number.isInteger(r.seq) || r.seq < 1) throw new HttpError(422, "invalid_field:seq");
  if (!KINDS.includes(r.kind)) throw new HttpError(422, "invalid_field:kind");
  if (!LABELS.includes(r.label)) throw new HttpError(422, "invalid_field:label");
  const when = typeof r.at === "string" ? new Date(r.at) : null;
  if (!when || Number.isNaN(when.getTime())) throw new HttpError(422, "invalid_field:at");
  if (r.text !== undefined && typeof r.text !== "string") throw new HttpError(422, "invalid_field:text");
  if (r.file !== undefined && typeof r.file !== "string") throw new HttpError(422, "invalid_field:file");
  return {
    seq: r.seq, kind: r.kind, label: r.label, at: when.toISOString(),
    text: r.text === undefined ? null : mask(r.text.slice(0, MAX_TEXT_CHARS)),
    file: r.file === undefined ? null : mask(r.file),
    line: optInt(r.line, "line"), end_line: optInt(r.end_line, "end_line"), exit_code: optInt(r.exit_code, "exit_code"),
  };
}

/**
 * Stores a batch for one agent session. A record whose `seq` is already stored is skipped, so a resend changes nothing.
 * The tool log gets the counts and sizes of the batch, never its text.
 */
export function ingestRecords(db: Database, user: AuthUser, body: RecordsBody): { stored: number; duplicates: number } {
  if (!canReadSessions(user)) throw new HttpError(403, `role ${user.role} không được phép`);
  const agent = str(body.agent, "agent");
  const session = str(body.session, "session");
  const repo = str(body.repo, "repo");
  const project = findProject(db, str(body.project, "project"));
  if (!project) throw new HttpError(404, "project_not_found");
  if (!Array.isArray(body.records) || body.records.length === 0) throw new HttpError(422, "missing_field:records");
  if (body.records.length > MAX_BATCH_RECORDS) throw new HttpError(422, "invalid_field:records");
  const rows = body.records.map(cleanRecord);
  const branch = typeof body.branch === "string" ? body.branch : "";
  const head = typeof body.head === "string" ? body.head : "";
  const first = rows.reduce((a, r) => (r.at < a ? r.at : a), rows[0]!.at);
  const last = rows.reduce((a, r) => (r.at > a ? r.at : a), rows[0]!.at);

  const result = db.transaction(() => {
    db.query(
      `INSERT INTO session(agent_session, agent, project_id, repo, branch, head, started_at, last_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(agent, agent_session, repo) DO UPDATE SET branch = excluded.branch, head = excluded.head,
         started_at = MIN(started_at, excluded.started_at), last_at = MAX(last_at, excluded.last_at)`,
    ).run(session, agent, project.id, repo, branch, head, first, last);
    const id = (db.query("SELECT id FROM session WHERE agent = ? AND agent_session = ? AND repo = ?").get(agent, session, repo) as { id: number }).id;
    const insert = db.query(
      `INSERT OR IGNORE INTO session_record(session_id, seq, kind, label, text, file, line, end_line, exit_code, at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    );
    const fts = db.query("INSERT INTO session_record_fts(rowid, text) VALUES (?, ?)");
    let stored = 0;
    for (const r of rows) {
      const res = insert.run(id, r.seq, r.kind, r.label, r.text, r.file, r.line, r.end_line, r.exit_code, r.at);
      if (res.changes === 0) continue;
      stored++;
      if (r.text) fts.run(Number(res.lastInsertRowid), r.text);
    }
    return { stored, duplicates: rows.length - stored };
  }).immediate();

  logTool(db, user.id, "session_records", { records: rows.length, bytes: Buffer.byteLength(JSON.stringify(body.records)) }, result.stored);
  return result;
}

export type SessionView = {
  id: number; agent: string; agent_session: string; repo: string; branch: string; head: string; started_at: string; last_at: string;
  records: unknown[];
};

/** A stored session with its records in `seq` order (at most `limit`, from `from` on); null when there is none. */
export function getSession(db: Database, user: AuthUser, id: number, from = 0, limit = 500): SessionView | null {
  if (!canReadSessions(user)) throw new HttpError(403, `role ${user.role} không được phép`);
  const s = db
    .query("SELECT id, agent, agent_session, repo, branch, head, started_at, last_at FROM session WHERE id = ?")
    .get(id) as Omit<SessionView, "records"> | null;
  if (!s) return null;
  const records = db
    .query("SELECT seq, kind, label, text, file, line, end_line, exit_code, at FROM session_record WHERE session_id = ? AND seq > ? ORDER BY seq LIMIT ?")
    .all(id, from, limit);
  return { ...s, records };
}
