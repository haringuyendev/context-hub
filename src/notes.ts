import type { Database } from "bun:sqlite";
import { loadConfig } from "../engine/config.ts";
import { extractFeatureCodes } from "../engine/features.ts";
import { redactLines, scanSecrets } from "../engine/secrets.ts";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { storeSubmission } from "./ingest.ts";

export type NoteRefs = { files: string[]; symbols: string[]; features: string[]; tickets: string[] };
export type NoteSections = { doing: string; done: string; decisions: string; abandoned: string; pointers: string; next: string };
export type WorkNoteInput = {
  project: string; repo: string; branch: string; commit: string; session_id: string;
  auto: boolean; dirty: boolean; refs: NoteRefs; sections?: NoteSections;
  /** Which agent wrote the note (`claude-code`, `codex`); informational only, never used to filter. */
  agent?: string;
};

export const SECTION_TITLES: Record<keyof NoteSections, string> = {
  doing: "Đang làm dở",
  done: "Đã xong",
  decisions: "Quyết định và lý do",
  abandoned: "Đã thử rồi bỏ",
  pointers: "Chỗ cần biết",
  next: "Bước tiếp theo",
};

/** Limit on the six sections together, in characters (code points) before redaction. */
export const MAX_PROSE_CHARS = 2000;
const EMPTY_SECTION = "(không có)";
const AUTO_FILES_TITLE = "File đã sửa";
const SECTION_KEYS = Object.keys(SECTION_TITLES) as (keyof NoteSections)[];
/** Chunking needs only the feature regex, so the defaults (no ctxhub.json) are enough. */
const CONFIG = loadConfig("/nonexistent");
/** `note_refs.kind` for each `NoteRefs` field. */
const REF_KINDS: Record<keyof NoteRefs, string> = { files: "file", symbols: "symbol", features: "feature", tickets: "ticket" };

const missing = (name: string) => new HttpError(422, `missing_field:${name}`);

export const AGENT_MAX_CHARS = 40;
const AGENT_PATTERN = new RegExp(`^[a-z0-9][a-z0-9-]{0,${AGENT_MAX_CHARS - 1}}$`);

/** The optional `agent` of a note or a knowledge item: absent, or a short lower-case name. */
export function agentField(o: Record<string, unknown>): string | undefined {
  const v = o.agent;
  if (v === undefined || v === null) return undefined;
  if (typeof v !== "string" || !AGENT_PATTERN.test(v)) throw new HttpError(422, "invalid_field:agent");
  return v;
}

function stringField(o: Record<string, unknown>, name: string, path = name): string {
  if (typeof o[name] !== "string") throw missing(path);
  return o[name] as string;
}

function stringList(o: Record<string, unknown>, name: keyof NoteRefs): string[] {
  const v = o[name];
  if (v === undefined) return [];
  if (!Array.isArray(v) || v.some((x) => typeof x !== "string")) throw missing(`refs.${name}`);
  return v as string[];
}

/** Every top-level field `validate` reads; kept next to it and checked against it by tests/data-format.test.ts. */
export const WORK_NOTE_FIELD_NAMES = [
  "project", "repo", "branch", "commit", "session_id", "auto", "dirty", "refs", "sections", "agent",
] as const;

/** Checks the shape of `raw` (it comes from HTTP JSON); `refs` arrays default to empty. */
function validate(raw: unknown): WorkNoteInput {
  const n = (raw ?? {}) as Record<string, unknown>;
  const bool = (name: string): boolean => {
    if (typeof n[name] !== "boolean") throw missing(name);
    return n[name] as boolean;
  };
  const project = stringField(n, "project");
  const repo = stringField(n, "repo");
  const branch = stringField(n, "branch");
  const commit = stringField(n, "commit");
  const session_id = stringField(n, "session_id");
  const auto = bool("auto");
  const dirty = bool("dirty");
  const rawRefs = n.refs ?? {};
  if (typeof rawRefs !== "object" || Array.isArray(rawRefs)) throw missing("refs");
  const refs = Object.fromEntries(
    (Object.keys(REF_KINDS) as (keyof NoteRefs)[]).map((k) => [k, stringList(rawRefs as Record<string, unknown>, k)]),
  ) as NoteRefs;
  let sections: NoteSections | undefined;
  if (n.sections !== undefined && n.sections !== null) {
    if (typeof n.sections !== "object" || Array.isArray(n.sections)) throw missing("sections");
    const s = n.sections as Record<string, unknown>;
    sections = Object.fromEntries(SECTION_KEYS.map((k) => [k, stringField(s, k, `sections.${k}`)])) as NoteSections;
  } else if (!auto) {
    throw missing("sections");
  }
  const agent = agentField(n);
  return { project, repo, branch, commit, session_id, auto, dirty, refs, sections, ...(agent ? { agent } : {}) };
}

export const redactionMarker = (rule: string) => `[ctxhub: redacted ${rule}]`;

/**
 * Stores a work note: `note.md` (six titled sections, or the file list for an automatic note
 * without sections), one `note` chunk and the structured references. Secrets are redacted line
 * by line (sections) or dropped (ref values); `redacted` counts the redacted section lines.
 * Role: dev or admin.
 */
export function ingestWorkNote(db: Database, dataDir: string, user: AuthUser, input: WorkNoteInput): { id: number; redacted: number } {
  requireRole(user, "dev", "admin");
  const note = validate(input);
  const project = db.query("SELECT id FROM projects WHERE slug = ?").get(note.project) as { id: number } | null;
  if (!project) throw new HttpError(404, "project_not_found");

  let redacted = 0;
  let sections: NoteSections | undefined;
  if (note.sections) {
    const prose = SECTION_KEYS.reduce((sum, k) => sum + [...note.sections![k]].length, 0);
    if (prose > MAX_PROSE_CHARS) throw new HttpError(422, "note_too_long");
    sections = { ...note.sections };
    for (const k of SECTION_KEYS) {
      const r = redactLines(sections[k], redactionMarker);
      sections[k] = r.text;
      redacted += r.hits.length;
    }
  }
  const refs = Object.fromEntries(
    (Object.keys(REF_KINDS) as (keyof NoteRefs)[]).map((k) => [k, note.refs[k].filter((v) => scanSecrets(v).length === 0)]),
  ) as NoteRefs;

  const text = sections
    ? SECTION_KEYS.map((k) => `## ${SECTION_TITLES[k]}\n${sections![k].trim() === "" ? EMPTY_SECTION : sections![k]}`).join("\n\n")
    : `## ${AUTO_FILES_TITLE}\n${refs.files.length ? refs.files.map((f) => `- ${f}`).join("\n") : EMPTY_SECTION}`;
  const features = [...new Set([...refs.features, ...extractFeatureCodes(text, CONFIG)])];

  const id = storeSubmission(db, dataDir, {
    projectId: project.id, kind: "work-note", userId: user.id, repo: note.repo, branch: note.branch, commit: note.commit,
    meta: null, files: { "note.md": text }, chunks: [{ file: "note.md", heading: "", text, features, line: 1 }], origin: "note",
    extra: (submissionId) => {
      db.query(
        "INSERT INTO work_notes(submission_id, session_id, auto, dirty, refs_json, sections_json, agent) VALUES (?, ?, ?, ?, ?, ?, ?)",
      ).run(submissionId, note.session_id, note.auto ? 1 : 0, note.dirty ? 1 : 0, JSON.stringify(refs), sections ? JSON.stringify(sections) : null, note.agent ?? null);
      const add = db.query("INSERT INTO note_refs(submission_id, repo, kind, value) VALUES (?, ?, ?, ?)");
      for (const [field, kind] of Object.entries(REF_KINDS)) {
        for (const value of refs[field as keyof NoteRefs]) add.run(submissionId, note.repo, kind, value);
      }
    },
  });
  return { id, redacted };
}
