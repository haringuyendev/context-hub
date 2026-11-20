import type { Database } from "bun:sqlite";
import { redactLines, scanSecrets } from "../engine/secrets.ts";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { chunkInserter, storeSubmission } from "./ingest.ts";
import { rebuildFeatureSearch } from "./feature-search.ts";
import { agentField, redactionMarker } from "./notes.ts";
import { findProject, type RepoState, type Source, type Stale } from "./queries/common.ts";
import { listRepos } from "./repos.ts";

export const KNOWLEDGE_KINDS = ["decision", "convention", "fact", "guide"] as const;
export type KnowledgeKind = (typeof KNOWLEDGE_KINDS)[number];
export type KnowledgeRefs = { files: string[]; features: string[]; tickets: string[] };
export type KnowledgeInput = {
  project: string; repo?: string; key?: string; kind: KnowledgeKind; title: string; body: string;
  refs?: { files?: string[]; features?: string[]; tickets?: string[] };
  supersedes?: string; status?: "active" | "retired" | "rejected";
  /** Which agent wrote the item (`claude-code`, `codex`); informational only, never used to filter. */
  agent?: string;
};
export type KnowledgeStatus = "active" | "superseded" | "retired" | "rejected";
export type KnowledgeView = {
  key: string; kind: KnowledgeKind; title: string; body: string; repo?: string; status: KnowledgeStatus; superseded_by?: string;
  version: number; updated_at: string; agent?: string; refs: KnowledgeRefs; source: Source;
};
/** One line of a repo's state: what the item is called and where to read it, never its body. */
export type KnowledgeLine = { key: string; kind: KnowledgeKind; title: string; repo?: string; updated_at: string; source: Source };
export type KnowledgeFileLine = KnowledgeLine & { first_line: string; stale?: Stale };
/** `stale` runs the commit scan, so a caller calls it only for the items it returns. */
export type RecalledKnowledge = KnowledgeLine & { body: string; files: () => string[]; stale: () => Stale | undefined };
export type KnowledgeVersion = { version: number; updated_at: string; title: string; body: string; agent?: string };

export const MAX_TITLE_CHARS = 200;
export const MAX_BODY_CHARS = 2000;
export const MAX_KEY_CHARS = 64;
export const MAX_REFS = 50;
export const MAX_REF_CHARS = 300;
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

/** Every top-level field `validate` reads; kept next to it and checked against it by tests/data-format.test.ts. */
export const KNOWLEDGE_FIELD_NAMES = [
  "project", "kind", "title", "body", "repo", "key", "refs", "supersedes", "status", "agent",
] as const;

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
  if (n.status !== undefined && n.status !== "active" && n.status !== "retired" && n.status !== "rejected") throw invalid("status");
  if (supersedes !== undefined && n.status !== undefined && n.status !== "active") throw invalid("status");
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
export function putKnowledge(
  db: Database, dataDir: string, user: AuthUser, input: KnowledgeInput, opts: { sourceSession?: number } = {},
): { key: string; version: number; created: boolean } {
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
    files: { "knowledge.md": `# ${title}\n\n${body}\n` },
    // Searchable text is the current version only; `features` stays empty so feature lookups never list an item as a document.
    chunks: [chunkOf(key, title, body)], origin: "knowledge",
    // The version is read inside the transaction, after the submission insert took the write lock.
    extra: (submissionId) => {
      const latest = db.query(
        "SELECT version, title, status, superseded_by FROM knowledge WHERE project_id = ? AND repo = ? AND key = ? ORDER BY version DESC LIMIT 1",
      ).get(project.id, scope, key) as { version: number; title: string; status: KnowledgeStatus; superseded_by: string | null } | null;
      // A key made from the title may only rewrite the item that has this very title; a collision is not a rewrite.
      if (derived && latest && latest.title !== title) throw new HttpError(409, "key_exists");
      version = (latest?.version ?? 0) + 1;
      // A rewrite keeps the item's status unless one is given; "active" brings a retired or replaced item back.
      // A submission that supersedes another item is the replacement: it is written active (validate refuses it with a non-active status).
      const status = k.status ?? (k.supersedes ? "active" : latest?.status ?? "active");
      const supersededBy = status === "superseded" ? latest?.superseded_by ?? null : null;
      // Features whose name changes: those the item named before, those the replaced item named, and those it names now.
      const affected = new Set([...latestFeatureRefs(db, project.id, scope, key), ...(k.supersedes ? latestFeatureRefs(db, project.id, scope, k.supersedes) : []), ...refs.features]);
      dropSearchableText(db, project.id, scope, key);
      if (k.supersedes) supersede(db, project.id, scope, k.supersedes, key);
      db.query(
        `INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, superseded_by, agent, refs_json, source_session)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      ).run(submissionId, project.id, scope, key, version, k.kind, title, body, status, supersededBy, k.agent ?? null, JSON.stringify(refs), opts.sourceSession ?? null);
      const addRef = db.query("INSERT INTO note_refs(submission_id, repo, kind, value) VALUES (?, ?, ?, ?)");
      for (const [field, refKind] of Object.entries(REF_KINDS)) {
        for (const value of refs[field as keyof KnowledgeRefs]) addRef.run(submissionId, scope, refKind, value);
      }
      if (affected.size) rebuildFeatureSearch(db, project.id, [...affected]);
    },
  });
  return { key, version, created: version === 1 };
}

const chunkOf = (key: string, title: string, body: string) => ({ file: key, heading: title, text: body, features: [] as string[], line: 1 });

/**
 * Newest versions with no search chunk; `?1` is a project id, `?2` a scope and `?3` a key, all NULL for every item.
 * The lookup carries `origin = 'knowledge'` so it can use the partial index `idx_chunks_knowledge` (see `openDb`):
 * a scan of `chunks` per item would cost items x chunks on every open.
 */
export const KNOWLEDGE_GAP_SQL = `SELECT k.submission_id, k.project_id, k.key, k.title, k.body FROM knowledge k
  WHERE (?1 IS NULL OR (k.project_id = ?1 AND k.repo = ?2 AND k.key = ?3))
    AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
    AND NOT EXISTS (SELECT 1 FROM chunks c WHERE c.submission_id = k.submission_id AND c.origin = 'knowledge')`;
type Gap = { submission_id: number; project_id: number; key: string; title: string; body: string };

/**
 * Gives the newest version of each item (all of them, or only `key` in `scope`) the search chunk it lacks:
 * items stored before chunks were written, and the version left newest when a newer one is deleted.
 * Touches only `chunks` and `chunks_fts`; running it again finds nothing to add.
 */
export function ensureKnowledgeChunks(db: Database, only?: { projectId: number; scope: string; key: string }): void {
  const params = [only?.projectId ?? null, only?.scope ?? null, only?.key ?? null];
  if (!(db.query(KNOWLEDGE_GAP_SQL).all(...params) as Gap[]).length) return; // the usual case, with no write lock taken
  // Read again under the write lock: another process opening the database now may have filled the gap already.
  db.transaction(() => {
    for (const m of db.query(KNOWLEDGE_GAP_SQL).all(...params) as Gap[]) {
      chunkInserter(db, m.project_id, m.submission_id)(chunkOf(m.key, m.title, m.body), "knowledge");
    }
  }).immediate();
}

/** Feature codes the newest version of an item references, as written (empty when there is no such item). */
export function latestFeatureRefs(db: Database, projectId: number, scope: string, key: string): string[] {
  const row = db.query("SELECT refs_json FROM knowledge WHERE project_id = ? AND repo = ? AND key = ? ORDER BY version DESC LIMIT 1")
    .get(projectId, scope, key) as { refs_json: string } | null;
  return row ? (JSON.parse(row.refs_json) as KnowledgeRefs).features ?? [] : [];
}

/** Removes the search chunks of the older versions of an item, so only the version being written can match. */
function dropSearchableText(db: Database, projectId: number, scope: string, key: string): void {
  const older = "SELECT id FROM chunks WHERE submission_id IN (SELECT submission_id FROM knowledge WHERE project_id = ? AND repo = ? AND key = ?)";
  db.query(`DELETE FROM chunks_fts WHERE rowid IN (${older})`).run(projectId, scope, key);
  db.query(`DELETE FROM chunks WHERE id IN (${older})`).run(projectId, scope, key);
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
  return p ? readKnowledge(db, p.id, repo ?? PROJECT_SCOPE, key) : null;
}

/** `getKnowledge` for a project id and a scope (`''` = the project itself). */
export function readKnowledge(db: Database, projectId: number, scope: string, key: string): (KnowledgeView & { versions: KnowledgeVersion[] }) | null {
  const repo = scope === PROJECT_SCOPE ? undefined : scope;
  const rows = db.query(
    `SELECT k.submission_id, k.version, k.kind, k.title, k.body, k.status, k.superseded_by, k.agent, k.refs_json, s.created_at
     FROM knowledge k JOIN submissions s ON s.id = k.submission_id
     WHERE k.project_id = ? AND k.repo = ? AND k.key = ? ORDER BY k.version`,
  ).all(projectId, scope, key) as VersionRow[];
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

/** Items shown in a repo's state. */
const MAX_STATE_LINES = 5;
const FIRST_LINE_CHARS = 200;
/** Items listed for one file: the newest first, and only as many as the staleness scan is worth running for. */
const MAX_FILE_LINES = 5;

type ItemRow = { submission_id: number; repo: string; key: string; kind: KnowledgeKind; title: string; body: string; refs_json: string; created_at: string };

/**
 * The items a repo sees: the newest version of each key, still `active`, whose scope is the repo or
 * the project. Repo items come before project items, newest first. `?1` is the project id and
 * `?2` the repo; `where` adds conditions (it may use `?3`) and `tail` follows the ordering.
 */
function activeItems(db: Database, projectId: number, repo: string, where: string, tail: string, ...params: (string | number)[]): ItemRow[] {
  return itemsWithStatus("active", db, projectId, repo, where, tail, ...params);
}

/** `activeItems` for one status (a constant of this module, never user input). */
function itemsWithStatus(status: KnowledgeStatus, db: Database, projectId: number, repo: string, where: string, tail: string, ...params: (string | number)[]): ItemRow[] {
  return db.query(
    `SELECT k.submission_id, k.repo, k.key, k.kind, k.title, k.body, k.refs_json, s.created_at
     FROM knowledge k JOIN submissions s ON s.id = k.submission_id
     WHERE k.project_id = ?1 AND k.repo IN (?2, '') AND k.status = '${status}'
       AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
       ${where}
     ORDER BY k.repo = '', s.created_at DESC, s.id DESC ${tail}`,
  ).all(projectId, repo, ...params) as ItemRow[];
}

function lineOf(r: ItemRow): KnowledgeLine {
  return {
    key: r.key, kind: r.kind, title: r.title, ...(r.repo ? { repo: r.repo } : {}), updated_at: r.created_at,
    source: { submission_id: r.submission_id, ...(r.repo ? { repo: r.repo } : {}), file: r.key, kind: "knowledge" },
  };
}

/** The lines of a repo's state: at most five active items, no body. */
export function knowledgeLines(db: Database, projectId: number, repo: string): KnowledgeLine[] {
  return activeItems(db, projectId, repo, "", "LIMIT ?3", MAX_STATE_LINES).map(lineOf);
}

/** The file refs of an item, from the row already read. */
const fileRefs = (r: ItemRow): string[] => (JSON.parse(r.refs_json) as Partial<KnowledgeRefs>).files ?? [];

/**
 * How far the files of an item have moved since it was written: commits of the repo's index that
 * touched them and are dated after the item. `undefined` for an item with no file refs; unknown when
 * the repo has no index or its index holds no commits. One scan of the repo's commits: call it only
 * for items that are returned.
 */
function staleOf(db: Database, state: RepoState | undefined, r: ItemRow): Stale | undefined {
  const files = fileRefs(r);
  if (!files.length) return undefined;
  if (!state) return { unknown: true };
  const seen = db.query(
    `SELECT count(*) AS total, coalesce(sum(julianday(date) > julianday(?2)
         AND EXISTS (SELECT 1 FROM json_each(files_json) WHERE value IN (SELECT value FROM json_each(?3)))), 0) AS later
     FROM commits WHERE repo_state_key = ?1`,
  ).get(state.rsk, r.created_at, JSON.stringify(files)) as { total: number; later: number };
  return seen.total ? { commits: seen.later, index_commit: state.commit } : { unknown: true };
}

const firstLineOf = (body: string): string => {
  const line = body.split("\n").map((l) => l.trim()).find((l) => l !== "") ?? "";
  return [...line].length > FIRST_LINE_CHARS ? `${[...line].slice(0, FIRST_LINE_CHARS).join("")}…` : line;
};

/** The newest five active items of the repo and its project that name `path` among their file refs. `state` is the repo's index, if any. */
export function knowledgeForFile(db: Database, projectId: number, repo: string, path: string, state: RepoState | undefined): KnowledgeFileLine[] {
  const where = "AND k.submission_id IN (SELECT submission_id FROM note_refs WHERE repo IN (?2, '') AND kind = 'file' AND value = ?3)";
  return activeItems(db, projectId, repo, where, "LIMIT ?4", path, MAX_FILE_LINES).map((r) => {
    const stale = staleOf(db, state, r);
    return { ...lineOf(r), first_line: firstLineOf(r.body), ...(stale ? { stale } : {}) };
  });
}

/** Of the submissions `ids`, the ones that are the newest version of an active item of the repo or its project, with body. */
export function knowledgeBySubmission(db: Database, projectId: number, repo: string, ids: number[], state: RepoState | undefined): RecalledKnowledge[] {
  if (!ids.length) return [];
  return activeItems(db, projectId, repo, "AND k.submission_id IN (SELECT value FROM json_each(?3))", "", JSON.stringify(ids))
    .map((r) => ({ ...lineOf(r), body: r.body, files: () => fileRefs(r), stale: () => staleOf(db, state, r) }));
}

/** Rejected items that name `path` (approaches tried and given up), newest first, at most three, titles only: the caller labels them "tránh: …". */
export function knowledgeRejectedForFile(db: Database, projectId: number, repo: string, path: string): KnowledgeFileLine[] {
  const where = "AND k.submission_id IN (SELECT submission_id FROM note_refs WHERE repo IN (?2, '') AND kind = 'file' AND value = ?3)";
  return itemsWithStatus("rejected", db, projectId, repo, where, "LIMIT ?4", path, MAX_AVOID_LINES)
    .map((r) => ({ ...lineOf(r), title: `tránh: ${r.title}`, first_line: firstLineOf(r.body) }));
}
const MAX_AVOID_LINES = 3;
