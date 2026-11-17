import type { Database } from "bun:sqlite";
import { redactLines, scanSecrets } from "../engine/secrets.ts";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { storeSubmission } from "./ingest.ts";
import { agentField, redactionMarker } from "./notes.ts";
import { findProject, type Source } from "./queries/common.ts";
import { listRepos } from "./repos.ts";

export const KNOWLEDGE_KINDS = ["decision", "convention", "fact", "guide"] as const;
export type KnowledgeKind = (typeof KNOWLEDGE_KINDS)[number];
export type KnowledgeRefs = { files: string[]; features: string[]; tickets: string[] };
export type KnowledgeInput = {
  project: string; repo?: string; key?: string; kind: KnowledgeKind; title: string; body: string;
  refs?: { files?: string[]; features?: string[]; tickets?: string[] };
  supersedes?: string; status?: "active" | "retired";
  /** Which agent wrote the item (`claude-code`, `codex`); informational only, never used to filter. */
  agent?: string;
};
export type KnowledgeStatus = "active" | "superseded" | "retired";
export type KnowledgeView = {
  key: string; kind: KnowledgeKind; title: string; body: string; repo?: string; status: KnowledgeStatus; superseded_by?: string;
  version: number; updated_at: string; agent?: string; refs: KnowledgeRefs; source: Source;
};
export type KnowledgeVersion = { version: number; updated_at: string; title: string; body: string; agent?: string };

const MAX_TITLE_CHARS = 200;
const MAX_BODY_CHARS = 2000;
const MAX_KEY_CHARS = 64;
const MAX_REFS = 50;
const MAX_REF_CHARS = 300;
const KEY_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;
/** `submissions.repo` and `note_refs.repo` of an item that belongs to the whole project. */
const PROJECT_SCOPE = "";
/** `note_refs.kind` for each `KnowledgeRefs` field. */
const REF_KINDS: Record<keyof KnowledgeRefs, string> = { files: "file", features: "feature", tickets: "ticket" };

const missing = (name: string) => new HttpError(422, `missing_field:${name}`);
const invalid = (name: string) => new HttpError(422, `invalid_field:${name}`);
const length = (text: string) => [...text].length;

function textField(o: Record<string, unknown>, name: string, max: number): string {
  const v = o[name];
  if (typeof v !== "string") throw missing(name);
  if (v.trim() === "" || length(v) > max) throw invalid(name);
  return v;
}

function optionalKey(o: Record<string, unknown>, name: string): string | undefined {
  const v = o[name];
  if (v === undefined || v === null) return undefined;
  if (typeof v !== "string" || !KEY_PATTERN.test(v)) throw invalid(name);
  return v;
}

/** One refs list: strings only; empty entries and repeats dropped; too many or too long is refused. */
function refList(refs: Record<string, unknown>, name: keyof KnowledgeRefs): string[] {
  const v = refs[name];
  if (v === undefined) return [];
  if (!Array.isArray(v) || v.some((x) => typeof x !== "string")) throw invalid(`refs.${name}`);
  const values = [...new Set((v as string[]).map((x) => x.trim()).filter((x) => x !== ""))];
  if (values.length > MAX_REFS || values.some((x) => length(x) > MAX_REF_CHARS)) throw invalid(`refs.${name}`);
  return values;
}

type Checked = Required<Pick<KnowledgeInput, "project" | "kind" | "title" | "body">>
  & Pick<KnowledgeInput, "repo" | "key" | "supersedes" | "agent" | "status"> & { refs: KnowledgeRefs };

/** Checks the shape of `raw` (it comes from HTTP or MCP JSON); nothing here reads the database. */
function validate(raw: unknown): Checked {
  const n = (raw ?? {}) as Record<string, unknown>;
  if (typeof n.project !== "string") throw missing("project");
  if (typeof n.kind !== "string") throw missing("kind");
  if (!(KNOWLEDGE_KINDS as readonly string[]).includes(n.kind)) throw invalid("kind");
  const title = textField(n, "title", MAX_TITLE_CHARS);
  const body = textField(n, "body", MAX_BODY_CHARS);
  let repo: string | undefined;
  if (n.repo !== undefined && n.repo !== null) {
    if (typeof n.repo !== "string" || n.repo === "") throw invalid("repo");
    repo = n.repo;
  }
  const key = optionalKey(n, "key");
  const supersedes = optionalKey(n, "supersedes");
  if (n.status !== undefined && n.status !== "active" && n.status !== "retired") throw invalid("status");
  const rawRefs = n.refs ?? {};
  if (typeof rawRefs !== "object" || Array.isArray(rawRefs)) throw invalid("refs");
  const refs = Object.fromEntries(
    (Object.keys(REF_KINDS) as (keyof KnowledgeRefs)[]).map((k) => [k, refList(rawRefs as Record<string, unknown>, k)]),
  ) as KnowledgeRefs;
  return {
    project: n.project, kind: n.kind as KnowledgeKind, title, body, status: n.status,
    repo, key, supersedes, refs, agent: agentField(n),
  };
}

/** True when redaction left nothing of the title but placeholders: a secret must not become an item's name or key. */
function isOnlyRedaction(title: string): boolean {
  const lines = title.split("\n").map((l) => l.trim()).filter((l) => l !== "");
  return lines.every((l) => /^\[ctxhub: redacted [^\]]*\]$/.test(l));
}

/** A key from a title: no Vietnamese marks, lower case, runs of other characters as one dash, at most 64 characters. */
function deriveKey(title: string): string {
  return title
    .normalize("NFD").replace(/\p{M}/gu, "").replace(/đ/gi, "d").toLowerCase()
    .replace(/[^a-z0-9]+/g, "-").replace(/^-+/, "").slice(0, MAX_KEY_CHARS).replace(/-+$/, "");
}

/**
 * Writes one version of a knowledge item, with no review: the same key in the same scope (the repo,
 * or the project) makes the next version and the older ones stay readable. `title` and every body
 * line are redacted before anything is stored. Row, `note_refs` and payload file are written in one
 * transaction, so a refused write leaves nothing. Role: dev or admin.
 */
export function putKnowledge(db: Database, dataDir: string, user: AuthUser, input: KnowledgeInput): { key: string; version: number; created: boolean } {
  requireRole(user, "dev", "admin");
  const k = validate(input);
  const project = findProject(db, k.project);
  if (!project) throw new HttpError(404, "project_not_found");
  if (k.repo !== undefined && !listRepos(db, k.project).some((r) => r.repo === k.repo)) throw invalid("repo");

  const title = redactLines(k.title, redactionMarker).text;
  const body = redactLines(k.body, redactionMarker).text;
  if (isOnlyRedaction(title)) throw invalid("title");
  const derived = k.key === undefined;
  const key = k.key ?? deriveKey(title);
  if (!KEY_PATTERN.test(key)) throw invalid("key");
  if (k.supersedes === key) throw invalid("supersedes");
  const scope = k.repo ?? PROJECT_SCOPE;
  const refs = Object.fromEntries(
    (Object.keys(REF_KINDS) as (keyof KnowledgeRefs)[]).map((f) => [f, k.refs[f].filter((v) => scanSecrets(v).length === 0)]),
  ) as KnowledgeRefs;

  let version = 0;
  storeSubmission(db, dataDir, {
    projectId: project.id, kind: "knowledge", userId: user.id, repo: scope, branch: "", commit: "", meta: { key, kind: k.kind },
    files: { "knowledge.md": `# ${title}\n\n${body}\n` }, chunks: [], origin: "knowledge",
    // The version is read inside the transaction, after the submission insert took the write lock.
    extra: (submissionId) => {
      const latest = db.query(
        "SELECT version, title, status, superseded_by FROM knowledge WHERE project_id = ? AND repo = ? AND key = ? ORDER BY version DESC LIMIT 1",
      ).get(project.id, scope, key) as { version: number; title: string; status: KnowledgeStatus; superseded_by: string | null } | null;
      // A key made from the title may only rewrite the item that has this very title; a collision is not a rewrite.
      if (derived && latest && latest.title !== title) throw new HttpError(409, "key_exists");
      version = (latest?.version ?? 0) + 1;
      // A rewrite keeps the item's status unless one is given; "active" brings a retired or replaced item back.
      const status = k.status ?? latest?.status ?? "active";
      const supersededBy = status === "superseded" ? latest?.superseded_by ?? null : null;
      if (k.supersedes) supersede(db, project.id, scope, k.supersedes, key);
      db.query(
        `INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, superseded_by, agent, refs_json)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      ).run(submissionId, project.id, scope, key, version, k.kind, title, body, status, supersededBy, k.agent ?? null, JSON.stringify(refs));
      const addRef = db.query("INSERT INTO note_refs(submission_id, repo, kind, value) VALUES (?, ?, ?, ?)");
      for (const [field, refKind] of Object.entries(REF_KINDS)) {
        for (const value of refs[field as keyof KnowledgeRefs]) addRef.run(submissionId, scope, refKind, value);
      }
    },
  });
  return { key, version, created: version === 1 };
}

/** Marks the current version of `oldKey` as replaced by `newKey`; an item that is already retired or replaced keeps its state. */
function supersede(db: Database, projectId: number, scope: string, oldKey: string, newKey: string): void {
  const current = db.query("SELECT submission_id, status FROM knowledge WHERE project_id = ? AND repo = ? AND key = ? ORDER BY version DESC LIMIT 1")
    .get(projectId, scope, oldKey) as { submission_id: number; status: KnowledgeStatus } | null;
  if (!current) throw invalid("supersedes");
  if (current.status === "active") {
    db.query("UPDATE knowledge SET status = 'superseded', superseded_by = ? WHERE submission_id = ?").run(newKey, current.submission_id);
  }
}

type VersionRow = {
  submission_id: number; version: number; kind: KnowledgeKind; title: string; body: string; status: KnowledgeStatus;
  superseded_by: string | null; agent: string | null; refs_json: string; created_at: string;
};

/** The current version of an item and the list of all its versions, oldest first; null when there is no such key in that scope. */
export function getKnowledge(
  db: Database, project: string, repo: string | undefined, key: string,
): (KnowledgeView & { versions: KnowledgeVersion[] }) | null {
  const p = findProject(db, project);
  if (!p) return null;
  const scope = repo ?? PROJECT_SCOPE;
  const rows = db.query(
    `SELECT k.submission_id, k.version, k.kind, k.title, k.body, k.status, k.superseded_by, k.agent, k.refs_json, s.created_at
     FROM knowledge k JOIN submissions s ON s.id = k.submission_id
     WHERE k.project_id = ? AND k.repo = ? AND k.key = ? ORDER BY k.version`,
  ).all(p.id, scope, key) as VersionRow[];
  const latest = rows[rows.length - 1];
  if (!latest) return null;
  const refs = JSON.parse(latest.refs_json) as KnowledgeRefs;
  return {
    key, kind: latest.kind, title: latest.title, body: latest.body, ...(repo ? { repo } : {}), status: latest.status,
    ...(latest.superseded_by ? { superseded_by: latest.superseded_by } : {}),
    version: latest.version, updated_at: latest.created_at, ...(latest.agent ? { agent: latest.agent } : {}),
    refs: { files: refs.files ?? [], features: refs.features ?? [], tickets: refs.tickets ?? [] },
    source: { submission_id: latest.submission_id, ...(repo ? { repo } : {}), file: key, kind: "knowledge" },
    versions: rows.map((r) => ({
      version: r.version, updated_at: r.created_at, title: r.title, body: r.body, ...(r.agent ? { agent: r.agent } : {}),
    })),
  };
}
