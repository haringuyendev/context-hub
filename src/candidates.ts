/**
 * Negative knowledge: a stored session sentence that says an approach was reverted becomes a pending candidate, with the
 * nearest earlier command (and its exit code) and the files edited just before it as evidence. A dev or admin accepts it
 * (it becomes a knowledge item that remembers its session) or rejects it. Only stored, masked text is ever looked at.
 */
import type { Database } from "bun:sqlite";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { putKnowledge, type KnowledgeKind, type KnowledgeRefs } from "./knowledge.ts";
import { listRepos } from "./repos.ts";

/** Whole words only (`(?<!\p{L})…(?!\p{L})`), any case. "lỗi", "hỏng", "failed" and "broken" are deliberately absent. */
const whole = (p: string): RegExp => new RegExp(`(?<!\\p{L})(?:${p})(?!\\p{L})`, "iu");
export const REVERSAL_PATTERNS: RegExp[] = [
  whole("đã\\s+revert"),
  whole("revert\\s+lại"),
  whole("rollback"),
  whole("bỏ\\s+cách\\s+này"),
  whole("quay\\s+lại\\s+cách\\s+cũ"),
  whole("không\\s+dùng\\s+[^.!?\\n]{1,80}?\\s+nữa"),
  whole("reverted"),
  whole("rolled\\s+back"),
  whole("gave\\s+up\\s+on"),
  whole("backed\\s+out"),
  whole("dropped\\s+the\\s+approach"),
];

/** True when `text` says an approach was undone. Curly apostrophes and composed/decomposed marks do not matter. */
export function detectReversal(text: string): boolean {
  const t = text.normalize("NFC").replace(/[‘’ʼ]/g, "'");
  return REVERSAL_PATTERNS.some((p) => p.test(t));
}

export type CandidateState = "pending" | "accepted" | "rejected";
export type Evidence = { command?: { text: string; exit_code: number | null }; files: string[] };
export type Candidate = {
  id: number; project_id: number; repo: string; session_id: number; record_id: number; text: string;
  evidence: Evidence; state: CandidateState; created_at: string;
};

/** How many records before the sentence are searched for edits. */
const EDIT_WINDOW = 10;
const MAX_COMMAND_CHARS = 200;

export function ensureCandidateSchema(db: Database): void {
  // No foreign keys: the session log expires on its own clock and a candidate keeps its own copy of the text.
  db.exec(`
CREATE TABLE IF NOT EXISTS candidate (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, repo TEXT NOT NULL, session_id INTEGER NOT NULL, record_id INTEGER NOT NULL,
  text TEXT NOT NULL, evidence_json TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','accepted','rejected')),
  created_at TEXT NOT NULL, UNIQUE (record_id)
);
CREATE INDEX IF NOT EXISTS idx_candidate_project ON candidate(project_id, state);
`);
}

type Rec = { kind: string; text: string | null; file: string | null; exit_code: number | null };

function evidenceBefore(db: Database, sessionId: number, recordId: number): Evidence {
  const command = db.query(
    "SELECT kind, text, file, exit_code FROM session_record WHERE session_id = ? AND id < ? AND kind = 'command' ORDER BY id DESC LIMIT 1",
  ).get(sessionId, recordId) as Rec | null;
  const recent = db.query(
    "SELECT kind, text, file, exit_code FROM session_record WHERE session_id = ? AND id < ? ORDER BY id DESC LIMIT ?",
  ).all(sessionId, recordId, EDIT_WINDOW) as Rec[];
  const files = [...new Set(recent.filter((r) => r.kind === "edit" && r.file).map((r) => r.file as string))];
  return {
    ...(command ? { command: { text: (command.text ?? "").slice(0, MAX_COMMAND_CHARS), exit_code: command.exit_code } } : {}),
    files,
  };
}

/** Called by `ingestRecords` for a newly stored `user` or `conclusion` record; does nothing when the text is no reversal. */
export function noteReversal(db: Database, a: { projectId: number; repo: string; sessionId: number; recordId: number; text: string; now: string }): boolean {
  if (!detectReversal(a.text)) return false;
  const evidence = evidenceBefore(db, a.sessionId, a.recordId);
  const res = db.query(
    `INSERT OR IGNORE INTO candidate(project_id, repo, session_id, record_id, text, evidence_json, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)`,
  ).run(a.projectId, a.repo, a.sessionId, a.recordId, a.text, JSON.stringify(evidence), a.now);
  return res.changes > 0;
}

type Row = Omit<Candidate, "evidence"> & { evidence_json: string };
const view = (r: Row): Candidate => {
  const { evidence_json, ...rest } = r;
  return { ...rest, evidence: JSON.parse(evidence_json) as Evidence };
};

export function listCandidates(db: Database, projectId: number, state?: CandidateState): Candidate[] {
  const rows = (state === undefined
    ? db.query("SELECT * FROM candidate WHERE project_id = ? ORDER BY id").all(projectId)
    : db.query("SELECT * FROM candidate WHERE project_id = ? AND state = ? ORDER BY id").all(projectId, state)) as Row[];
  return rows.map(view);
}

export function getCandidate(db: Database, id: number): Candidate | null {
  const r = db.query("SELECT * FROM candidate WHERE id = ?").get(id) as Row | null;
  return r ? view(r) : null;
}

export type AcceptExtra = {
  body?: string; key?: string; status?: "active" | "retired" | "rejected"; refs?: Partial<KnowledgeRefs>; agent?: string;
};

const evidenceLine = (e: Evidence): string => {
  const parts: string[] = [];
  if (e.command) parts.push(`lệnh gần nhất: ${e.command.text.split("\n")[0]} (mã thoát ${e.command.exit_code ?? "?"})`);
  if (e.files.length) parts.push(`file đã sửa: ${e.files.join(", ")}`);
  return parts.join("; ");
};

/** The candidate `id` of project `project` (slug); one of another project is reported as missing. */
function ownCandidate(db: Database, project: string, id: number): Candidate {
  const c = getCandidate(db, id);
  const p = db.query("SELECT id FROM projects WHERE slug = ?").get(project) as { id: number } | null;
  if (!c || !p || c.project_id !== p.id) throw new HttpError(404, "candidate_not_found");
  return c;
}

/**
 * Turns a pending candidate of `project` into a knowledge item (kind and title are the reviewer's) and returns its key. The
 * item names the session it came from and refs the edited files of the evidence. Role: dev or admin. Unless `extra.status`
 * says otherwise the item is active. The claim and the write share one transaction, so a refused write leaves the
 * candidate pending (the payload file putKnowledge writes under dataDir is outside SQLite and is not rolled back).
 */
export function acceptCandidate(
  db: Database, dataDir: string, user: AuthUser, project: string, id: number, kind: KnowledgeKind, title: string, extra: AcceptExtra = {},
): string {
  requireRole(user, "dev", "admin");
  return db.transaction(() => {
    const c = ownCandidate(db, project, id);
    if (db.query("UPDATE candidate SET state = 'accepted' WHERE id = ? AND state = 'pending'").run(id).changes === 0) {
      throw new HttpError(409, "candidate_not_pending");
    }
    const evidence = evidenceLine(c.evidence);
    const body = extra.body ?? (evidence ? `${c.text}\n\n${evidence}` : c.text).slice(0, 2000);
    const known = listRepos(db, project).some((r) => r.repo === c.repo);
    const files = [...new Set([...(extra.refs?.files ?? []), ...c.evidence.files])];
    const done = putKnowledge(db, dataDir, user, {
      project, ...(known ? { repo: c.repo } : {}), ...(extra.key ? { key: extra.key } : {}), kind, title, body,
      ...(extra.status ? { status: extra.status } : {}), ...(extra.agent ? { agent: extra.agent } : {}),
      refs: { files, features: extra.refs?.features, tickets: extra.refs?.tickets },
    }, { sourceSession: c.session_id });
    return done.key;
  }).immediate();
}

/** Marks a pending candidate of `project` rejected; nothing else is created. Role: dev or admin. */
export function rejectCandidate(db: Database, user: AuthUser, project: string, id: number): void {
  requireRole(user, "dev", "admin");
  ownCandidate(db, project, id);
  if (db.query("UPDATE candidate SET state = 'rejected' WHERE id = ? AND state = 'pending'").run(id).changes === 0) {
    throw new HttpError(409, "candidate_not_pending");
  }
}
